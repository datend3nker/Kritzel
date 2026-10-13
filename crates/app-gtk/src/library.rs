//! The library view: the folders and notebooks of one library folder as a
//! grid.
//!
//! Kritzel starts here. Opening a folder or a notebook pushes a new page
//! onto the window's navigation view, whose back button leads back. See
//! `docs/ui.md` for the concept.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::gtk;
use adw::gtk::glib;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Document, PageSize};
use kritzel_io::native::LoadError;

use crate::notebook;

/// Name of the library folder inside the user's documents folder (ADR 0007).
const LIBRARY_FOLDER_NAME: &str = "Kritzel";

/// Size of the icon on a tile, in logical pixels.
const TILE_ICON_SIZE: i32 = 64;

/// Width of a tile, in logical pixels. Large enough to tap with a finger.
const TILE_WIDTH: i32 = 140;

/// Where the library lives: `Kritzel` in the user's documents folder, or in
/// the home folder if there is no documents folder.
pub fn library_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Documents)
        .unwrap_or_else(glib::home_dir)
        .join(LIBRARY_FOLDER_NAME)
}

/// Builds the page for the library folder at `dir`.
///
/// `path` names the folders from the library down to `dir`; it is shown as
/// the subtitle, so the user sees where they are. Problems are shown in
/// `toasts`.
pub fn page(
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    dir: &Path,
    path: Vec<String>,
) -> adw::NavigationPage {
    let title = path.last().cloned().unwrap_or_default();
    let place = Rc::new(Place {
        navigation: navigation.downgrade(),
        toasts: toasts.downgrade(),
        dir: dir.to_path_buf(),
        path: path.clone(),
    });

    let new_notebook = gtk::Button::builder()
        .icon_name("document-new-symbolic")
        .tooltip_text(gettext("New Notebook"))
        .build();
    new_notebook.connect_clicked({
        let place = place.clone();
        move |_| place.create_notebook()
    });

    let header_bar = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&title, &path.join(" › ")))
        .build();
    header_bar.pack_start(&new_notebook);

    // The content is listed again every time the page is shown, so it
    // includes notebooks created or renamed since. Watching the folder for
    // changes made outside Kritzel comes with roadmap E5.8.
    let content = adw::Bin::new();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    view.set_content(Some(&content));

    let page = adw::NavigationPage::new(&view, &title);
    page.connect_showing(move |_| content.set_child(Some(&place.content())));
    page
}

/// A library folder shown on a page, with what it needs to open folders and
/// notebooks. Holds the window's widgets weakly, since they hold the page.
struct Place {
    navigation: glib::WeakRef<adw::NavigationView>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
    dir: PathBuf,
    path: Vec<String>,
}

impl Place {
    /// The grid of folders and notebooks, or a status page if there is
    /// nothing to show.
    fn content(self: &Rc<Self>) -> gtk::Widget {
        let listing = match kritzel_io::list_folder(&self.dir) {
            Ok(listing) => listing,
            // The library folder is only created with the first notebook,
            // so a missing folder just means an empty library.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                glib::g_warning!("kritzel", "Could not list {}: {error}", self.dir.display());
                return adw::StatusPage::builder()
                    .icon_name("dialog-warning-symbolic")
                    .title(gettext("Could Not Open Folder"))
                    .build()
                    .upcast();
            }
        };

        if listing.folders.is_empty() && listing.notebooks.is_empty() {
            return adw::StatusPage::builder()
                .icon_name("folder-symbolic")
                .title(gettext("No Notebooks Yet"))
                .description(gettext("Create a new notebook to start writing."))
                .build()
                .upcast();
        }

        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .valign(gtk::Align::Start)
            .homogeneous(true)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .row_spacing(12)
            .column_spacing(12)
            .build();
        for folder in listing.folders {
            let tile = tile("folder-symbolic", &folder.name);
            let place = self.clone();
            tile.connect_clicked(move |_| place.open_folder(&folder));
            grid.append(&tile);
        }
        for notebook in listing.notebooks {
            let tile = tile("x-office-document-symbolic", &notebook.name);
            let place = self.clone();
            tile.connect_clicked(move |_| place.open_notebook(&notebook.path));
            grid.append(&tile);
        }
        gtk::ScrolledWindow::builder().child(&grid).build().upcast()
    }

    fn open_folder(&self, folder: &kritzel_io::Entry) {
        let (Some(navigation), Some(toasts)) = (self.navigation.upgrade(), self.toasts.upgrade())
        else {
            return;
        };
        let mut path = self.path.clone();
        path.push(folder.name.clone());
        navigation.push(&page(&navigation, &toasts, &folder.path, path));
    }

    fn open_notebook(&self, path: &Path) {
        match kritzel_io::native::load(path) {
            Ok(document) => self.show_notebook(document, path.to_path_buf()),
            Err(error) => {
                glib::g_warning!("kritzel", "Could not open {}: {error}", path.display());
                self.toast(&load_error_message(&error, &notebook::file_title(path)));
            }
        }
    }

    /// Creates an empty notebook in this folder, saves it so it exists as a
    /// file, and opens it.
    fn create_notebook(&self) {
        // Translators: the name of a new notebook, also its file name.
        let path = kritzel_io::new_notebook_path(&self.dir, &gettext("Untitled Notebook"));
        let document = Document::new(PageSize::A4);
        let created = std::fs::create_dir_all(&self.dir)
            .and_then(|()| kritzel_io::native::save(&document, &path));
        match created {
            Ok(()) => self.show_notebook(document, path),
            Err(error) => {
                glib::g_warning!("kritzel", "Could not create {}: {error}", path.display());
                self.toast(&gettext("Could not create a notebook"));
            }
        }
    }

    fn show_notebook(&self, document: Document, path: PathBuf) {
        let (Some(navigation), Some(toasts)) = (self.navigation.upgrade(), self.toasts.upgrade())
        else {
            return;
        };
        let title = notebook::file_title(&path);
        let view = notebook::new(document, path, &toasts);
        let page = adw::NavigationPage::new(&view, &title);
        // Leaving the notebook saves it right away, so the library and
        // other apps see the latest state.
        page.connect_hidden(|_| notebook::save_all());
        navigation.push(&page);
    }

    fn toast(&self, message: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            toasts.add_toast(adw::Toast::new(message));
        }
    }
}

/// What to tell the user when the notebook `name` cannot be opened.
fn load_error_message(error: &LoadError, name: &str) -> String {
    let message = match error {
        // Translators: {name} is the name of a notebook.
        LoadError::NotANotebook => gettext("“{name}” is not a Kritzel notebook"),
        // Translators: {name} is the name of a notebook.
        LoadError::NewerVersion(_) => gettext("“{name}” needs a newer version of Kritzel"),
        // Translators: {name} is the name of a notebook.
        LoadError::Damaged(_) => gettext("“{name}” is damaged and cannot be opened"),
        // Translators: {name} is the name of a notebook.
        LoadError::Io(_) => gettext("Could not open “{name}”"),
    };
    message.replace("{name}", name)
}

/// A tile: a card with a large icon and the name below.
fn tile(icon_name: &str, name: &str) -> gtk::Button {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(
        &gtk::Image::builder()
            .icon_name(icon_name)
            .pixel_size(TILE_ICON_SIZE)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(16)
            .build(),
    );
    gtk::Button::builder()
        .child(&content)
        .css_classes(["card"])
        .width_request(TILE_WIDTH)
        .build()
}
