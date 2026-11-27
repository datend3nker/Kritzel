//! The library view: the folders and notebooks of one library folder as a
//! grid.
//!
//! Kritzel starts here. Opening a folder or a notebook pushes a new page
//! onto the window's navigation view, whose back button leads back. See
//! `docs/ui.md` for the concept.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::gtk;
use adw::gtk::{gdk, gio, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Background, Document, Page, PageSize, Paper};

use crate::settings::LabelColor;
use kritzel_io::native::LoadError;

use crate::notebook;
use crate::settings::{PaperChoice, SizeChoice};

/// Name of the library folder inside the user's documents folder (ADR 0007).
const LIBRARY_FOLDER_NAME: &str = "Kritzel";

/// Size of the icon on a tile, in logical pixels.
const TILE_ICON_SIZE: i32 = 64;

/// Width of a tile, in logical pixels. Large enough to tap with a finger.
const TILE_WIDTH: i32 = 140;

/// Width of a notebook's page preview on its tile, in logical pixels.
pub const PREVIEW_WIDTH: i32 = 100;

/// Where the library lives: the folder chosen in the preferences, or
/// `Kritzel` in the user's documents folder, or in the home folder if there
/// is no documents folder.
pub fn library_dir() -> PathBuf {
    crate::settings::get()
        .library_dir
        .unwrap_or_else(default_library_dir)
}

/// Where the library lives unless the user chose another folder.
pub fn default_library_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Documents)
        .unwrap_or_else(glib::home_dir)
        .join(LIBRARY_FOLDER_NAME)
}

/// The papers a new notebook can have, with their names.
pub fn paper_choices() -> [(String, PaperChoice, Paper); 6] {
    [
        (gettext("Blank"), PaperChoice::Blank, Paper::Blank),
        (gettext("Lined"), PaperChoice::Lined, Paper::Lined),
        (gettext("Squared"), PaperChoice::Squared, Paper::Squared),
        (gettext("Dotted"), PaperChoice::Dotted, Paper::Dotted),
        // Translators: a paper template with a column for key words and a
        // summary at the bottom, named after Cornell University.
        (
            gettext("Cornell Notes"),
            PaperChoice::Cornell,
            Paper::Cornell,
        ),
        // Translators: a paper template with a box for each day of a week.
        (
            gettext("Weekly Planner"),
            PaperChoice::Planner,
            Paper::Planner,
        ),
    ]
}

/// The page sizes a new notebook can have, with their names, and whether
/// the page is endless.
///
/// Endless pages are not offered for now: they are too slow and buggy to
/// use (ADR 0014). Notebooks that have them still open, and
/// `SizeChoice::Endless` stays so saved settings still read.
pub fn size_choices() -> [(String, SizeChoice, PageSize, bool); 2] {
    [
        ("A4".to_owned(), SizeChoice::A4, PageSize::A4, false),
        // Translators: the US paper size.
        (
            gettext("Letter"),
            SizeChoice::Letter,
            PageSize::LETTER,
            false,
        ),
    ]
}

/// The page size new notebooks get unless the user chose one: the paper
/// size of the user's region.
pub fn regional_size() -> SizeChoice {
    if prefers_letter() {
        SizeChoice::Letter
    } else {
        SizeChoice::A4
    }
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
    // The content is listed again every time the page is shown, after every
    // change made here and when the folder changes on disk.
    let content = adw::Bin::new();
    // The folder tree beside the grid, see `folder_tree`.
    let split = adw::OverlaySplitView::builder()
        .content(&content)
        .min_sidebar_width(180.0)
        .max_sidebar_width(280.0)
        .show_sidebar(crate::settings::get().library_sidebar)
        .build();
    let place = Rc::new(Place {
        navigation: navigation.downgrade(),
        toasts: toasts.downgrade(),
        content: content.downgrade(),
        split: split.downgrade(),
        dir: dir.to_path_buf(),
        path: path.clone(),
        monitor: RefCell::default(),
        refresh_timer: RefCell::default(),
        filter: RefCell::default(),
    });
    place.watch();

    let new_menu = gio::Menu::new();
    new_menu.append(Some(&gettext("New Notebook")), Some("library.new-notebook"));
    new_menu.append(Some(&gettext("New Folder")), Some("library.new-folder"));
    new_menu.append(Some(&gettext("Import PDF…")), Some("library.import-pdf"));
    new_menu.append(
        Some(&gettext("Import Rnote File…")),
        Some("library.import-rnote"),
    );
    let new_button = gtk::MenuButton::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("New"))
        .menu_model(&new_menu)
        .build();

    let header_bar = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&title, &path.join(" › ")))
        .build();
    let sidebar_button = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text(gettext("Folders"))
        .active(split.shows_sidebar())
        .build();
    sidebar_button
        .bind_property("active", &split, "show-sidebar")
        .bidirectional()
        .build();
    sidebar_button.connect_toggled(|button| {
        let shown = button.is_active();
        crate::settings::update(|settings| settings.library_sidebar = shown);
    });
    header_bar.pack_start(&sidebar_button);
    header_bar.pack_start(&new_button);
    header_bar.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(gettext("Main Menu"))
            .menu_model(&crate::app_menu_section())
            .primary(true)
            .build(),
    );

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    view.set_content(Some(&split));
    view.insert_action_group("library", Some(&place.actions()));

    let page = adw::NavigationPage::new(&view, &title);
    if path.len() == 1 {
        page.set_tag(Some(ROOT_TAG));
    }
    // Listed when the page starts to appear and again when it is fully
    // shown, in case a notebook being left was saved in between and has a
    // new preview.
    page.connect_showing({
        let place = place.clone();
        move |_| place.refresh()
    });
    page.connect_shown(move |_| place.refresh());
    page
}

/// A library folder shown on a page, with what it needs to open folders and
/// notebooks. Holds the window's widgets weakly, since they hold the page.
struct Place {
    navigation: glib::WeakRef<adw::NavigationView>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
    /// Where the grid goes.
    content: glib::WeakRef<adw::Bin>,
    /// Holds the folder tree as its sidebar.
    split: glib::WeakRef<adw::OverlaySplitView>,
    dir: PathBuf,
    path: Vec<String>,
    /// Reports changes to the folder made by other programs, such as a file
    /// manager or a sync tool. Kept here so it lives as long as the page.
    monitor: RefCell<Option<gio::FileMonitor>>,
    /// A pending refresh after changes on disk, see `watch`.
    refresh_timer: RefCell<Option<glib::SourceId>>,
    /// The tag or color whose folders and notebooks the top folder shows
    /// instead of its content, if one is chosen.
    filter: RefCell<Option<Filter>>,
}

/// What the library's top folder can be narrowed to.
#[derive(Clone, PartialEq)]
enum Filter {
    Tag(String),
    Color(LabelColor),
}

/// Tag of the page of the library's top folder, to go back to it.
const ROOT_TAG: &str = "library";

/// How long to wait after a change on disk before listing the folder
/// again. Saving or syncing often changes several files at once; they are
/// shown together.
const REFRESH_DELAY: Duration = Duration::from_millis(300);

impl Place {
    /// Lists the folder again whenever it changes on disk.
    ///
    /// A folder that does not exist yet, like the library before the first
    /// notebook, cannot be watched; it is listed when the page is shown.
    fn watch(self: &Rc<Self>) {
        let monitor = match gio::File::for_path(&self.dir).monitor_directory(
            gio::FileMonitorFlags::WATCH_MOVES,
            None::<&gio::Cancellable>,
        ) {
            Ok(monitor) => monitor,
            Err(error) => {
                glib::g_debug!("kritzel", "Not watching {}: {error}", self.dir.display());
                return;
            }
        };
        // Weak, since the place keeps the monitor.
        let place = Rc::downgrade(self);
        monitor.connect_changed(move |_, file, other_file, _| {
            // Hidden files are not listed, so their changes do not matter.
            // Journals change with every stroke while a notebook is open
            // (ADR 0012); listing the folder each time would cost time
            // while writing. A save moves a hidden file onto the notebook,
            // which `other_file` names.
            let visible = std::iter::once(file)
                .chain(other_file)
                .any(|file| !is_hidden(file));
            if visible && let Some(place) = place.upgrade() {
                place.refresh_soon();
            }
        });
        self.monitor.replace(Some(monitor));
    }

    /// Lists the folder again after `REFRESH_DELAY`, unless that is already
    /// planned.
    fn refresh_soon(self: &Rc<Self>) {
        if self.refresh_timer.borrow().is_some() {
            return;
        }
        let place = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(REFRESH_DELAY, move || {
            if let Some(place) = place.upgrade() {
                place.refresh_timer.take();
                place.refresh();
            }
        });
        self.refresh_timer.replace(Some(timer));
    }

    /// The actions of the page, in the group `library`. Actions on one
    /// folder or notebook take its path as a string.
    fn actions(self: &Rc<Self>) -> gio::SimpleActionGroup {
        let actions = gio::SimpleActionGroup::new();
        let add = |name: &str, with_path: bool, run: fn(&Rc<Place>, &Path)| {
            let action = gio::SimpleAction::new(name, with_path.then_some(glib::VariantTy::STRING));
            let place = self.clone();
            action.connect_activate(move |_, parameter| {
                let path = parameter
                    .and_then(|parameter| parameter.get::<String>())
                    .map(PathBuf::from)
                    .unwrap_or_default();
                run(&place, &path);
            });
            actions.add_action(&action);
        };
        add("new-notebook", false, |place, _| place.create_notebook());
        add("new-folder", false, |place, _| place.create_folder());
        add("import-pdf", false, |place, _| place.ask_pdf_to_import());
        add("import-rnote", false, |place, _| {
            place.ask_rnote_to_import()
        });
        add("rename", true, |place, path| place.ask_new_name(path));
        add("move", true, |place, path| place.ask_target_folder(path));
        add("trash", true, |place, path| place.trash(path));
        add("duplicate", true, |place, path| place.duplicate(path));
        add("favorite", true, |place, path| place.toggle_favorite(path));
        add("tags", true, |place, path| place.ask_tags(path));
        add("color", true, |place, path| place.ask_color(path));
        add("export-pdf", true, |place, path| {
            place.export(path, notebook::ExportFormat::Pdf)
        });
        add("export-rnote", true, |place, path| {
            place.export(path, notebook::ExportFormat::Rnote)
        });
        add("show-in-files", true, |place, path| {
            place.show_in_files(path)
        });
        actions
    }

    /// Lists the folder again and shows the result.
    fn refresh(self: &Rc<Self>) {
        if let Some(content) = self.content.upgrade() {
            content.set_child(Some(&self.content()));
        }
        if let Some(split) = self.split.upgrade() {
            let place = Rc::downgrade(self);
            let tree = crate::folder_tree::new(&library_dir(), &self.dir, move |dir| {
                if let Some(place) = place.upgrade() {
                    place.open_dir(&dir);
                }
            });
            split.set_sidebar(Some(&tree));
        }
    }

    /// Shows the library folder `dir`, with a page for each folder on the
    /// way, so the back button leads up the path.
    fn open_dir(&self, dir: &Path) {
        let (Some(navigation), Some(toasts)) = (self.navigation.upgrade(), self.toasts.upgrade())
        else {
            return;
        };
        let root = library_dir();
        let Ok(below) = dir.strip_prefix(&root) else {
            return;
        };
        if dir == self.dir {
            return;
        }
        navigation.pop_to_tag(ROOT_TAG);
        let mut path = root;
        let mut names = vec![gettext("Library")];
        for component in below.components() {
            path.push(component);
            names.push(component.as_os_str().to_string_lossy().into_owned());
            navigation.push(&page(&navigation, &toasts, &path, names.clone()));
        }
    }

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

        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .spacing(6)
            .build();
        // The top folder offers the tags and colors as filters, then the
        // favorites, all from anywhere in the library.
        let settings = crate::settings::get();
        let all_tags = settings.all_tags();
        let all_colors = settings.all_colors();
        if self.path.len() == 1 && !(all_tags.is_empty() && all_colors.is_empty()) {
            column.append(&self.filter_buttons(&all_tags, &all_colors));
            let filter = self.filter.borrow().clone();
            let chosen: Option<Vec<&PathBuf>> = match filter {
                Some(Filter::Tag(tag)) if all_tags.contains(&tag) => Some(
                    settings
                        .tags
                        .iter()
                        .filter(|(_, tags)| tags.contains(&tag))
                        .map(|(path, _)| path)
                        .collect(),
                ),
                Some(Filter::Color(color)) if all_colors.contains(&color) => Some(
                    settings
                        .colors
                        .iter()
                        .filter(|(_, used)| **used == color)
                        .map(|(path, _)| path)
                        .collect(),
                ),
                _ => None,
            };
            if let Some(paths) = chosen {
                let entries = paths
                    .into_iter()
                    .filter(|path| path.exists())
                    .map(|path| kritzel_io::Entry {
                        name: notebook::file_title(path),
                        path: path.clone(),
                    })
                    .collect();
                column.append(&self.grid(entries));
                return gtk::ScrolledWindow::builder()
                    .child(&column)
                    .build()
                    .upcast();
            }
        }
        let favorites = self.favorites();
        if self.path.len() == 1 && !favorites.is_empty() {
            column.append(&section_title(&gettext("Favorites")));
            column.append(&self.grid(favorites));
            // Translators: heading of everything in the library's top
            // folder, below the favorites.
            column.append(&section_title(&gettext("All")));
        }
        let entries = listing
            .folders
            .into_iter()
            .chain(listing.notebooks)
            .collect();
        column.append(&self.grid(entries));
        gtk::ScrolledWindow::builder()
            .child(&column)
            .build()
            .upcast()
    }

    /// A button per tag and per color; choosing one shows only what has
    /// it, choosing it again shows everything.
    fn filter_buttons(self: &Rc<Self>, tags: &[String], colors: &[LabelColor]) -> gtk::FlowBox {
        let buttons = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .margin_top(12)
            .column_spacing(6)
            .row_spacing(6)
            .build();
        let current = self.filter.borrow().clone();
        let filters = colors
            .iter()
            .map(|&color| {
                let button = color_swatch(color);
                (button, Filter::Color(color))
            })
            .chain(tags.iter().map(|tag| {
                let button = gtk::ToggleButton::builder()
                    .label(format!("#{tag}"))
                    .css_classes(["pill", "small"])
                    .build();
                (button, Filter::Tag(tag.clone()))
            }));
        for (button, filter) in filters {
            button.set_active(current.as_ref() == Some(&filter));
            let place = Rc::downgrade(self);
            button.connect_clicked(move |button| {
                let Some(place) = place.upgrade() else {
                    return;
                };
                *place.filter.borrow_mut() = button.is_active().then(|| filter.clone());
                place.refresh();
            });
            buttons.append(&button);
        }
        buttons
    }

    /// Asks for the color label of the folder or notebook at `path`.
    fn ask_color(self: &Rc<Self>, path: &Path) {
        let Some(window) = self.window() else {
            return;
        };
        let current = crate::settings::get().colors.get(path).copied();
        let choices = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        let none = gtk::ToggleButton::builder()
            .icon_name("action-unavailable-symbolic")
            .tooltip_text(gettext("No Color"))
            .active(current.is_none())
            .css_classes(["circular"])
            .build();
        choices.append(&none);
        let swatches: Vec<(LabelColor, gtk::ToggleButton)> = LabelColor::ALL
            .into_iter()
            .map(|color| {
                let swatch = color_swatch(color);
                swatch.set_group(Some(&none));
                swatch.set_active(current == Some(color));
                choices.append(&swatch);
                (color, swatch)
            })
            .collect();
        let dialog = adw::MessageDialog::builder()
            .transient_for(&window)
            .modal(true)
            .heading(gettext("Color"))
            .extra_child(&choices)
            .default_response("save")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", &gettext("Cancel")), ("save", &gettext("Save"))]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        let place = self.clone();
        let path = path.to_path_buf();
        dialog.connect_response(None, move |_, response| {
            if response != "save" {
                return;
            }
            let chosen = swatches
                .iter()
                .find(|(_, swatch)| swatch.is_active())
                .map(|(color, _)| *color);
            crate::settings::update(|settings| match chosen {
                Some(color) => {
                    settings.colors.insert(path.clone(), color);
                }
                None => {
                    settings.colors.remove(&path);
                }
            });
            place.refresh();
        });
        dialog.present();
    }

    /// Asks for the tags of the folder or notebook at `path`, separated by
    /// commas.
    fn ask_tags(self: &Rc<Self>, path: &Path) {
        let Some(window) = self.window() else {
            return;
        };
        let current = crate::settings::get()
            .tags
            .get(path)
            .map(|tags| tags.join(", "))
            .unwrap_or_default();
        let entry = gtk::Entry::builder()
            .text(&current)
            // Translators: example tags, separated by commas.
            .placeholder_text(gettext("exam, semester 3"))
            .activates_default(true)
            .build();
        let dialog = adw::MessageDialog::builder()
            .transient_for(&window)
            .modal(true)
            .heading(gettext("Tags"))
            .body(gettext("Separate tags with commas."))
            .extra_child(&entry)
            .default_response("save")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", &gettext("Cancel")), ("save", &gettext("Save"))]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        let place = self.clone();
        let path = path.to_path_buf();
        dialog.connect_response(None, move |_, response| {
            if response != "save" {
                return;
            }
            let text = entry.text();
            let mut tags: Vec<String> = text
                .split(',')
                .map(|tag| tag.trim().trim_start_matches('#').to_owned())
                .filter(|tag| !tag.is_empty())
                .collect();
            tags.dedup();
            crate::settings::update(|settings| {
                if tags.is_empty() {
                    settings.tags.remove(&path);
                } else {
                    settings.tags.insert(path.clone(), tags);
                }
            });
            place.refresh();
        });
        dialog.present();
    }

    /// The favorites that still exist, as entries.
    fn favorites(&self) -> Vec<kritzel_io::Entry> {
        crate::settings::get()
            .favorites
            .into_iter()
            .filter(|path| path.exists())
            .map(|path| kritzel_io::Entry {
                name: notebook::file_title(&path),
                path,
            })
            .collect()
    }

    /// Tiles for `entries`, folders and notebooks, in a grid.
    fn grid(self: &Rc<Self>, entries: Vec<kritzel_io::Entry>) -> gtk::FlowBox {
        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .valign(gtk::Align::Start)
            .homogeneous(true)
            .margin_top(12)
            .row_spacing(12)
            .column_spacing(12)
            .build();
        let favorites = crate::settings::get().favorites;
        for entry in entries {
            let place = self.clone();
            let favorite = favorites.contains(&entry.path);
            let tile = if entry.path.is_dir() {
                let icon = gtk::Image::builder()
                    .icon_name("folder-symbolic")
                    .pixel_size(TILE_ICON_SIZE)
                    .build();
                tile(&icon, &entry, favorite, move |folder| {
                    // A folder right here opens on top of this page; a
                    // favorite from elsewhere with its whole path.
                    if folder.path.parent() == Some(place.dir.as_path()) {
                        place.open_folder(folder);
                    } else {
                        place.open_dir(&folder.path);
                    }
                })
            } else {
                tile(
                    &notebook_preview(&entry.path),
                    &entry,
                    favorite,
                    move |notebook| place.open_notebook(&notebook.path),
                )
            };
            self.add_drag_and_drop(&tile, &entry);
            grid.append(&tile);
        }
        grid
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
        if let (Some(navigation), Some(toasts)) = (self.navigation.upgrade(), self.toasts.upgrade())
        {
            open_notebook(&navigation, &toasts, path, || ());
        }
    }

    /// Creates an empty notebook in this folder, saves it so it exists as a
    /// file, and opens it.
    fn create_notebook(self: &Rc<Self>) {
        let Some(window) = self.window() else {
            return;
        };
        // Translators: the name of a new notebook, also its file name.
        let default_name = gettext("Untitled Notebook");
        let name = adw::EntryRow::builder()
            .title(gettext("Name"))
            .text(default_name)
            .activates_default(true)
            .build();
        // Preselected: what was chosen last time, or in the preferences.
        let (paper, size) = new_notebook_rows();

        let form = adw::PreferencesGroup::new();
        form.add(&name);
        form.add(&paper);
        form.add(&size);
        let dialog = adw::MessageDialog::builder()
            .transient_for(&window)
            .modal(true)
            .heading(gettext("New Notebook"))
            .extra_child(&form)
            .default_response("create")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("create", &gettext("Create")),
        ]);
        dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
        // Only names that can be file names, such as not empty.
        name.connect_changed({
            let dialog = dialog.clone();
            move |name| {
                dialog.set_response_enabled("create", kritzel_io::is_valid_name(&name.text()))
            }
        });

        let place = self.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "create" {
                return;
            }
            let (_, paper_choice, paper) = paper_choices()[paper.selected() as usize].clone();
            let (_, size_choice, size, endless) = size_choices()[size.selected() as usize].clone();
            crate::settings::update(|settings| {
                settings.new_paper = paper_choice;
                settings.new_size = Some(size_choice);
            });
            place.create_notebook_file(
                name.text().trim(),
                Document::with_page(size, paper, endless),
                Vec::new(),
            );
        });
        dialog.present();
    }

    /// Asks for a PDF file and imports it, see `import_pdf`.
    fn ask_pdf_to_import(self: &Rc<Self>) {
        let Some(window) = self.window() else {
            return;
        };
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("PDF Files")));
        filter.add_mime_type("application/pdf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Import PDF"))
            .filters(&filters)
            .modal(true)
            .build();
        let place = self.clone();
        dialog.open(Some(&window), None::<&gio::Cancellable>, move |result| {
            // Cancelling the dialog is an error too; there is nothing to do.
            if let Some(path) = result.ok().and_then(|file| file.path()) {
                place.import_pdf(&path);
            }
        });
    }

    /// Creates a notebook in this folder with one page for every page of the
    /// PDF at `path`, each showing that page underneath, and opens it. The
    /// notebook is named after the PDF and keeps a copy of it.
    fn import_pdf(&self, path: &Path) {
        let name = notebook::file_title(path);
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                glib::g_warning!("kritzel", "Could not read {}: {error}", path.display());
                // Translators: {name} is the name of a PDF file.
                self.toast(&gettext("Could not read “{name}”").replace("{name}", &name));
                return;
            }
        };
        let pdf = match kritzel_pdf::PdfFile::open(&bytes) {
            Ok(pdf) => pdf,
            Err(error) => {
                self.toast(&pdf_error_message(error, &name));
                return;
            }
        };
        let pages: Vec<Page> = (0..pdf.page_count())
            .filter_map(|index| {
                let mut page = Page::new(pdf.page_size(index)?);
                page.background = Some(Background {
                    pdf: 0,
                    page: index,
                });
                Some(page)
            })
            .collect();
        // Pages without a usable size, such as one of zero width.
        let left_out = pdf.page_count() - pages.len();
        let Some(document) = Document::from_parts(pages, vec![Arc::from(bytes)]) else {
            self.toast(&pdf_error_message(kritzel_pdf::OpenError::Empty, &name));
            return;
        };
        self.create_notebook_file(&name, document, vec![Some(pdf)]);
        if left_out > 0 {
            // Translators: {name} is the name of a PDF file.
            let message = gettext("Some pages of “{name}” have no usable size and were left out");
            self.toast(&message.replace("{name}", &name));
        }
    }

    /// Asks for an Rnote file and imports it, see `import_rnote`.
    fn ask_rnote_to_import(self: &Rc<Self>) {
        let Some(window) = self.window() else {
            return;
        };
        // Rnote files have no registered MIME type on every system, so the
        // file name decides.
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Rnote Files")));
        filter.add_suffix("rnote");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Import Rnote File"))
            .filters(&filters)
            .modal(true)
            .build();
        let place = self.clone();
        dialog.open(Some(&window), None::<&gio::Cancellable>, move |result| {
            // Cancelling the dialog is an error too; there is nothing to do.
            if let Some(path) = result.ok().and_then(|file| file.path()) {
                place.import_rnote(&path);
            }
        });
    }

    /// Creates a notebook in this folder from the Rnote file at `path`,
    /// named after it, and opens it. Says what could not be imported.
    fn import_rnote(&self, path: &Path) {
        let name = notebook::file_title(path);
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                glib::g_warning!("kritzel", "Could not read {}: {error}", path.display());
                // Translators: {name} is the name of an Rnote file.
                self.toast(&gettext("Could not read “{name}”").replace("{name}", &name));
                return;
            }
        };
        let import = match kritzel_io::rnote::import(&bytes) {
            Ok(import) => import,
            Err(error) => {
                glib::g_warning!("kritzel", "Could not import {}: {error:?}", path.display());
                self.toast(&rnote_error_message(&error, &name));
                return;
            }
        };
        let left_out = import.left_out;
        if left_out != kritzel_io::rnote::LeftOut::default() {
            glib::g_info!("kritzel", "Left out of {}: {left_out:?}", path.display());
        }
        self.create_notebook_file(&name, import.document, Vec::new());
        if left_out.images > 0 {
            // Translators: {name} is the name of an Rnote file.
            let message = gettext("Images in “{name}” were left out; Kritzel cannot show them yet");
            self.toast(&message.replace("{name}", &name));
        }
        if left_out.unknown > 0 {
            // Translators: {name} is the name of an Rnote file.
            let message = gettext("Some objects in “{name}” could not be read and were left out");
            self.toast(&message.replace("{name}", &name));
        }
    }

    /// Saves `document` as a new notebook named `name` in this folder, so it
    /// exists as a file, and opens it. `pdfs` are its attached PDFs, read.
    fn create_notebook_file(
        &self,
        name: &str,
        document: Document,
        pdfs: Vec<Option<kritzel_pdf::PdfFile>>,
    ) {
        // A name taken from an imported file may start with a dot, which
        // would hide the notebook.
        let name = name.trim_start_matches('.');
        let untitled = gettext("Untitled Notebook");
        let name = if kritzel_io::is_valid_name(name) {
            name
        } else {
            &untitled
        };
        let path = kritzel_io::new_notebook_path(&self.dir, name);
        let created = std::fs::create_dir_all(&self.dir)
            .and_then(|()| notebook::save_with_preview(&document, &pdfs, &path));
        match created {
            // `save_with_preview` writes generation 1.
            Ok(()) => self.show_notebook(document, pdfs, path, 1, false),
            Err(error) => {
                glib::g_warning!("kritzel", "Could not create {}: {error}", path.display());
                self.toast(&gettext("Could not create a notebook"));
            }
        }
    }

    /// Creates a folder named "New Folder" here; the user renames it with
    /// its menu.
    fn create_folder(self: &Rc<Self>) {
        // Translators: the name of a new folder in the library.
        match kritzel_io::create_folder(&self.dir, &gettext("New Folder")) {
            Ok(_) => self.refresh(),
            Err(error) => {
                glib::g_warning!(
                    "kritzel",
                    "Could not create a folder in {}: {error}",
                    self.dir.display()
                );
                self.toast(&gettext("Could not create a folder"));
            }
        }
    }

    /// Asks for a new name for the folder or notebook at `path`, then
    /// renames it.
    fn ask_new_name(self: &Rc<Self>, path: &Path) {
        let Some(window) = self.window() else {
            return;
        };
        let old_name = notebook::file_title(path);
        let entry = gtk::Entry::builder()
            .text(&old_name)
            .activates_default(true)
            .build();
        let dialog = adw::MessageDialog::builder()
            .transient_for(&window)
            .modal(true)
            .heading(gettext("Rename"))
            .extra_child(&entry)
            .default_response("rename")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("rename", &gettext("Rename")),
        ]);
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        let place = self.clone();
        let path = path.to_path_buf();
        dialog.connect_response(None, move |_, response| {
            if response != "rename" {
                return;
            }
            let new_name = entry.text().trim().to_owned();
            if new_name == old_name {
                return;
            }
            match kritzel_io::rename(&path, &new_name) {
                Ok(renamed) => {
                    crate::settings::update(|settings| settings.favorite_moved(&path, &renamed));
                    place.refresh();
                }
                Err(error) => {
                    glib::g_warning!("kritzel", "Could not rename {}: {error}", path.display());
                    place.toast(&file_error_message(&error, &new_name));
                }
            }
        });
        dialog.present();
    }

    /// Asks for a folder to move the folder or notebook at `path` into,
    /// starting in the library, then moves it there.
    fn ask_target_folder(self: &Rc<Self>, path: &Path) {
        let Some(window) = self.window() else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Move To"))
            .accept_label(gettext("Move Here"))
            .initial_folder(&gio::File::for_path(library_dir()))
            .modal(true)
            .build();
        let place = self.clone();
        let path = path.to_path_buf();
        dialog.select_folder(Some(&window), None::<&gio::Cancellable>, move |result| {
            // Cancelling the dialog is an error too; there is nothing to do.
            let Some(target) = result.ok().and_then(|folder| folder.path()) else {
                return;
            };
            place.move_path(&path, &target);
        });
    }

    /// Moves the folder or notebook at `path` into the folder `target`,
    /// keeping its favorite star, tags and color, and shows the result.
    fn move_path(self: &Rc<Self>, path: &Path, target: &Path) {
        match kritzel_io::move_into(path, target) {
            Ok(moved) => {
                crate::settings::update(|settings| settings.favorite_moved(path, &moved));
                self.refresh();
            }
            Err(error) => {
                glib::g_warning!("kritzel", "Could not move {}: {error}", path.display());
                self.toast(&file_error_message(&error, &notebook::file_title(path)));
            }
        }
    }

    /// Lets the tile of `entry` be dragged onto the tile of a folder, which
    /// moves it there, and, if it is a folder, take what is dropped on it.
    fn add_drag_and_drop(self: &Rc<Self>, tile: &gtk::Overlay, entry: &kritzel_io::Entry) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .content(&gdk::ContentProvider::for_value(
                &entry.path.to_string_lossy().to_value(),
            ))
            .build();
        tile.add_controller(source);
        if !entry.path.is_dir() {
            return;
        }
        let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
        target.connect_enter({
            let tile = tile.downgrade();
            move |_, _, _| {
                if let Some(tile) = tile.upgrade() {
                    tile.add_css_class("drop-hover");
                }
                gdk::DragAction::MOVE
            }
        });
        target.connect_leave({
            let tile = tile.downgrade();
            move |_| {
                if let Some(tile) = tile.upgrade() {
                    tile.remove_css_class("drop-hover");
                }
            }
        });
        target.connect_drop({
            let (place, folder) = (self.clone(), entry.path.clone());
            let tile = tile.downgrade();
            move |_, value, _, _| {
                if let Some(tile) = tile.upgrade() {
                    tile.remove_css_class("drop-hover");
                }
                let Ok(dropped) = value.get::<String>() else {
                    return false;
                };
                let dropped = PathBuf::from(dropped);
                // Onto itself or into its own content: nothing to move.
                if dropped == folder || folder.starts_with(&dropped) {
                    return false;
                }
                place.move_path(&dropped, &folder);
                true
            }
        });
        tile.add_controller(target);
    }

    /// Asks where to export the notebook at `path` as `format`, then
    /// exports it as saved, with changes from a journal.
    fn export(&self, path: &Path, format: notebook::ExportFormat) {
        let Some(toasts) = self.toasts.upgrade() else {
            return;
        };
        let file = path.to_path_buf();
        let weak_toasts = toasts.downgrade();
        let title = notebook::file_title(path);
        notebook::ask_where_to_export(&toasts, &title, format, move || {
            match kritzel_io::journal::open(&file) {
                Ok(opened) => Some(opened.document),
                Err(error) => {
                    glib::g_warning!("kritzel", "Could not open {}: {error}", file.display());
                    let message = load_error_message(&error, &notebook::file_title(&file));
                    if let Some(toasts) = weak_toasts.upgrade() {
                        toasts.add_toast(adw::Toast::new(&message));
                    }
                    None
                }
            }
        });
    }

    /// Adds the folder or notebook at `path` to the favorites, or removes
    /// it.
    fn toggle_favorite(self: &Rc<Self>, path: &Path) {
        crate::settings::update(|settings| {
            let before = settings.favorites.len();
            settings.favorites.retain(|favorite| favorite != path);
            if settings.favorites.len() == before {
                settings.favorites.push(path.to_path_buf());
            }
        });
        self.refresh();
    }

    /// Copies the notebook at `path` next to it, named "… (Copy)".
    fn duplicate(self: &Rc<Self>, path: &Path) {
        let title = notebook::file_title(path);
        // Translators: the name of a copy of the notebook {name}.
        let name = gettext("{name} (Copy)").replace("{name}", &title);
        match kritzel_io::duplicate_notebook(path, &name) {
            Ok(_) => self.refresh(),
            Err(error) => {
                glib::g_warning!("kritzel", "Could not copy {}: {error}", path.display());
                // Translators: {name} is the name of a notebook.
                let message = gettext("Could not copy “{name}”");
                self.toast(&message.replace("{name}", &title));
            }
        }
    }

    /// Opens the file manager at the folder or notebook at `path`.
    fn show_in_files(&self, path: &Path) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        let place_toasts = self.toasts.clone();
        launcher.open_containing_folder(
            self.window().as_ref(),
            None::<&gio::Cancellable>,
            move |result| {
                if let Err(error) = result {
                    glib::g_warning!("kritzel", "Could not open the file manager: {error}");
                    if let Some(toasts) = place_toasts.upgrade() {
                        toasts.add_toast(adw::Toast::new(&gettext(
                            "Could not open the file manager",
                        )));
                    }
                }
            },
        );
    }

    /// Moves the folder or notebook at `path` to the system trash, from
    /// where the user can restore it with the file manager.
    fn trash(self: &Rc<Self>, path: &Path) {
        let name = notebook::file_title(path);
        match gio::File::for_path(path).trash(None::<&gio::Cancellable>) {
            Ok(()) => {
                // A journal belongs to its notebook; alone it is useless.
                kritzel_io::journal::remove_journals_before(path, u64::MAX);
                crate::settings::update(|settings| settings.forget(path));
                self.refresh();
                // Translators: {name} is the name of a folder or notebook.
                self.toast(&gettext("“{name}” moved to the trash").replace("{name}", &name));
            }
            Err(error) => {
                glib::g_warning!("kritzel", "Could not trash {}: {error}", path.display());
                // Translators: {name} is the name of a folder or notebook.
                let message = gettext("Could not move “{name}” to the trash");
                self.toast(&message.replace("{name}", &name));
            }
        }
    }

    /// The window the page is shown in, as parent for dialogs.
    fn window(&self) -> Option<gtk::Window> {
        self.toasts.upgrade()?.root()?.downcast().ok()
    }

    /// Opens the notebook view, see `notebook::new` for the arguments.
    fn show_notebook(
        &self,
        document: Document,
        pdfs: Vec<Option<kritzel_pdf::PdfFile>>,
        path: PathBuf,
        generation: u64,
        recovered: bool,
    ) {
        if let (Some(navigation), Some(toasts)) = (self.navigation.upgrade(), self.toasts.upgrade())
        {
            let page = loading_page(&notebook::file_title(&path));
            navigation.push(&page);
            let view = notebook::new(document, pdfs, path.clone(), generation, recovered, &toasts);
            show_view(&navigation, &page, &view, path);
        }
    }

    fn toast(&self, message: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            toasts.add_toast(adw::Toast::new(message));
        }
    }
}

/// Whether `file` is hidden: its name starts with a dot.
fn is_hidden(file: &gio::File) -> bool {
    file.basename()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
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

/// Rows to pick the paper and page size of new notebooks, set to the
/// choices in the settings. The preferences use them too.
pub fn new_notebook_rows() -> (adw::ComboRow, adw::ComboRow) {
    let settings = crate::settings::get();
    let papers = paper_choices();
    let paper = combo_row(
        &gettext("Paper"),
        papers.iter().map(|(label, _, _)| label.as_str()),
    );
    let paper_index = papers
        .iter()
        .position(|(_, choice, _)| *choice == settings.new_paper)
        .unwrap_or(0);
    paper.set_selected(paper_index as u32);
    let sizes = size_choices();
    let size = combo_row(
        &gettext("Page Size"),
        sizes.iter().map(|(label, _, _, _)| label.as_str()),
    );
    let wanted = settings.new_size.unwrap_or_else(regional_size);
    // A saved choice that is not offered any more (endless) gives way to the
    // region's paper.
    let position = |wanted| sizes.iter().position(|(_, choice, _, _)| *choice == wanted);
    let size_index = position(wanted)
        .or_else(|| position(regional_size()))
        .unwrap_or(0);
    size.set_selected(size_index as u32);
    (paper, size)
}

/// A row that lets the user pick one of `labels`.
fn combo_row<'a>(title: &str, labels: impl Iterator<Item = &'a str>) -> adw::ComboRow {
    let labels: Vec<&str> = labels.collect();
    adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&labels))
        .build()
}

/// Whether the user's region uses US Letter paper rather than A4, judged
/// from the locale: the United States and Canada.
fn prefers_letter() -> bool {
    let locale = ["LC_ALL", "LC_PAPER", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default();
    locale.contains("_US") || locale.contains("_CA")
}

/// What to tell the user when the PDF file `name` cannot be imported.
fn pdf_error_message(error: kritzel_pdf::OpenError, name: &str) -> String {
    let message = match error {
        // Translators: {name} is the name of a PDF file.
        kritzel_pdf::OpenError::Invalid => gettext("“{name}” is not a PDF file or is damaged"),
        // Translators: {name} is the name of a PDF file.
        kritzel_pdf::OpenError::Encrypted => gettext("“{name}” is protected and cannot be opened"),
        // Translators: {name} is the name of a PDF file.
        kritzel_pdf::OpenError::Empty => gettext("“{name}” has no pages"),
    };
    message.replace("{name}", name)
}

/// What to tell the user when the Rnote file `name` cannot be imported.
fn rnote_error_message(error: &kritzel_io::rnote::RnoteError, name: &str) -> String {
    use kritzel_io::rnote::RnoteError;
    let message = match error {
        // Translators: {name} is the name of a file.
        RnoteError::NotRnote => gettext("“{name}” is not an Rnote file"),
        // Translators: {name} is the name of an Rnote file.
        RnoteError::TooOld(_) => gettext("“{name}” is from an Rnote version older than 0.5"),
        // Translators: {name} is the name of an Rnote file.
        RnoteError::TooNew(_) => gettext("“{name}” needs a newer version of Kritzel"),
        // Translators: {name} is the name of an Rnote file.
        RnoteError::Damaged(_) => gettext("“{name}” is damaged and cannot be imported"),
    };
    message.replace("{name}", name)
}

/// What to tell the user when renaming or moving to `name` failed.
fn file_error_message(error: &std::io::Error, name: &str) -> String {
    let message = match error.kind() {
        // Translators: {name} is the name of a folder or notebook.
        std::io::ErrorKind::AlreadyExists => gettext("“{name}” already exists here"),
        // Translators: {name} is what the user typed as a new name.
        std::io::ErrorKind::InvalidInput => gettext("“{name}” cannot be used here"),
        // Translators: {name} is the name of a folder or notebook.
        _ => gettext("Could not change “{name}”"),
    };
    message.replace("{name}", name)
}

/// The preview of the notebook's first page stored in its file, or an icon
/// if there is none.
fn notebook_preview(path: &Path) -> gtk::Widget {
    let texture = kritzel_io::native::read_preview(path)
        .and_then(|png| gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)).ok());
    let Some(texture) = texture else {
        return gtk::Image::builder()
            .icon_name("x-office-document-symbolic")
            .pixel_size(TILE_ICON_SIZE)
            .build()
            .upcast();
    };
    let height = PREVIEW_WIDTH * texture.height() / texture.width().max(1);
    let picture = gtk::Picture::for_paintable(&texture);
    picture.set_size_request(PREVIEW_WIDTH, height);
    picture.set_can_shrink(true);
    picture.set_halign(gtk::Align::Center);
    picture.add_css_class("page");
    picture.upcast()
}

/// How long the loading page gets to paint after it slid in, before the
/// notebook's widgets are built, which blocks the interface until done.
const LOADING_PAINT_DELAY: Duration = Duration::from_millis(50);

/// Opens the notebook at `path`, with changes from its journals after a
/// crash, on top of `navigation`. Problems are shown in `toasts`.
///
/// Opening can take a while, so a page with a spinner is shown at once and
/// the notebook replaces its content when it is ready. `opened` runs then.
pub fn open_notebook(
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    path: &Path,
    opened: impl FnOnce() + 'static,
) {
    let title = notebook::file_title(path);
    // Two views of one file would overwrite each other's changes.
    if notebook::is_open(path) {
        // Translators: {name} is the name of a notebook.
        let message = gettext("“{name}” is open already").replace("{name}", &title);
        toasts.add_toast(adw::Toast::new(&message));
        return;
    }
    let page = loading_page(&title);
    // Building the notebook blocks the interface, so it waits until the
    // page has slid in; otherwise the animation stops halfway.
    let shown = Rc::new(Cell::new(false));
    page.connect_shown({
        let shown = shown.clone();
        move |_| shown.set(true)
    });
    navigation.push(&page);
    // Set when the user goes back before the notebook is ready.
    let left = Rc::new(Cell::new(false));
    let id = navigation.connect_popped({
        let (page, left) = (page.clone(), left.clone());
        move |_, popped| {
            if *popped == page {
                left.set(true);
            }
        }
    });

    let (navigation, toasts, path) = (navigation.clone(), toasts.clone(), path.to_path_buf());
    glib::spawn_future_local(async move {
        let file = path.clone();
        let result = gio::spawn_blocking(move || {
            let opened = kritzel_io::journal::open(&file)?;
            let pdfs = notebook::open_pdfs(&opened.document, &file);
            Ok::<_, kritzel_io::native::LoadError>((opened, pdfs))
        })
        .await;
        while !shown.get() && !left.get() {
            glib::timeout_future(Duration::from_millis(16)).await;
        }
        glib::timeout_future(LOADING_PAINT_DELAY).await;
        navigation.disconnect(id);
        if left.get() {
            return;
        }
        let toast = |message: &str| toasts.add_toast(adw::Toast::new(message));
        let (opened_file, pdfs) = match result {
            Ok(Ok(opened)) => opened,
            Ok(Err(error)) => {
                glib::g_warning!("kritzel", "Could not open {}: {error}", path.display());
                navigation.pop();
                toast(&load_error_message(&error, &title));
                return;
            }
            Err(_) => {
                glib::g_warning!("kritzel", "Opening {} panicked", path.display());
                navigation.pop();
                return;
            }
        };
        if opened_file.replayed > 0 {
            glib::g_info!(
                "kritzel",
                "Recovered {} unsaved steps of {}",
                opened_file.replayed,
                path.display()
            );
        }
        if let Some(problem) = &opened_file.problem {
            glib::g_warning!("kritzel", "Could not recover everything: {problem}");
            // Translators: {name} is the name of a notebook.
            let message = gettext("Some recent changes to “{name}” could not be recovered");
            toast(&message.replace("{name}", &title));
        }
        // After a journal that could not be replayed to its end, the
        // file must hold the state at once: the next journal continues
        // that state, but opening replays it only after the broken one,
        // which stops early again.
        let damaged = opened_file.problem.is_some();
        let view = notebook::new(
            opened_file.document,
            pdfs,
            path.clone(),
            opened_file.generation,
            opened_file.replayed > 0 || damaged,
            &toasts,
        );
        show_view(&navigation, &page, &view, path.clone());
        if damaged {
            notebook::save_open(&path);
        }
        opened();
    });
}

/// The page shown while a notebook opens: its name and a spinner.
fn loading_page(title: &str) -> adw::NavigationPage {
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(48)
        .height_request(48)
        .build();
    let status = adw::StatusPage::builder()
        .title(title)
        // Translators: shown under the name of a notebook while it opens.
        .description(gettext("Opening…"))
        .child(&spinner)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&status));
    adw::NavigationPage::new(&view, title)
}

/// Opens the notebook named `name` from anywhere in the library, for a
/// `[[wiki link]]`.
pub fn open_notebook_named(
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    name: &str,
) {
    match kritzel_io::find_notebook(&library_dir(), name) {
        Some(path) => open_notebook(navigation, toasts, &path, || ()),
        None => {
            // Translators: {name} is the name in a link to a notebook.
            let message = gettext("There is no notebook “{name}”").replace("{name}", name);
            toasts.add_toast(adw::Toast::new(&message));
        }
    }
}

/// Opens the notebook at `path` and shows its page with `id`, from a link
/// or a search result. A notebook that is open already is not opened
/// twice; its page is shown.
pub fn open_page_in(toasts: &adw::ToastOverlay, path: &Path, id: u64) {
    // The view is laid out a moment after it is shown.
    let show = {
        let path = path.to_path_buf();
        move || {
            glib::timeout_add_local_once(Duration::from_millis(150), move || {
                notebook::show_page(&path, id);
            });
        }
    };
    if notebook::is_open(path) {
        show();
        return;
    }
    let Some(navigation) = toasts.child().and_downcast::<adw::NavigationView>() else {
        return;
    };
    open_notebook(&navigation, toasts, path, show);
}

/// Follows a link to the page with `id`: in an open notebook, else in the
/// library, which is searched off the user interface. Says so when the page
/// is gone.
pub fn open_page(toasts: &adw::ToastOverlay, id: u64) {
    if let Some(path) = notebook::open_notebook_with_page(id) {
        open_page_in(toasts, &path, id);
        return;
    }
    let dir = library_dir();
    let toasts = toasts.clone();
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(move || {
            kritzel_io::index_pages(&dir)
                .into_iter()
                .find(|(_, entries)| entries.iter().any(|entry| entry.id == id))
                .map(|(path, _)| path)
        })
        .await
        .ok()
        .flatten();
        match found {
            Some(path) => open_page_in(&toasts, &path, id),
            None => {
                // Translators: shown when a link to a page leads nowhere,
                // for example because the page or its notebook was deleted.
                toasts.add_toast(adw::Toast::new(&gettext(
                    "The page this link points to was not found",
                )));
            }
        }
    });
}

/// Shows the `view` of the notebook saved at `notebook_path` in `page`,
/// which is on top of `navigation` already.
fn show_view(
    navigation: &adw::NavigationView,
    page: &adw::NavigationPage,
    view: &adw::ToolbarView,
    notebook_path: PathBuf,
) {
    page.set_child(Some(view));
    // Leaving the notebook saves it right away, so the library and other
    // apps see the latest state.
    page.connect_hiding(|_| notebook::save_all());
    // Once the page is gone the notebook can be opened again. Covering it
    // with another page, for a link to a second notebook, does not count.
    let handler = Rc::new(RefCell::new(None));
    let id = navigation.connect_popped({
        let handler = handler.clone();
        let page = page.clone();
        move |navigation, popped| {
            if *popped == page {
                notebook::close(&notebook_path);
                if let Some(id) = handler.take() {
                    navigation.disconnect(id);
                }
            }
        }
    });
    handler.replace(Some(id));
}

/// A heading above a group of tiles.
fn section_title(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .margin_top(12)
        .css_classes(["heading"])
        .build()
}

/// A tile for the folder or notebook `entry`, showing `image`. `favorite`
/// adds a star and changes the menu entry.
fn tile(
    image: &impl IsA<gtk::Widget>,
    entry: &kritzel_io::Entry,
    favorite: bool,
    open: impl Fn(&kritzel_io::Entry) + 'static,
) -> gtk::Overlay {
    let tags = crate::settings::get()
        .tags
        .get(&entry.path)
        .cloned()
        .unwrap_or_default();
    let color = crate::settings::get().colors.get(&entry.path).copied();
    let card = card(image, &entry.name, &tags, color);
    let opened = entry.clone();
    card.connect_clicked(move |_| open(&opened));

    let path = entry.path.to_string_lossy().into_owned();
    let menu = gio::Menu::new();
    let item = |label: String, action: &str| {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&path.to_variant()));
        item
    };
    let edit = gio::Menu::new();
    edit.append_item(&item(
        if favorite {
            gettext("Remove from Favorites")
        } else {
            gettext("Add to Favorites")
        },
        "library.favorite",
    ));
    edit.append_item(&item(gettext("Tags…"), "library.tags"));
    edit.append_item(&item(gettext("Color…"), "library.color"));
    edit.append_item(&item(gettext("Rename…"), "library.rename"));
    edit.append_item(&item(gettext("Move To…"), "library.move"));
    let more = gio::Menu::new();
    if entry.path.is_file() {
        edit.append_item(&item(gettext("Duplicate"), "library.duplicate"));
        more.append_item(&item(gettext("Export as PDF…"), "library.export-pdf"));
        more.append_item(&item(
            gettext("Export as Rnote File…"),
            "library.export-rnote",
        ));
    }
    menu.append_section(None, &edit);
    more.append_item(&item(
        gettext("Show in File Manager"),
        "library.show-in-files",
    ));
    menu.append_section(None, &more);
    let remove = gio::Menu::new();
    remove.append_item(&item(gettext("Move to Trash"), "library.trash"));
    menu.append_section(None, &remove);
    let menu_button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("More"))
        .menu_model(&menu)
        .css_classes(["flat", "circular"])
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(4)
        .margin_end(4)
        .build();

    // A button cannot contain another button, so the menu button lies on
    // top of the card.
    let tile = gtk::Overlay::builder().child(&card).build();
    tile.add_overlay(&menu_button);
    if favorite {
        let star = gtk::Image::builder()
            .icon_name("starred-symbolic")
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_top(10)
            .margin_start(10)
            .can_target(false)
            .tooltip_text(gettext("Favorite"))
            .build();
        tile.add_overlay(&star);
    }

    // The same menu opens with a right click, and with a long press for
    // touch screens and pens, where the pointer is.
    let popover = gtk::PopoverMenu::builder()
        .menu_model(&menu)
        .has_arrow(false)
        .halign(gtk::Align::Start)
        .build();
    popover.set_parent(&tile);
    let show_menu_at = {
        let popover = popover.clone();
        move |x: f64, y: f64| {
            popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        }
    };
    let right_click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    right_click.connect_pressed({
        let show_menu_at = show_menu_at.clone();
        move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            show_menu_at(x, y);
        }
    });
    tile.add_controller(right_click);
    let long_press = gtk::GestureLongPress::new();
    long_press.connect_pressed(move |gesture, x, y| {
        // Claimed, so the card does not open as well when the finger lifts.
        gesture.set_state(gtk::EventSequenceState::Claimed);
        show_menu_at(x, y);
    });
    tile.add_controller(long_press);
    // A popover must be removed with its parent.
    tile.connect_destroy(move |_| popover.unparent());
    tile
}

/// The card of a tile: `image` with the name and tags below, and a stripe
/// of its color label on top.
fn card(
    image: &impl IsA<gtk::Widget>,
    name: &str,
    tags: &[String],
    color: Option<LabelColor>,
) -> gtk::Button {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    if let Some(color) = color {
        content.append(
            &gtk::Box::builder()
                .css_classes(["label-stripe", color.css_class()])
                .build(),
        );
    }
    content.append(image);
    let title = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::Center)
        .build();
    title.append(
        &gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(16)
            .build(),
    );
    content.append(&title);
    if !tags.is_empty() {
        let tags: Vec<String> = tags.iter().map(|tag| format!("#{tag}")).collect();
        content.append(
            &gtk::Label::builder()
                .label(tags.join(" "))
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(16)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
    }
    gtk::Button::builder()
        .child(&content)
        .css_classes(["card"])
        .width_request(TILE_WIDTH)
        .build()
}

/// A round button in the color of `color`, named for screen readers.
fn color_swatch(color: LabelColor) -> gtk::ToggleButton {
    let name = color_name(color);
    let swatch = gtk::ToggleButton::builder()
        .tooltip_text(&name)
        .css_classes(["circular", "label-swatch", color.css_class()])
        .build();
    swatch.update_property(&[gtk::accessible::Property::Label(&name)]);
    swatch
}

/// The name of `color`, as shown to the user.
fn color_name(color: LabelColor) -> String {
    match color {
        LabelColor::Blue => gettext("Blue"),
        LabelColor::Green => gettext("Green"),
        LabelColor::Yellow => gettext("Yellow"),
        LabelColor::Orange => gettext("Orange"),
        LabelColor::Red => gettext("Red"),
        LabelColor::Purple => gettext("Purple"),
        LabelColor::Brown => gettext("Brown"),
    }
}
