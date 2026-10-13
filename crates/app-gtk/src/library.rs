//! The library view: the folders of one library folder as a grid.
//!
//! Kritzel starts here. Opening a folder or creating a notebook pushes a new
//! page onto the window's navigation view, whose back button leads back.
//! See `docs/ui.md` for the concept.

use std::path::{Path, PathBuf};

use adw::gtk;
use adw::gtk::glib;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Document, PageSize};

use crate::notebook;

/// Name of the library folder inside the user's documents folder (ADR 0007).
const LIBRARY_FOLDER_NAME: &str = "Kritzel";

/// Size of the folder icon on a tile, in logical pixels.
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
/// the subtitle, so the user sees where they are.
pub fn page(
    navigation: &adw::NavigationView,
    dir: &Path,
    path: Vec<String>,
) -> adw::NavigationPage {
    let title = path.last().cloned().unwrap_or_default();

    let new_notebook = gtk::Button::builder()
        .icon_name("document-new-symbolic")
        .tooltip_text(gettext("New Notebook"))
        .build();
    new_notebook.connect_clicked(glib::clone!(
        #[weak]
        navigation,
        move |_| open_new_notebook(&navigation)
    ));

    let header_bar = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&title, &path.join(" › ")))
        .build();
    header_bar.pack_start(&new_notebook);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    view.set_content(Some(&content(navigation, dir, &path)));

    adw::NavigationPage::new(&view, &title)
}

/// The grid of folders, or a status page if there is nothing to show.
fn content(navigation: &adw::NavigationView, dir: &Path, path: &[String]) -> gtk::Widget {
    let folders = match kritzel_io::list_folder(dir) {
        Ok(content) => content.folders,
        // The library folder is only created once something is saved
        // (roadmap E4), so a missing folder just means an empty library.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            glib::g_warning!("kritzel", "Could not list {}: {error}", dir.display());
            return adw::StatusPage::builder()
                .icon_name("dialog-warning-symbolic")
                .title(gettext("Could Not Open Folder"))
                .build()
                .upcast();
        }
    };

    if folders.is_empty() {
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
    for folder in folders {
        let mut folder_path = path.to_vec();
        folder_path.push(folder.name.clone());
        let tile = folder_tile(&folder.name);
        tile.connect_clicked(glib::clone!(
            #[weak]
            navigation,
            move |_| navigation.push(&page(&navigation, &folder.path, folder_path.clone()))
        ));
        grid.append(&tile);
    }
    gtk::ScrolledWindow::builder().child(&grid).build().upcast()
}

/// A tile for a folder: a card with a large folder icon and the name below.
fn folder_tile(name: &str) -> gtk::Button {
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
            .icon_name("folder-symbolic")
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

/// Opens an empty notebook. It is not saved yet; saving comes with the
/// native format (roadmap E4).
fn open_new_notebook(navigation: &adw::NavigationView) {
    let view = notebook::new(Document::new(PageSize::A4));
    navigation.push(&adw::NavigationPage::new(
        &view,
        &gettext("Untitled Notebook"),
    ));
}
