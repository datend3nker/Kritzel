//! Pictures on a page: inserting them from a file, the clipboard or a drop.
//! Whatever format a picture comes in, GTK decodes it, and the notebook
//! stores it as PNG (see `kritzel_core::ImageBox`).

use std::rc::Rc;

use adw::gtk::{self, gdk, gio, glib, graphene};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Changed, ImageBox};

use crate::canvas::Canvas;
use crate::notebook::{self, Notebook};

/// How many points a pixel of a new picture takes: the 96 dpi of a screen
/// on pages of 72 points to the inch.
const POINTS_PER_PIXEL: f32 = 0.75;

/// A new picture is at most this share of the page's width.
const MAX_SHARE_OF_PAGE: f32 = 0.6;

/// Adds the actions and shortcuts that insert pictures to `view`'s
/// notebook actions in `actions`: `insert-image` asks for a file, Ctrl+V
/// pastes a picture from the clipboard, and dropping files on the pages
/// inserts them.
pub fn install(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    view: &adw::ToolbarView,
    actions: &gio::SimpleActionGroup,
    shortcuts: &gtk::ShortcutController,
) {
    let insert = gio::SimpleAction::new("insert-image", None);
    insert.connect_activate({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        move |_, _| ask_for_file(&notebook, &pages, &scrolled)
    });
    actions.add_action(&insert);

    let paste = gtk::CallbackAction::new({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        let view = view.downgrade();
        move |_, _| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // A text field pastes text itself.
            if view
                .root()
                .and_then(|root| adw::prelude::RootExt::focus(&root))
                .is_some_and(|focus| focus.is::<gtk::Editable>() || focus.is::<gtk::TextView>())
            {
                return glib::Propagation::Proceed;
            }
            let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
            view.clipboard()
                .read_texture_async(None::<&gio::Cancellable>, move |texture| {
                    // Nothing to do if the clipboard holds no picture.
                    if let Ok(Some(texture)) = texture {
                        insert_texture(&notebook, &pages, &scrolled, &texture);
                    }
                });
            glib::Propagation::Stop
        }
    });
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>v"),
        Some(paste),
    ));

    let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
    drop.connect_drop({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        move |_, value, _, _| match value.get::<gio::File>() {
            Ok(file) => {
                insert_file(&notebook, &pages, &scrolled, &file);
                true
            }
            Err(_) => false,
        }
    });
    scrolled.add_controller(drop);
}

fn ask_for_file(notebook: &Rc<Notebook>, pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) {
    let filter = gtk::FileFilter::new();
    // Translators: name of the file filter in the dialog that inserts a
    // picture.
    filter.set_name(Some(&gettext("Images")));
    filter.add_mime_type("image/*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder()
        // Translators: title of the dialog that inserts a picture.
        .title(gettext("Insert Image"))
        .filters(&filters)
        .build();
    let window = scrolled.root().and_downcast::<gtk::Window>();
    let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
    dialog.open(window.as_ref(), None::<&gio::Cancellable>, move |file| {
        // An error also means the user cancelled.
        if let Ok(file) = file {
            insert_file(&notebook, &pages, &scrolled, &file);
        }
    });
}

fn insert_file(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    file: &gio::File,
) {
    match gdk::Texture::from_file(file) {
        Ok(texture) => insert_texture(notebook, pages, scrolled, &texture),
        Err(error) => {
            glib::g_warning!("kritzel", "Could not read an image: {error}");
            // Translators: shown when a file chosen as picture is not one.
            notebook.toast(&gettext("Could not open the image"));
        }
    }
}

/// Puts `texture` as a picture into the middle of the page in view.
fn insert_texture(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    texture: &gdk::Texture,
) {
    let png = texture.save_to_png_bytes();
    if png.len() > ImageBox::MAX_BYTES {
        // Translators: shown when a picture is larger than 32 MiB.
        notebook.toast(&gettext("The image is too large"));
        return;
    }
    let index = notebook::current_page(pages, scrolled);
    let zoom = notebook.zoom.get();
    let middle = pages
        .observe_children()
        .item(index as u32)
        .and_downcast::<Canvas>()
        .and_then(|canvas| {
            scrolled.compute_point(
                &canvas,
                &graphene::Point::new(
                    scrolled.width() as f32 / 2.0,
                    scrolled.height() as f32 / 2.0,
                ),
            )
        });

    let mut document = notebook.document.borrow_mut();
    let page = &document.pages()[index];
    let mut width = texture.width() as f32 * POINTS_PER_PIXEL;
    let mut height = texture.height() as f32 * POINTS_PER_PIXEL;
    let shrink = (page.size.width * MAX_SHARE_OF_PAGE / width).min(1.0);
    (width, height) = (width * shrink, height * shrink);
    // The middle of the view, or of the page if it is not on screen.
    let (center_x, center_y) = match middle {
        Some(point) => (
            page.origin.0 + point.x() / zoom as f32,
            page.origin.1 + point.y() / zoom as f32,
        ),
        None => (
            page.origin.0 + page.size.width / 2.0,
            page.origin.1 + page.size.height / 2.0,
        ),
    };
    let x = (center_x - width / 2.0).clamp(
        page.origin.0,
        (page.origin.0 + page.size.width - width).max(page.origin.0),
    );
    let y = center_y - height / 2.0;
    let image = ImageBox {
        x,
        y,
        width,
        height,
        angle: 0.0,
        skew: 0.0,
        png: png.to_vec().into(),
    };
    if !image.is_valid() {
        return;
    }
    document.add_image(index, image);
    drop(document);
    notebook.clear_selection();
    // Draws the page again; `changed` alone only tells the listeners.
    notebook::show_change(notebook, pages, Some(Changed::Page(index)));
    // Translators: shown after a picture was inserted.
    notebook::offer_undo(notebook, &gettext("Image added"));
}
