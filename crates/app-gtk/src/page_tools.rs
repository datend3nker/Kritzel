//! What a notebook offers for organizing its pages: tags, links to a page,
//! finding pages by tag across the library, and page templates.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Changed, Page};

use crate::library;
use crate::notebook::{self, Notebook};

/// The start of the web address of a link to a page; the page's id follows
/// in hexadecimal. Written into a text box as a Markdown link.
pub const PAGE_LINK_PREFIX: &str = "kritzel://page/";

/// The link to a page with `id`, as Markdown with `title` as its text.
pub fn page_link(title: &str, id: u64) -> String {
    format!("[{title}]({PAGE_LINK_PREFIX}{id:x})")
}

/// The page id in a link made by [`page_link`], or `None` for other
/// addresses.
pub fn page_id_in(url: &str) -> Option<u64> {
    u64::from_str_radix(url.strip_prefix(PAGE_LINK_PREFIX)?, 16).ok()
}

/// Adds the actions for tags, links, finding pages and templates to
/// `actions`, and fills `templates_menu`, the menu behind the Add Page
/// button.
pub fn install(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    actions: &gio::SimpleActionGroup,
    templates_menu: &gio::Menu,
) {
    let tags = gio::SimpleAction::new("page-tags", None);
    tags.connect_activate({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        move |_, _| ask_tags(&notebook, &pages, &scrolled)
    });
    actions.add_action(&tags);

    let link = gio::SimpleAction::new("copy-page-link", None);
    link.connect_activate({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        move |_, _| copy_link(&notebook, &pages, &scrolled)
    });
    actions.add_action(&link);

    let find = gio::SimpleAction::new("find-pages", None);
    find.connect_activate({
        let (notebook, scrolled) = (notebook.clone(), scrolled.clone());
        move |_, _| show_page_search(&notebook, &scrolled)
    });
    actions.add_action(&find);

    let save = gio::SimpleAction::new("save-template", None);
    save.connect_activate({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        let menu = templates_menu.clone();
        move |_, _| ask_template_name(&notebook, &pages, &scrolled, &menu)
    });
    actions.add_action(&save);

    let add = gio::SimpleAction::new("add-from-template", Some(glib::VariantTy::STRING));
    add.connect_activate({
        let (notebook, pages, scrolled) = (notebook.clone(), pages.clone(), scrolled.clone());
        move |_, parameter| {
            if let Some(name) = parameter.and_then(|value| value.get::<String>()) {
                add_from_template(&notebook, &pages, &scrolled, &name);
            }
        }
    });
    actions.add_action(&add);

    fill_templates_menu(templates_menu);
}

fn window_of(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    widget.root().and_downcast::<gtk::Window>()
}

/// Asks for the tags of the page in view, separated by commas.
fn ask_tags(notebook: &Rc<Notebook>, pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) {
    let Some(window) = window_of(scrolled) else {
        return;
    };
    let index = notebook::current_page(pages, scrolled);
    let current = notebook.document.borrow().pages()[index].tags.join(", ");
    let entry = gtk::Entry::builder()
        .text(&current)
        // Translators: example tags, separated by commas.
        .placeholder_text(gettext("exam, semester 3"))
        .activates_default(true)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Tags of This Page"))
        .body(gettext("Separate tags with commas."))
        .extra_child(&entry)
        .default_response("save")
        .close_response("cancel")
        .build();
    dialog.add_responses(&[("cancel", &gettext("Cancel")), ("save", &gettext("Save"))]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    let notebook = notebook.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "save" {
            return;
        }
        let text = entry.text();
        notebook
            .document
            .borrow_mut()
            .set_tags(index, text.split(','));
        notebook.changed(Changed::Page(index));
    });
    dialog.present(Some(&window));
}

/// Puts a Markdown link to the page in view on the clipboard, to paste
/// into a text box.
fn copy_link(notebook: &Notebook, pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) {
    let index = notebook::current_page(pages, scrolled);
    let id = notebook.document.borrow().pages()[index].id;
    // Translators: the text of a link to a page; {number} is the page's
    // number in its notebook.
    let title = gettext("Page {number}").replace("{number}", &(index + 1).to_string());
    scrolled.clipboard().set_text(&page_link(&title, id));
    // Translators: shown after the link to a page was copied.
    notebook.toast(&gettext("Link to the page copied"));
}

/// The folder that holds the templates: one single-page notebook each.
fn templates_dir() -> PathBuf {
    glib::user_data_dir().join("kritzel").join("templates")
}

/// The names of the saved templates, sorted.
fn template_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(templates_dir())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension()? == "kritzel").then(|| notebook::file_title(&path))
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn template_path(name: &str) -> PathBuf {
    templates_dir().join(format!("{name}.kritzel"))
}

/// Rebuilds the menu behind the Add Page button: saving the page in view
/// as a template, then the templates to add a page from.
fn fill_templates_menu(menu: &gio::Menu) {
    menu.remove_all();
    // Translators: menu item that saves the page in view as a template.
    menu.append(
        Some(&gettext("Save Page as Template…")),
        Some("notebook.save-template"),
    );
    let templates = gio::Menu::new();
    for name in template_names() {
        let item = gio::MenuItem::new(Some(&name), None);
        item.set_action_and_target_value(
            Some("notebook.add-from-template"),
            Some(&name.to_variant()),
        );
        templates.append_item(&item);
    }
    // Translators: heading of the list of page templates.
    menu.append_section(Some(&gettext("Add Page from Template")), &templates);
}

/// What a template keeps of `page`: its paper, ink, pictures and text, but
/// not what only makes sense in its notebook: a PDF background, layers
/// other than the first, the bookmark and the tags.
fn template_of(page: &Page) -> Page {
    let mut template = page.clone();
    template.background = None;
    template.bookmarked = false;
    template.tags.clear();
    for stroke in &mut template.strokes {
        stroke.layer = 0;
    }
    for text in &mut template.texts {
        text.layer = 0;
    }
    template
}

fn ask_template_name(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    menu: &gio::Menu,
) {
    let Some(window) = window_of(scrolled) else {
        return;
    };
    let entry = gtk::Entry::builder()
        // Translators: example name of a page template.
        .placeholder_text(gettext("Weekly plan"))
        .activates_default(true)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Save Page as Template"))
        .body(gettext("Name the template."))
        .extra_child(&entry)
        .default_response("save")
        .close_response("cancel")
        .build();
    dialog.add_responses(&[("cancel", &gettext("Cancel")), ("save", &gettext("Save"))]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    let index = notebook::current_page(pages, scrolled);
    let (notebook, menu) = (notebook.clone(), menu.clone());
    dialog.connect_response(None, move |_, response| {
        let name = entry.text().trim().to_owned();
        if response != "save" || !kritzel_io::is_valid_name(&name) {
            return;
        }
        let page = template_of(&notebook.document.borrow().pages()[index]);
        let saved = kritzel_core::Document::from_pages(vec![page])
            .ok_or_else(|| std::io::Error::other("no page"))
            .and_then(|document| {
                std::fs::create_dir_all(templates_dir())?;
                kritzel_io::native::save(&document, 0, None, &template_path(&name))
            });
        match saved {
            Ok(()) => {
                fill_templates_menu(&menu);
                // Translators: shown after a page was saved as template.
                notebook.toast(&gettext("Template saved"));
            }
            Err(error) => {
                glib::g_warning!("kritzel", "Could not save the template: {error}");
                // Translators: shown when a template could not be saved.
                notebook.toast(&gettext("Could not save the template"));
            }
        }
    });
    dialog.present(Some(&window));
}

/// Adds a page after the one in view, made from the template `name`.
fn add_from_template(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    name: &str,
) {
    let template = kritzel_io::native::load(&template_path(name))
        .ok()
        .and_then(|document| document.pages().first().cloned());
    let Some(template) = template else {
        notebook.toast(&gettext("Could not open the template"));
        return;
    };
    let after = notebook::current_page(pages, scrolled) + 1;
    let index = notebook
        .document
        .borrow_mut()
        .insert_page_from(after, &template);
    notebook::show_change(notebook, pages, Some(Changed::PageAdded(index)));
}

/// A page found by tag: where it is and how to show it.
struct Found {
    path: PathBuf,
    number: usize,
    id: u64,
    tags: Vec<String>,
}

/// Lists the tags of all pages in the library and, for the one chosen, its
/// pages. Choosing a page opens its notebook there.
fn show_page_search(notebook: &Rc<Notebook>, scrolled: &gtk::ScrolledWindow) {
    let Some(window) = window_of(scrolled) else {
        return;
    };
    let tag_buttons = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(8)
        .build();
    let results = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let status = adw::StatusPage::builder()
        .icon_name("system-search-symbolic")
        // Translators: shown while the library is searched for page tags.
        .title(gettext("Looking for Tags…"))
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&status);
    content.append(&tag_buttons);
    content.append(
        &gtk::ScrolledWindow::builder()
            .child(&results)
            .vexpand(true)
            .build(),
    );
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(gettext("Find Pages by Tag"))
        .content_width(480)
        .content_height(520)
        .child(&view)
        .build();
    dialog.present(Some(&window));

    let toasts = notebook.toasts.clone();
    let dir = library::library_dir();
    glib::spawn_future_local(async move {
        let indexed = gio::spawn_blocking(move || kritzel_io::index_pages(&dir))
            .await
            .unwrap_or_default();
        // Every page with a tag, by the tag in lower case.
        let mut by_tag: BTreeMap<String, Vec<Rc<Found>>> = BTreeMap::new();
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        for (path, entries) in indexed {
            for (position, entry) in entries.iter().enumerate() {
                let found = Rc::new(Found {
                    path: path.clone(),
                    number: position + 1,
                    id: entry.id,
                    tags: entry.tags.clone(),
                });
                for tag in &entry.tags {
                    names
                        .entry(tag.to_lowercase())
                        .or_insert_with(|| tag.clone());
                    by_tag
                        .entry(tag.to_lowercase())
                        .or_default()
                        .push(found.clone());
                }
            }
        }
        if by_tag.is_empty() {
            status.set_title(&gettext("No Tagged Pages"));
            // Translators: explains how pages get tags.
            status.set_description(Some(&gettext(
                "Add tags with Main Menu › Tags of This Page.",
            )));
            return;
        }
        status.set_visible(false);
        for (key, pages) in &by_tag {
            let button = gtk::Button::with_label(&format!("{} ({})", names[key], pages.len()));
            let (results, pages, toasts, dialog) = (
                results.clone(),
                pages.clone(),
                toasts.clone(),
                dialog.clone(),
            );
            button.connect_clicked(move |_| {
                show_results(&results, &pages, &toasts, &dialog);
            });
            tag_buttons.append(&button);
        }
    });
}

fn show_results(
    results: &gtk::ListBox,
    pages: &[Rc<Found>],
    toasts: &glib::WeakRef<adw::ToastOverlay>,
    dialog: &adw::Dialog,
) {
    while let Some(row) = results.first_child() {
        results.remove(&row);
    }
    for found in pages {
        let row = adw::ActionRow::builder()
            .title(notebook::file_title(&found.path))
            // Translators: {number} is a page number; the tags follow.
            .subtitle(
                gettext("Page {number} · {tags}")
                    .replace("{number}", &found.number.to_string())
                    .replace("{tags}", &found.tags.join(", ")),
            )
            .activatable(true)
            .build();
        let (found, toasts, dialog) = (found.clone(), toasts.clone(), dialog.clone());
        row.connect_activated(move |_| {
            dialog.close();
            if let Some(toasts) = toasts.upgrade() {
                library::open_page_in(&toasts, &found.path, found.id);
            }
        });
        results.append(&row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_link_gives_back_its_id() {
        let link = page_link("Page 3", 0xdead_beef_0123_4567);
        assert_eq!(link, "[Page 3](kritzel://page/deadbeef01234567)");
        assert_eq!(
            page_id_in("kritzel://page/deadbeef01234567"),
            Some(0xdead_beef_0123_4567)
        );
        assert_eq!(page_id_in("https://example.org"), None);
        assert_eq!(page_id_in("kritzel://page/not-hex"), None);
    }

    #[test]
    fn a_template_loses_what_belongs_to_its_notebook() {
        let mut page = Page::new(kritzel_core::PageSize::A4);
        page.bookmarked = true;
        page.tags = vec!["x".to_owned()];
        page.background = Some(kritzel_core::Background { pdf: 0, page: 0 });
        let template = template_of(&page);
        assert!(!template.bookmarked && template.tags.is_empty());
        assert_eq!(template.background, None);
    }
}
