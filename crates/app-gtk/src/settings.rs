//! The user's settings: tool choices and preferences, kept between runs in
//! `settings.json` in Kritzel's config folder (`~/.config/kritzel`).
//!
//! A plain JSON file rather than GSettings: GSettings needs a compiled
//! schema installed before the app starts, which `cargo run` does not do.
//! Fields missing in the file get their defaults, so older files keep
//! working; a broken file is replaced by the defaults.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use adw::gtk::glib;
use kritzel_core::Color;
use serde::{Deserialize, Serialize};

/// How long after a change the settings are written, so dragging a slider
/// writes once and not for every step.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Most colors a tool's palette keeps.
pub const MAX_PALETTE: usize = 8;

/// A tool's color and width, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolStyle {
    pub color: [u8; 3],
    /// Width at full pressure, in points.
    pub width: f32,
}

impl ToolStyle {
    pub fn color(&self) -> Color {
        let [red, green, blue] = self.color;
        Color::rgb(red, green, blue)
    }
}

fn rgb(color: Color) -> [u8; 3] {
    [color.red, color.green, color.blue]
}

/// Everything Kritzel remembers between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub pen: ToolStyle,
    pub highlighter: ToolStyle,
    /// The colors offered for the pen, newest custom color first.
    pub pen_palette: Vec<[u8; 3]>,
    pub highlighter_palette: Vec<[u8; 3]>,
    /// Whether the library shows its folder tree.
    pub library_sidebar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        // Colors from the GNOME palette, so they match the desktop.
        Self {
            pen: ToolStyle {
                color: [0, 0, 0],
                width: 4.0,
            },
            highlighter: ToolStyle {
                color: [0xf8, 0xe4, 0x5c],
                width: 14.0,
            },
            pen_palette: vec![
                [0x00, 0x00, 0x00],
                [0x1c, 0x71, 0xd8],
                [0xc0, 0x1c, 0x28],
                [0x26, 0xa2, 0x69],
                [0x81, 0x3d, 0x9c],
            ],
            highlighter_palette: vec![
                [0xf8, 0xe4, 0x5c],
                [0x8f, 0xf0, 0xa4],
                [0x99, 0xc1, 0xf1],
                [0xdc, 0x8a, 0xdd],
            ],
            library_sidebar: true,
        }
    }
}

impl Settings {
    /// Puts `color` first in `palette`, keeping at most `MAX_PALETTE`
    /// colors and each color once.
    pub fn remember_color(palette: &mut Vec<[u8; 3]>, color: Color) {
        let color = rgb(color);
        palette.retain(|known| *known != color);
        palette.insert(0, color);
        palette.truncate(MAX_PALETTE);
    }
}

thread_local! {
    /// GTK runs on one thread; the settings are read once and kept here.
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static SAVE_TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

fn path() -> PathBuf {
    glib::user_config_dir()
        .join("kritzel")
        .join("settings.json")
}

/// The current settings.
pub fn get() -> Settings {
    SETTINGS.with_borrow_mut(|settings| settings.get_or_insert_with(load).clone())
}

/// Changes the settings with `change` and saves them soon.
pub fn update(change: impl FnOnce(&mut Settings)) {
    SETTINGS.with_borrow_mut(|settings| change(settings.get_or_insert_with(load)));
    SAVE_TIMER.with_borrow_mut(|timer| {
        if let Some(timer) = timer.take() {
            timer.remove();
        }
        *timer = Some(glib::timeout_add_local_once(SAVE_DELAY, || {
            SAVE_TIMER.with_borrow_mut(|timer| timer.take());
            save();
        }));
    });
}

fn load() -> Settings {
    let path = path();
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            glib::g_warning!(
                "kritzel",
                "Ignoring broken settings in {}: {error}",
                path.display()
            );
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Writes the settings, replacing the file in one step. Failures are
/// logged; the settings then only last until the app closes.
fn save() {
    let settings = get();
    let path = path();
    let temporary = path.with_extension("json.saving");
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            let json = serde_json::to_vec_pretty(&settings).map_err(std::io::Error::other)?;
            std::fs::write(&temporary, json)
        })
        .and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(error) = result {
        glib::g_warning!(
            "kritzel",
            "Could not save the settings to {}: {error}",
            path.display()
        );
    }
}

/// Writes pending changes now. Called when the app quits.
pub fn save_now() {
    let pending = SAVE_TIMER.with_borrow_mut(|timer| timer.take());
    if let Some(timer) = pending {
        timer.remove();
        save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_get_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"pen": {"color": [1, 2, 3], "width": 2.5}}"#).unwrap();
        assert_eq!(settings.pen.color(), Color::rgb(1, 2, 3));
        assert_eq!(settings.highlighter, Settings::default().highlighter);
    }

    #[test]
    fn remembered_colors_come_first_and_once() {
        let mut palette = vec![[1, 1, 1], [2, 2, 2]];
        Settings::remember_color(&mut palette, Color::rgb(2, 2, 2));
        assert_eq!(palette, vec![[2, 2, 2], [1, 1, 1]]);
        for value in 10..20 {
            Settings::remember_color(&mut palette, Color::rgb(value, 0, 0));
        }
        assert_eq!(palette.len(), MAX_PALETTE);
        assert_eq!(palette[0], [19, 0, 0]);
    }
}
