//! The tools in the middle of the notebook's header bar: pen, highlighter,
//! eraser, lasso or text, and color and width of the pen.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Color;

use crate::notebook::Notebook;

/// What the pen tip does on the page. The eraser end of a pen always
/// erases, whatever is chosen here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Highlighter,
    Eraser,
    /// Selects strokes to move or delete them.
    Lasso,
    /// Adds and edits text boxes.
    Text,
}

/// What the pen draws with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pen {
    pub color: Color,
    /// Stroke width at full pressure, in points.
    pub width: f32,
}

impl Pen {
    /// The pen selected when a notebook opens: the first color, medium width.
    pub const DEFAULT: Pen = Pen {
        color: Color::BLACK,
        width: 4.0,
    };

    /// The highlighter: yellow from the GNOME palette, wide enough to cover
    /// a line of handwriting. Fixed for now; the color and width buttons
    /// set the pen.
    pub const HIGHLIGHTER: Pen = Pen {
        color: Color::rgb(0xf8, 0xe4, 0x5c),
        width: 14.0,
    };
}

struct ColorPreset {
    /// Used in the CSS class of the swatch, see `swatch_css`.
    css_name: &'static str,
    label: String,
    color: Color,
}

struct WidthPreset {
    label: String,
    width: f32,
    /// Diameter of the dot on the button, in logical pixels.
    dot_size: i32,
}

/// The pen colors to choose from. Blue and red are from the GNOME color
/// palette, so they match the rest of the desktop.
fn color_presets() -> [ColorPreset; 3] {
    [
        ColorPreset {
            css_name: "black",
            // Translators: a pen color.
            label: gettext("Black"),
            color: Color::BLACK,
        },
        ColorPreset {
            css_name: "blue",
            // Translators: a pen color.
            label: gettext("Blue"),
            color: Color::rgb(0x1c, 0x71, 0xd8),
        },
        ColorPreset {
            css_name: "red",
            // Translators: a pen color.
            label: gettext("Red"),
            color: Color::rgb(0xc0, 0x1c, 0x28),
        },
    ]
}

/// The pen widths to choose from. The values are first guesses and still
/// have to be tried with a real pen.
fn width_presets() -> [WidthPreset; 3] {
    [
        WidthPreset {
            // Translators: a pen width.
            label: gettext("Fine"),
            width: 2.0,
            dot_size: 4,
        },
        WidthPreset {
            // Translators: a pen width.
            label: gettext("Medium"),
            width: Pen::DEFAULT.width,
            dot_size: 8,
        },
        WidthPreset {
            // Translators: a pen width.
            label: gettext("Thick"),
            width: 8.0,
            dot_size: 14,
        },
    ]
}

/// The CSS for the color swatches, generated from the presets so each color
/// is defined only once. The other tool styles are in `style.css`.
pub fn swatch_css() -> String {
    let Color { red, green, blue } = Pen::HIGHLIGHTER.color;
    let mut css =
        format!(".highlighter-swatch {{ background-color: rgb({red}, {green}, {blue}); }}\n");
    for preset in color_presets() {
        let Color { red, green, blue } = preset.color;
        css.push_str(&format!(
            ".pen-swatch-{} {{ background-color: rgb({red}, {green}, {blue}); }}\n",
            preset.css_name
        ));
    }
    css
}

/// Builds the tool bar. Choosing a button changes `notebook.tool` and
/// `notebook.pen`. Choosing a color or width also switches to the pen.
pub fn new(notebook: &Rc<Notebook>) -> gtk::Box {
    let pen_tool = tool_button(
        notebook,
        Tool::Pen,
        &gtk::Image::from_icon_name("document-edit-symbolic"),
        &gettext("Pen"),
        None,
    );
    // Adwaita has no highlighter icon, so the button shows a stripe in the
    // highlighter's color, like the color buttons do.
    let stripe = gtk::Box::builder()
        .css_classes(["highlighter-swatch"])
        .width_request(18)
        .height_request(8)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let highlighter_tool = tool_button(
        notebook,
        Tool::Highlighter,
        &stripe,
        &gettext("Highlighter"),
        Some(&pen_tool),
    );
    // Adwaita has no eraser icon; "clear" is the closest until Kritzel
    // ships its own icons.
    let eraser_tool = tool_button(
        notebook,
        Tool::Eraser,
        &gtk::Image::from_icon_name("edit-clear-symbolic"),
        &gettext("Eraser"),
        Some(&pen_tool),
    );
    let lasso_tool = tool_button(
        notebook,
        Tool::Lasso,
        &gtk::Image::from_icon_name("edit-select-symbolic"),
        &gettext("Lasso"),
        Some(&pen_tool),
    );
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tools.append(&pen_tool);
    tools.append(&highlighter_tool);
    tools.append(&eraser_tool);
    tools.append(&lasso_tool);
    tools.append(&tool_button(
        notebook,
        Tool::Text,
        // Present in Adwaita and in Breeze; "format-text-rich" is missing
        // from Breeze, which left the button empty there.
        &gtk::Image::from_icon_name("insert-text-symbolic"),
        &gettext("Text"),
        Some(&pen_tool),
    ));

    let colors = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut group: Option<gtk::ToggleButton> = None;
    for preset in color_presets() {
        let swatch = gtk::Box::builder()
            .css_classes(["pen-swatch", &format!("pen-swatch-{}", preset.css_name)])
            .width_request(16)
            .height_request(16)
            .build();
        let button = toggle_button(&swatch, &preset.label, group.as_ref());
        button.set_active(notebook.pen.get().color == preset.color);
        let notebook = notebook.clone();
        let pen_tool = pen_tool.clone();
        button.connect_clicked(move |_| pen_tool.set_active(true));
        button.connect_toggled(move |button| {
            if button.is_active() {
                let pen = notebook.pen.get();
                notebook.pen.set(Pen {
                    color: preset.color,
                    ..pen
                });
            }
        });
        colors.append(&button);
        group.get_or_insert(button);
    }

    let widths = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut group: Option<gtk::ToggleButton> = None;
    for preset in width_presets() {
        let dot = gtk::Box::builder()
            .css_classes(["pen-width"])
            .width_request(preset.dot_size)
            .height_request(preset.dot_size)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let button = toggle_button(&dot, &preset.label, group.as_ref());
        button.set_active(notebook.pen.get().width == preset.width);
        let notebook = notebook.clone();
        let pen_tool = pen_tool.clone();
        button.connect_clicked(move |_| pen_tool.set_active(true));
        button.connect_toggled(move |button| {
            if button.is_active() {
                let pen = notebook.pen.get();
                notebook.pen.set(Pen {
                    width: preset.width,
                    ..pen
                });
            }
        });
        widths.append(&button);
        group.get_or_insert(button);
    }

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.append(&tools);
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    bar.append(&colors);
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    bar.append(&widths);
    bar
}

/// A toggle button showing `child` that selects `tool`.
fn tool_button(
    notebook: &Rc<Notebook>,
    tool: Tool,
    child: &impl IsA<gtk::Widget>,
    label: &str,
    group: Option<&gtk::ToggleButton>,
) -> gtk::ToggleButton {
    let button = toggle_button(child, label, group);
    button.set_active(notebook.tool.get() == tool);
    let notebook = notebook.clone();
    button.connect_toggled(move |button| {
        if button.is_active() {
            notebook.tool.set(tool);
            // A selection belongs to the lasso; other tools would change
            // the strokes under it.
            notebook.clear_selection();
        }
    });
    button
}

/// A toggle button showing `child`, named `label` for tooltips and screen
/// readers. Joins the group of `group`, so only one button of the group is
/// active at a time.
fn toggle_button(
    child: &impl IsA<gtk::Widget>,
    label: &str,
    group: Option<&gtk::ToggleButton>,
) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .child(child)
        .tooltip_text(label)
        .css_classes(["flat", "circular", "pen-tool"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.set_group(group);
    button
}
