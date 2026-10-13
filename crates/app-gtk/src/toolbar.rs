//! The tool bar below the header bar: color and width of the pen.
//!
//! Eraser, highlighter and lasso join it once they exist (roadmap E3.3,
//! E3.5 and E3.8).

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Color;

use crate::notebook::Notebook;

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
}

struct ColorPreset {
    /// Used in the CSS class of the swatch, see `install_css`.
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

/// Registers the styles of the tool bar buttons. Call once at startup.
pub fn install_css() {
    let mut css = String::from(
        ".pen-swatch, .pen-width { border-radius: 9999px; }\n\
         .pen-swatch { box-shadow: inset 0 0 0 1px alpha(currentColor, 0.3); }\n\
         .pen-width { background-color: currentColor; }\n",
    );
    for preset in color_presets() {
        let Color { red, green, blue } = preset.color;
        css.push_str(&format!(
            ".pen-swatch-{} {{ background-color: rgb({red}, {green}, {blue}); }}\n",
            preset.css_name
        ));
    }

    let provider = gtk::CssProvider::new();
    provider.load_from_data(&css);
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().expect("GTK is initialized"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Builds the tool bar. Choosing a button changes `notebook.pen`.
pub fn new(notebook: &Rc<Notebook>) -> gtk::Box {
    let colors = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    colors.add_css_class("linked");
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

    let widths = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    widths.add_css_class("linked");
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

    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .css_classes(["toolbar"])
        .build();
    bar.append(&colors);
    bar.append(&widths);
    bar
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
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.set_group(group);
    button
}
