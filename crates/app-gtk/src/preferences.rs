//! The preferences dialog (roadmap E17): where the library is, what new
//! notebooks look like, and how fingers and the pen's side button act.
//! Every change is stored in the settings at once (see `settings`).

use adw::gtk::{self, gio, glib};
use adw::prelude::*;
use gettextrs::gettext;

use crate::library;
use crate::settings;

/// Shows the preferences over `window`.
pub fn show(window: &gtk::Window) {
    let dialog = adw::PreferencesDialog::builder()
        .title(gettext("Preferences"))
        .build();
    let page = adw::PreferencesPage::new();
    page.add(&library_group(window));
    page.add(&new_notebook_group());
    page.add(&input_group());
    dialog.add(&page);
    dialog.present(Some(window));
}

/// Where the library is, with a button to choose another folder and one
/// to go back to the default.
fn library_group(window: &gtk::Window) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Library"))
        .build();
    let row = adw::ActionRow::builder()
        .title(gettext("Folder"))
        .subtitle(display_path(&library::library_dir()))
        .subtitle_selectable(true)
        .build();
    let choose = gtk::Button::builder()
        .label(gettext("Choose…"))
        .valign(gtk::Align::Center)
        .build();
    let reset = gtk::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text(gettext("Use the Default Folder"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .sensitive(settings::get().library_dir.is_some())
        .build();
    row.add_suffix(&reset);
    row.add_suffix(&choose);
    group.add(&row);

    let set_library = {
        let row = row.clone();
        let reset = reset.clone();
        let window = window.downgrade();
        move |dir: Option<std::path::PathBuf>| {
            reset.set_sensitive(dir.is_some());
            settings::update(|settings| settings.library_dir = dir);
            row.set_subtitle(&display_path(&library::library_dir()));
            if let Some(window) = window.upgrade() {
                crate::show_library(&window);
            }
        }
    };
    reset.connect_clicked({
        let set_library = set_library.clone();
        move |_| set_library(None)
    });
    let window = window.downgrade();
    choose.connect_clicked(move |_| {
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Choose the Library Folder"))
            .initial_folder(&gio::File::for_path(library::library_dir()))
            .modal(true)
            .build();
        let set_library = set_library.clone();
        dialog.select_folder(
            window.upgrade().as_ref(),
            None::<&gio::Cancellable>,
            move |result| {
                // Cancelling is an error too; nothing changes then.
                if let Some(path) = result.ok().and_then(|folder| folder.path()) {
                    set_library(Some(path));
                }
            },
        );
    });
    group
}

/// Paper and page size that new notebooks start with.
fn new_notebook_group() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("New Notebooks"))
        .build();
    let (paper, size) = library::new_notebook_rows();
    paper.connect_selected_notify(|row| {
        let choice = library::paper_choices()[row.selected() as usize].1;
        settings::update(|settings| settings.new_paper = choice);
    });
    size.connect_selected_notify(|row| {
        let choice = library::size_choices()[row.selected() as usize].1;
        settings::update(|settings| settings.new_size = Some(choice));
    });
    group.add(&paper);
    group.add(&size);
    group
}

/// How fingers and the pen's side button act on the page.
fn input_group() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Input"))
        .build();
    let current = settings::get();
    let fingers = adw::SwitchRow::builder()
        .title(gettext("Write with Fingers"))
        .subtitle(gettext(
            "Otherwise fingers scroll and zoom, and a resting hand leaves no ink",
        ))
        .active(current.fingers_write)
        .build();
    fingers.connect_active_notify(|row| {
        let active = row.is_active();
        settings::update(|settings| settings.fingers_write = active);
        crate::notebook::apply_finger_setting();
    });
    let side_button = adw::SwitchRow::builder()
        .title(gettext("Side Button Erases"))
        .subtitle(gettext(
            "Holding the pen's side button, or the right mouse button, erases",
        ))
        .active(current.side_button_erases)
        .build();
    side_button.connect_active_notify(|row| {
        let active = row.is_active();
        settings::update(|settings| settings.side_button_erases = active);
    });
    group.add(&fingers);
    group.add(&side_button);
    group
}

/// `path` for showing, with the home folder as `~`.
fn display_path(path: &std::path::Path) -> String {
    let home = glib::home_dir();
    match path.strip_prefix(&home) {
        Ok(below) => format!("~/{}", below.display()),
        Err(_) => path.display().to_string(),
    }
}
