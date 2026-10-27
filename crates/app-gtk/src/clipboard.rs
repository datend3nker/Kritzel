//! The clipboard: Ctrl+V puts a picture, formatted text or plain text from
//! another app onto the page in view, and Ctrl+C gives the selection to
//! other apps as a picture and, for text boxes, as Markdown and HTML.

use std::rc::Rc;

use adw::gtk::{self, gdk, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Changed, TextBox};

use crate::canvas::{MIN_TEXT_BOX_WIDTH, TEXT_BOX_WIDTH};
use crate::images;
use crate::notebook::{self, Notebook};

/// Longest HTML read from the clipboard, in bytes; more is ignored.
const MAX_HTML_BYTES: usize = 8 * 1024 * 1024;

/// Adds the shortcuts Ctrl+V and Ctrl+C to `shortcuts`.
pub fn install(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    view: &adw::ToolbarView,
    shortcuts: &gtk::ShortcutController,
) {
    let paste = gtk::CallbackAction::new({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        let view = view.downgrade();
        move |_, _| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // A text field pastes text itself.
            if in_text_field(&view) {
                return glib::Propagation::Proceed;
            }
            let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
            glib::spawn_future_local(async move {
                paste(&notebook, &pages, &scrolled, &view.clipboard()).await;
            });
            glib::Propagation::Stop
        }
    });
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>v"),
        Some(paste),
    ));

    let copy = gtk::CallbackAction::new({
        let notebook = notebook.clone();
        let view = view.downgrade();
        move |_, _| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if in_text_field(&view) {
                return glib::Propagation::Proceed;
            }
            match notebook.selection_canvas() {
                Some(canvas) if canvas.copy_selection(&view.clipboard()) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        }
    });
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>c"),
        Some(copy),
    ));
}

/// Whether the focus lies in a place that handles copying and pasting
/// itself.
fn in_text_field(view: &adw::ToolbarView) -> bool {
    view.root()
        .and_then(|root| adw::prelude::RootExt::focus(&root))
        .is_some_and(|focus| focus.is::<gtk::Editable>() || focus.is::<gtk::TextView>())
}

/// Puts what the clipboard holds on the page: a picture if there is one,
/// else HTML as Markdown, else plain text.
async fn paste(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    clipboard: &gdk::Clipboard,
) {
    let formats = clipboard.formats();
    if formats.contains_type(gdk::Texture::static_type())
        && let Ok(Some(texture)) = clipboard.read_texture_future().await
    {
        images::insert_texture(notebook, pages, scrolled, &texture);
        return;
    }
    if formats.contain_mime_type("text/html")
        && let Some(html) = read_html(clipboard).await
    {
        let markdown = kritzel_text::markdown_from_html(&html);
        if !markdown.is_empty() {
            insert_text(notebook, pages, scrolled, markdown);
            return;
        }
    }
    if formats.contains_type(String::static_type())
        && let Ok(Some(text)) = clipboard.read_text_future().await
        && !text.trim().is_empty()
    {
        insert_text(notebook, pages, scrolled, text.to_string());
    }
}

/// The HTML on the clipboard. Assumption: UTF-8, as browsers and office
/// apps on Linux offer it; other encodings show as damaged text.
async fn read_html(clipboard: &gdk::Clipboard) -> Option<String> {
    let (stream, _) = clipboard
        .read_future(&["text/html"], glib::Priority::DEFAULT)
        .await
        .ok()?;
    let mut data = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
            .await
            .ok()?;
        if chunk.is_empty() {
            break;
        }
        data.extend_from_slice(&chunk);
        if data.len() > MAX_HTML_BYTES {
            return None;
        }
    }
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// Puts `markdown` as a new text box into the middle of the page in view.
fn insert_text(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    mut markdown: String,
) {
    if markdown.len() > TextBox::MAX_LENGTH {
        let end = markdown.floor_char_boundary(TextBox::MAX_LENGTH);
        markdown.truncate(end);
        // Translators: shown when pasted text is longer than 1 MiB.
        notebook.toast(&gettext("The text was too long and was shortened"));
    }
    let (index, middle) = images::middle_of_view(notebook, pages, scrolled);
    let mut document = notebook.document.borrow_mut();
    let page = &document.pages()[index];
    let width = TEXT_BOX_WIDTH
        .min(page.size.width * 0.8)
        .max(MIN_TEXT_BOX_WIDTH);
    let (center_x, center_y) = middle.unwrap_or((
        page.origin.0 + page.size.width / 2.0,
        page.origin.1 + page.size.height / 2.0,
    ));
    let x = (center_x - width / 2.0).clamp(
        page.origin.0,
        (page.origin.0 + page.size.width - width).max(page.origin.0),
    );
    let text = TextBox {
        x,
        y: center_y,
        width,
        size: notebook.text_size.get(),
        markdown,
        layer: notebook.layer.get(),
    };
    document.add_text(index, text);
    drop(document);
    notebook.clear_selection();
    // Draws the page again; `changed` alone only tells the listeners.
    notebook::show_change(notebook, pages, Some(Changed::Page(index)));
    // Translators: shown after text was pasted onto the page.
    notebook::offer_undo(notebook, &gettext("Text pasted"));
}

/// What a copied selection offers other apps.
pub struct Copied {
    /// The selection as a picture, always.
    pub picture: gdk::Texture,
    /// The Markdown of the selected text boxes, if there are any.
    pub markdown: Option<String>,
}

impl Copied {
    /// Puts it on `clipboard`: the picture, and for text the Markdown as
    /// plain text and as HTML.
    pub fn put_on(&self, clipboard: &gdk::Clipboard) {
        let mut providers = vec![gdk::ContentProvider::for_value(&self.picture.to_value())];
        if let Some(markdown) = &self.markdown {
            let html = kritzel_text::html_from_markdown(markdown);
            providers.push(gdk::ContentProvider::for_bytes(
                "text/html",
                &glib::Bytes::from_owned(html.into_bytes()),
            ));
            providers.push(gdk::ContentProvider::for_value(&markdown.to_value()));
        }
        // Failing to own the clipboard leaves it as it was.
        let _ = clipboard.set_content(Some(&gdk::ContentProvider::new_union(&providers)));
    }
}
