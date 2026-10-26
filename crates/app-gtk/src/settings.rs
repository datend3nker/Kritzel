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
    pub fountain: ToolStyle,
    /// The colors offered for the pen, newest custom color first.
    pub pen_palette: Vec<[u8; 3]>,
    pub highlighter_palette: Vec<[u8; 3]>,
    pub fountain_palette: Vec<[u8; 3]>,
    /// Whether the library shows its folder tree.
    pub library_sidebar: bool,
    /// Where the library is, if the user chose a folder; else `Kritzel` in
    /// the documents folder.
    pub library_dir: Option<PathBuf>,
    /// Paper of new notebooks.
    pub new_paper: PaperChoice,
    /// Page size of new notebooks; `None` for the paper size of the
    /// user's region.
    pub new_size: Option<SizeChoice>,
    /// Whether fingers write like the pen. Otherwise they scroll and zoom.
    pub fingers_write: bool,
    /// Whether the pen's side button, or the right mouse button, erases.
    /// Otherwise it does nothing.
    pub side_button_erases: bool,
    /// Folders and notebooks shown first in the library.
    pub favorites: Vec<PathBuf>,
    /// Tags of folders and notebooks, for finding them across folders.
    pub tags: std::collections::BTreeMap<PathBuf, Vec<String>>,
    /// Color labels of folders and notebooks, shown on their tiles.
    pub colors: std::collections::BTreeMap<PathBuf, LabelColor>,
    /// Whether text boxes are edited as plain Markdown instead of with a
    /// live preview.
    pub markdown_source_mode: bool,
}

/// The papers a new notebook can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperChoice {
    #[default]
    Blank,
    Lined,
    Squared,
    Dotted,
    Cornell,
    Planner,
}

/// The colors a folder or notebook can be marked with in the library:
/// those of the GNOME palette, so they match the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkColor {
    Blue,
    Green,
    Yellow,
    Orange,
    Red,
    Purple,
    Brown,
    /// A color of a newer Kritzel. Shown as no color, so the settings still
    /// load.
    #[serde(other)]
    Unknown,
}

impl MarkColor {
    /// The colors to choose from, in the order they are offered.
    pub const ALL: [MarkColor; 7] = [
        MarkColor::Blue,
        MarkColor::Green,
        MarkColor::Yellow,
        MarkColor::Orange,
        MarkColor::Red,
        MarkColor::Purple,
        MarkColor::Brown,
    ];

    /// The name in the settings file, also used as style class and in
    /// actions.
    pub fn id(self) -> &'static str {
        match self {
            MarkColor::Blue => "blue",
            MarkColor::Green => "green",
            MarkColor::Yellow => "yellow",
            MarkColor::Orange => "orange",
            MarkColor::Red => "red",
            MarkColor::Purple => "purple",
            MarkColor::Brown => "brown",
            MarkColor::Unknown => "unknown",
        }
    }

    /// The color with this `id`, if it is one to choose from.
    pub fn from_id(id: &str) -> Option<MarkColor> {
        Self::ALL.into_iter().find(|color| color.id() == id)
    }
}

/// The page sizes a new notebook can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeChoice {
    A4,
    Letter,
    /// An endless page as wide as the regional paper size.
    Endless,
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
            // Royal blue, the ink of school fountain pens.
            fountain: ToolStyle {
                color: [0x1a, 0x5f, 0xb4],
                width: 6.0,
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
            fountain_palette: vec![
                [0x1a, 0x5f, 0xb4],
                [0x24, 0x1f, 0x31],
                [0xa5, 0x1d, 0x2d],
                [0x26, 0xa2, 0x69],
                [0x61, 0x35, 0x83],
            ],
            library_sidebar: true,
            library_dir: None,
            new_paper: PaperChoice::Blank,
            new_size: None,
            fingers_write: false,
            side_button_erases: false,
            favorites: Vec::new(),
            tags: Default::default(),
            colors: Default::default(),
            markdown_source_mode: false,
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

impl Settings {
    /// Follows a folder or notebook that moved from `from` to `to` in the
    /// favorites, tags and colors, also what is inside a moved folder.
    pub fn favorite_moved(&mut self, from: &std::path::Path, to: &std::path::Path) {
        let moved = |path: PathBuf| match path.strip_prefix(from) {
            Ok(below) => to.join(below),
            Err(_) => path,
        };
        for favorite in &mut self.favorites {
            *favorite = moved(std::mem::take(favorite));
        }
        moved_keys(&mut self.tags, from, to);
        moved_keys(&mut self.colors, from, to);
    }

    /// Forgets favorites, tags and colors of what was at `path` or inside
    /// it, for example after it went to the trash.
    pub fn forget(&mut self, path: &std::path::Path) {
        self.favorites
            .retain(|favorite| !favorite.starts_with(path));
        self.tags.retain(|tagged, _| !tagged.starts_with(path));
        self.colors.retain(|colored, _| !colored.starts_with(path));
    }

    /// Every color label in use, in the order of `LabelColor::ALL`.
    pub fn all_colors(&self) -> Vec<LabelColor> {
        LabelColor::ALL
            .into_iter()
            .filter(|color| self.colors.values().any(|used| used == color))
            .collect()
    }

    /// Every tag in use, sorted.
    pub fn all_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.tags.values().flatten().cloned().collect();
        // Ignoring case first, so "math" and "Music" sort as people expect;
        // then by the tag itself, so equal tags end up next to each other.
        tags.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        tags.dedup();
        tags
    }
}

/// Moves the keys of `map` at `from` or inside it to `to`.
fn moved_keys<V>(
    map: &mut std::collections::BTreeMap<PathBuf, V>,
    from: &std::path::Path,
    to: &std::path::Path,
) {
    *map = std::mem::take(map)
        .into_iter()
        .map(|(path, value)| match path.strip_prefix(from) {
            Ok(below) => (to.join(below), value),
            Err(_) => (path, value),
        })
        .collect();
}

/// A color label for a folder or notebook. The colors themselves come from
/// libadwaita's palette, see `style.css`, so they suit light and dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelColor {
    Blue,
    Green,
    Yellow,
    Orange,
    Red,
    Purple,
    Brown,
}

impl LabelColor {
    pub const ALL: [LabelColor; 7] = [
        LabelColor::Blue,
        LabelColor::Green,
        LabelColor::Yellow,
        LabelColor::Orange,
        LabelColor::Red,
        LabelColor::Purple,
        LabelColor::Brown,
    ];

    /// The CSS class that gives a widget this color, see `style.css`.
    pub fn css_class(self) -> &'static str {
        match self {
            LabelColor::Blue => "label-blue",
            LabelColor::Green => "label-green",
            LabelColor::Yellow => "label-yellow",
            LabelColor::Orange => "label-orange",
            LabelColor::Red => "label-red",
            LabelColor::Purple => "label-purple",
            LabelColor::Brown => "label-brown",
        }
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
    fn favorites_follow_moves() {
        let mut settings = Settings {
            favorites: vec![
                PathBuf::from("/lib/Uni/Math.kritzel"),
                PathBuf::from("/lib/Other"),
            ],
            ..Settings::default()
        };
        settings.favorite_moved(
            std::path::Path::new("/lib/Uni"),
            std::path::Path::new("/lib/Study"),
        );
        assert_eq!(
            settings.favorites,
            [
                PathBuf::from("/lib/Study/Math.kritzel"),
                PathBuf::from("/lib/Other")
            ]
        );
    }

    #[test]
    fn each_tag_shows_once_even_among_others_that_differ_in_case() {
        let mut settings = Settings::default();
        for (path, tag) in [("/a", "exam"), ("/b", "Exam"), ("/c", "exam")] {
            settings
                .tags
                .insert(PathBuf::from(path), vec![tag.to_owned()]);
        }
        assert_eq!(settings.all_tags(), ["Exam", "exam"]);
    }

    #[test]
    fn tags_follow_moves_and_are_forgotten() {
        let mut settings = Settings::default();
        settings.tags.insert(
            PathBuf::from("/lib/Uni/Math.kritzel"),
            vec!["exam".to_owned()],
        );
        settings.favorite_moved(
            std::path::Path::new("/lib/Uni"),
            std::path::Path::new("/lib/Study"),
        );
        assert!(
            settings
                .tags
                .contains_key(&PathBuf::from("/lib/Study/Math.kritzel"))
        );
        assert_eq!(settings.all_tags(), ["exam"]);
        settings.forget(std::path::Path::new("/lib/Study"));
        assert!(settings.tags.is_empty());
    }

    #[test]
    fn colors_follow_moves_and_are_forgotten() {
        let mut settings = Settings::default();
        settings
            .colors
            .insert(PathBuf::from("/lib/Uni/Math.kritzel"), LabelColor::Red);
        settings.favorite_moved(
            std::path::Path::new("/lib/Uni"),
            std::path::Path::new("/lib/Study"),
        );
        assert_eq!(
            settings
                .colors
                .get(&PathBuf::from("/lib/Study/Math.kritzel")),
            Some(&LabelColor::Red)
        );
        assert_eq!(settings.all_colors(), [LabelColor::Red]);
        settings.forget(std::path::Path::new("/lib/Study"));
        assert!(settings.colors.is_empty());
    }

    #[test]
    fn colors_are_stored_by_name() {
        let json = serde_json::to_string(&LabelColor::Purple).unwrap();
        assert_eq!(json, "\"purple\"");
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
