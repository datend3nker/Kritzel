//! The GTK4 and libadwaita frontend of Kritzel.
//!
//! This is the only crate that may depend on GTK or other platform libraries,
//! and the only one that produces user-visible text.

// On Windows, a release build is a window app: started from the Start menu
// it opens no console window next to its own. Debug builds keep the
// console for messages; the log file has them either way.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod canvas;
mod clipboard;
mod cursor;
mod debug;
mod endless;
mod folder_tree;
mod images;
mod layers;
mod library;
mod logging;
mod markdown_editor;
mod notebook;
mod page_tools;
mod pen;
mod preferences;
mod report;
mod saving;
mod settings;
mod sidebar;
mod toolbar;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;
use gettextrs::gettext;

/// Identifies Kritzel to the desktop: Flatpak, desktop file, D-Bus and
/// settings all use it. Changing it later breaks existing installations.
const APP_ID: &str = "io.github.datend3nker.Kritzel";

/// Name of the translation catalog: translations are looked up in
/// `<locale dir>/<language>/LC_MESSAGES/kritzel.mo`.
const GETTEXT_DOMAIN: &str = "kritzel";

/// Where the compiled translations are. Set by `build.rs`: during
/// development it points to the translations compiled by the build, packages
/// set it to their install directory. A relative path is resolved against
/// the directory of the executable, see `locale_dir`.
const LOCALE_DIR: &str = env!("KRITZEL_LOCALEDIR");

/// Version shown in the About dialog and the debug report: the package
/// version plus the Git commit, since there are no releases yet.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (", env!("KRITZEL_COMMIT"), ")");

fn main() -> glib::ExitCode {
    // First, so that problems during startup are logged too.
    logging::init();
    init_translations();
    glib::g_info!(logging::DOMAIN, "Kritzel {VERSION} started");

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|app| {
        // Spell checking in text boxes needs this once GTK is set up,
        // before any checker exists.
        libspelling::init();
        use_simple_input_method();
        install_css();
        add_app_actions(app);
        // Installed by packages, see `data/`; without it GTK falls back to
        // a generic icon.
        gtk::Window::set_default_icon_name(APP_ID);
    });
    app.connect_activate(build_window);
    app.run()
}

/// Makes dead keys work: with the input method GTK picks on Wayland
/// compositors that implement text input poorly (Hyprland), a dead key
/// like `^` on a German keyboard types nothing, and formulas need it. The
/// simple input method composes dead keys itself. It has no input method
/// editor for Chinese, Japanese or Korean; whoever needs one sets
/// `GTK_IM_MODULE`, which wins.
fn use_simple_input_method() {
    if std::env::var_os("GTK_IM_MODULE").is_some() {
        return;
    }
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_im_module(Some("simple"));
    }
}

/// Sets up gettext before any user-visible text is created.
///
/// Missing translations are not an error: gettext then returns the English
/// source strings. So failures are only logged.
fn init_translations() {
    // SAFETY: `setlocale` must not run while other threads use the locale.
    // This is the first thing `main` does, before GTK or anything else
    // starts a thread.
    unsafe {
        gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    }

    if let Err(error) = gettextrs::bindtextdomain(GETTEXT_DOMAIN, locale_dir()) {
        glib::g_warning!("kritzel", "Could not bind translations: {error}");
    }
    if let Err(error) = gettextrs::bind_textdomain_codeset(GETTEXT_DOMAIN, "UTF-8") {
        glib::g_warning!("kritzel", "Could not set translation encoding: {error}");
    }
    if let Err(error) = gettextrs::textdomain(GETTEXT_DOMAIN) {
        glib::g_warning!("kritzel", "Could not select translations: {error}");
    }
}

/// `LOCALE_DIR` as an absolute path.
///
/// On Linux, packages install to a fixed prefix and set an absolute path.
/// On Windows, users choose where Kritzel is installed, so the package sets
/// a path relative to the executable, such as `../share/locale`.
fn locale_dir() -> std::path::PathBuf {
    let dir = std::path::Path::new(LOCALE_DIR);
    if dir.is_absolute() {
        return dir.to_path_buf();
    }
    match std::env::current_exe() {
        Ok(exe) => exe.parent().unwrap_or(&exe).join(dir),
        Err(error) => {
            glib::g_warning!("kritzel", "Could not find the executable: {error}");
            dir.to_path_buf()
        }
    }
}

/// Actions of the whole app, offered by `app_menu_section` in every main
/// menu.
fn add_app_actions(app: &adw::Application) {
    let about = gio::ActionEntry::builder("about")
        .activate(|app: &adw::Application, _, _| show_about(app))
        .build();

    let detailed_logging = gio::ActionEntry::builder("detailed-logging")
        .state(logging::is_detailed().to_variant())
        .activate(|_: &adw::Application, action, _| {
            let enabled = !action
                .state()
                .and_then(|state| state.get::<bool>())
                .unwrap_or(false);
            action.set_state(&enabled.to_variant());
            logging::set_detailed(enabled);
        })
        .build();

    let preferences = gio::ActionEntry::builder("preferences")
        .activate(|app: &adw::Application, _, _| {
            if let Some(window) = app.active_window() {
                preferences::show(&window);
            }
        })
        .build();

    // Opens a notebook by name, for `[[wiki links]]` in text boxes.
    let open_note = gio::ActionEntry::builder("open-note")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate(|app: &adw::Application, _, parameter| {
            let name = parameter.and_then(|value| value.get::<String>());
            let window = app.active_window();
            let toasts = window
                .as_ref()
                .and_then(|window| window.downcast_ref::<adw::ApplicationWindow>())
                .and_then(|window| window.content())
                .and_downcast::<adw::ToastOverlay>();
            let navigation = toasts
                .as_ref()
                .and_then(|toasts| toasts.child())
                .and_downcast::<adw::NavigationView>();
            if let (Some(name), Some(toasts), Some(navigation)) = (name, toasts, navigation) {
                library::open_notebook_named(&navigation, &toasts, &name);
            }
        })
        .build();

    // Follows a link to a page; the parameter is the page's id in hex.
    let open_page = gio::ActionEntry::builder("open-page")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate(|app: &adw::Application, _, parameter| {
            let id = parameter
                .and_then(|value| value.get::<String>())
                .and_then(|text| u64::from_str_radix(&text, 16).ok());
            let toasts = app
                .active_window()
                .and_then(|window| window.downcast::<adw::ApplicationWindow>().ok())
                .and_then(|window| window.content())
                .and_downcast::<adw::ToastOverlay>();
            if let (Some(id), Some(toasts)) = (id, toasts) {
                library::open_page(&toasts, id);
            }
        })
        .build();

    app.add_action_entries([about, detailed_logging, preferences, open_note, open_page]);
    app.set_accels_for_action("app.preferences", &["<Control>comma"]);
}

/// The entries every main menu ends with: detailed logging and About.
pub fn app_menu_section() -> gio::Menu {
    let section = gio::Menu::new();
    section.append(Some(&gettext("Preferences")), Some("app.preferences"));
    section.append(
        Some(&gettext("Detailed Logging")),
        Some("app.detailed-logging"),
    );
    section.append(Some(&gettext("About Kritzel")), Some("app.about"));
    section
}

/// The About dialog doubles as the place for bug reports: its
/// "Troubleshooting" section shows the debug report and lets the user copy
/// or save it.
fn show_about(app: &adw::Application) {
    let Some(window) = app.active_window() else {
        return;
    };
    let dialog = adw::AboutDialog::builder()
        // Translators: the name of the app, usually left untranslated.
        .application_name(gettext("Kritzel"))
        .application_icon(APP_ID)
        .version(VERSION)
        .license_type(gtk::License::Gpl30)
        .website("https://github.com/datend3nker/Kritzel")
        .issue_url("https://github.com/datend3nker/Kritzel/issues")
        .debug_info(report::debug_info(&window))
        .debug_info_filename("kritzel-debug-info.txt")
        .build();
    dialog.present(Some(&window));
}

/// Registers the styles of Kritzel's own widgets for the whole app.
fn install_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().expect("GTK is initialized"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn build_window(app: &adw::Application) {
    // An `adw::ApplicationWindow` has no title bar of its own; each page of
    // the navigation view brings a header bar, including the window
    // controls and the back button.
    let navigation = adw::NavigationView::new();
    // Short messages, for example when saving fails, appear over every page.
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    navigation.add(&library_root_page(&navigation, &toasts));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        // Translators: the name of the app, usually left untranslated.
        .title(gettext("Kritzel"))
        .default_width(800)
        .default_height(600)
        .content(&toasts)
        .build();
    window.connect_close_request(|_| {
        notebook::save_all();
        settings::save_now();
        glib::Propagation::Proceed
    });
    if debug::options().simulate_stylus {
        debug::add_simulator_keys(&window);
    }
    window.present();
}

/// The page of the library's top folder.
fn library_root_page(
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
) -> adw::NavigationPage {
    // Translators: the top folder of the library, shown as its title.
    let title = gettext("Library");
    library::page(navigation, toasts, &library::library_dir(), vec![title])
}

/// Shows the library's top folder in `window` again, for example after
/// the library moved. An open notebook is saved and closed.
pub fn show_library(window: &gtk::Window) {
    let Some(toasts) = window
        .downcast_ref::<adw::ApplicationWindow>()
        .and_then(|window| window.content())
        .and_downcast::<adw::ToastOverlay>()
    else {
        return;
    };
    let Some(navigation) = toasts.child().and_downcast::<adw::NavigationView>() else {
        return;
    };
    notebook::save_all();
    navigation.replace(&[library_root_page(&navigation, &toasts)]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use adw::gtk::gio;

    // GLib refuses to start an application with an invalid ID, so a typo
    // here would only show up at runtime.
    #[test]
    fn app_id_is_valid() {
        assert!(gio::Application::id_is_valid(APP_ID));
    }
}
