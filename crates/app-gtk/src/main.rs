//! The GTK4 and libadwaita frontend of Kritzel.
//!
//! This is the only crate that may depend on GTK or other platform libraries,
//! and the only one that produces user-visible text.

use adw::gtk::glib;
use adw::prelude::*;

/// Identifies Kritzel to the desktop: Flatpak, desktop file, D-Bus and
/// settings all use it. Changing it later breaks existing installations.
const APP_ID: &str = "io.github.datend3nker.Kritzel";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_window);
    app.run()
}

fn build_window(app: &adw::Application) {
    // An `adw::ApplicationWindow` has no title bar of its own; the header bar
    // in the toolbar view provides it, including the window controls.
    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&adw::HeaderBar::new());

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Kritzel")
        .default_width(800)
        .default_height(600)
        .content(&toolbar_view)
        .build();
    window.present();
}
