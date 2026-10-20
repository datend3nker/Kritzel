//! The GTK4 and libadwaita frontend of Kritzel.
//!
//! This is the only crate that may depend on GTK or other platform libraries,
//! and the only one that produces user-visible text.

mod canvas;
mod cursor;
mod debug;
mod library;
mod notebook;
mod pen;
mod sidebar;
mod toolbar;

use adw::gtk::{self, glib};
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
/// set it to their install directory.
const LOCALE_DIR: &str = env!("KRITZEL_LOCALEDIR");

fn main() -> glib::ExitCode {
    init_translations();

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        install_css();
        // Installed by packages, see `data/`; without it GTK falls back to
        // a generic icon.
        gtk::Window::set_default_icon_name(APP_ID);
    });
    app.connect_activate(build_window);
    app.run()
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

    if let Err(error) = gettextrs::bindtextdomain(GETTEXT_DOMAIN, LOCALE_DIR) {
        glib::g_warning!("kritzel", "Could not bind translations: {error}");
    }
    if let Err(error) = gettextrs::bind_textdomain_codeset(GETTEXT_DOMAIN, "UTF-8") {
        glib::g_warning!("kritzel", "Could not set translation encoding: {error}");
    }
    if let Err(error) = gettextrs::textdomain(GETTEXT_DOMAIN) {
        glib::g_warning!("kritzel", "Could not select translations: {error}");
    }
}

/// Registers the styles of Kritzel's own widgets for the whole app.
fn install_css() {
    let css = format!("{}{}", include_str!("style.css"), toolbar::swatch_css());
    let provider = gtk::CssProvider::new();
    provider.load_from_data(&css);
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
    // Translators: the top folder of the library, shown as its title.
    let library_title = gettext("Library");
    navigation.add(&library::page(
        &navigation,
        &toasts,
        &library::library_dir(),
        vec![library_title],
    ));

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
        glib::Propagation::Proceed
    });
    if debug::options().simulate_stylus {
        debug::add_simulator_keys(&window);
    }
    window.present();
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
