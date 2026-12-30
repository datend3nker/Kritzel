//! The floating bar at the bottom of the notebook: pen, fountain pen,
//! highlighter, eraser, lasso or text, then a button for the color and the
//! width of the pen, fountain pen or highlighter.
//!
//! Pen, fountain pen and highlighter each have their own color, width and
//! palette, and show their color and width on their button. The color and
//! width button changes those of the fountain pen or highlighter while it is
//! chosen, else those of the pen. Tapping a tool that is already chosen opens
//! the same choices. Every choice is kept in the settings (see `settings`),
//! so the next notebook starts with it.

use std::cell::Cell;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Color;
use serde::{Deserialize, Serialize};

use crate::notebook::Notebook;
use crate::settings::{self, Settings, ToolStyle};

/// What the pen tip does on the page. The eraser end of a pen always
/// erases, whatever is chosen here. The names are stored in the settings, see
/// `Settings::hidden_tools`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Pen,
    /// Draws with a broad nib that the pen's tilt turns.
    Fountain,
    Highlighter,
    Eraser,
    /// Selects strokes to move or delete them.
    Lasso,
    /// Selects the object that is tapped, or those inside a rectangle, and
    /// moves them.
    Select,
    /// Adds and edits text boxes.
    Text,
    /// Draws a line, arrow, rectangle or ellipse with the pen's color and
    /// width, see `Notebook::shape`.
    Shape,
    /// Drags the page along, like the hand of a graphics program. Writes
    /// nothing.
    Hand,
}

/// What the pen or highlighter draws with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pen {
    pub color: Color,
    /// Stroke width at full pressure, in points.
    pub width: f32,
}

impl From<ToolStyle> for Pen {
    fn from(style: ToolStyle) -> Self {
        Pen {
            color: style.color(),
            width: style.width,
        }
    }
}

/// The tools that have a color and width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inked {
    Pen,
    Fountain,
    Highlighter,
}

impl Inked {
    /// The one the color and width buttons set while `tool` is chosen.
    fn for_tool(tool: Tool) -> Self {
        match tool {
            Tool::Highlighter => Inked::Highlighter,
            Tool::Fountain => Inked::Fountain,
            _ => Inked::Pen,
        }
    }

    /// Smallest and largest width the slider offers, in points.
    fn width_range(self) -> (f64, f64) {
        match self {
            Inked::Pen => (0.5, 20.0),
            // The width of the nib, which only lines along the lean get.
            Inked::Fountain => (1.0, 30.0),
            Inked::Highlighter => (4.0, 40.0),
        }
    }

    /// The widths of the thin, medium and thick button, in points. Medium is
    /// the default in `Settings`.
    fn width_presets(self) -> [f32; 3] {
        match self {
            Inked::Pen => [2.0, 4.0, 8.0],
            Inked::Fountain => [3.0, 6.0, 12.0],
            Inked::Highlighter => [8.0, 14.0, 24.0],
        }
    }

    fn get(self, notebook: &Notebook) -> Pen {
        match self {
            Inked::Pen => notebook.pen.get(),
            Inked::Fountain => notebook.fountain.get(),
            Inked::Highlighter => notebook.highlighter.get(),
        }
    }

    /// Sets the color and width in the notebook and in the settings.
    fn set(self, notebook: &Notebook, pen: Pen) {
        let style = ToolStyle {
            color: [pen.color.red, pen.color.green, pen.color.blue],
            width: pen.width,
        };
        match self {
            Inked::Pen => {
                notebook.pen.set(pen);
                settings::update(|settings| settings.pen = style);
            }
            Inked::Fountain => {
                notebook.fountain.set(pen);
                settings::update(|settings| settings.fountain = style);
            }
            Inked::Highlighter => {
                notebook.highlighter.set(pen);
                settings::update(|settings| settings.highlighter = style);
            }
        }
    }

    fn palette(self, settings: &Settings) -> Vec<Color> {
        let palette = match self {
            Inked::Pen => &settings.pen_palette,
            Inked::Fountain => &settings.fountain_palette,
            Inked::Highlighter => &settings.highlighter_palette,
        };
        palette
            .iter()
            .map(|&[red, green, blue]| Color::rgb(red, green, blue))
            .collect()
    }

    fn remember_color(self, color: Color) {
        settings::update(|settings| {
            let palette = match self {
                Inked::Pen => &mut settings.pen_palette,
                Inked::Fountain => &mut settings.fountain_palette,
                Inked::Highlighter => &mut settings.highlighter_palette,
            };
            Settings::remember_color(palette, color);
        });
    }
}

/// The color and width choices, which follow the chosen tool.
struct InkControls {
    notebook: Rc<Notebook>,
    /// Opens the choices.
    button: gtk::MenuButton,
    /// Holds a button per palette color, rebuilt when the tool or the
    /// palette changes.
    palette: gtk::Box,
    /// The thin, medium and thick button, in the order of
    /// `Inked::width_presets`.
    presets: [gtk::ToggleButton; 3],
    width_scale: gtk::Scale,
    /// Set while `refresh` moves the slider, which is no choice of the user.
    refreshing: Cell<bool>,
    /// The strokes on the tool buttons that show their color and width.
    samples: [gtk::DrawingArea; 3],
    /// Chosen when a color or width is picked while a tool without one,
    /// such as the eraser, is active.
    pen_tool: gtk::ToggleButton,
}

impl InkControls {
    fn inked(&self) -> Inked {
        Inked::for_tool(self.notebook.tool.get())
    }

    /// Makes sure a tool with a color is chosen before one is changed.
    fn activate_inked_tool(&self) {
        if !matches!(
            self.notebook.tool.get(),
            Tool::Pen | Tool::Fountain | Tool::Highlighter | Tool::Shape
        ) {
            self.pen_tool.set_active(true);
        }
    }

    /// Shows the palette, color and width of the current tool.
    fn refresh(self: &Rc<Self>) {
        let inked = self.inked();
        let current = inked.get(&self.notebook);

        while let Some(child) = self.palette.first_child() {
            self.palette.remove(&child);
        }
        let mut group: Option<gtk::ToggleButton> = None;
        for color in inked.palette(&settings::get()) {
            // Translators: tooltip of a color button; {color} is like #1c71d8.
            let label = gettext("Color {color}").replace(
                "{color}",
                &format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue),
            );
            let button = toggle_button(&swatch(color, 16), &label, group.as_ref());
            button.set_active(current.color == color);
            let controls = self.clone();
            button.connect_clicked(move |button| {
                if !button.is_active() {
                    return;
                }
                controls.activate_inked_tool();
                let inked = controls.inked();
                let pen = inked.get(&controls.notebook);
                inked.set(&controls.notebook, Pen { color, ..pen });
                controls.redraw();
            });
            self.palette.append(&button);
            group.get_or_insert(button);
        }
        let custom = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text(gettext("Other Color…"))
            .css_classes(["flat", "circular", "pen-tool"])
            .build();
        let controls = self.clone();
        custom.connect_clicked(move |button| controls.choose_color(button));
        self.palette.append(&custom);

        let (min, max) = inked.width_range();
        // A narrower range clamps the old value and would report it as the
        // width of the new tool.
        self.refreshing.set(true);
        self.width_scale.set_range(min, max);
        self.width_scale.set_value(f64::from(current.width));
        self.refreshing.set(false);
        self.mark_preset();
        self.redraw();
    }

    /// Changes the width of the current tool.
    fn set_width(&self, width: f32) {
        let inked = self.inked();
        let pen = inked.get(&self.notebook);
        if pen.width != width {
            // Set before the tool changes: that shows the stored width again.
            inked.set(&self.notebook, Pen { width, ..pen });
            self.activate_inked_tool();
            self.mark_preset();
            self.redraw();
        }
    }

    /// Highlights the button of the current width, if it has one.
    fn mark_preset(&self) {
        let inked = self.inked();
        let current = inked.get(&self.notebook).width;
        for (button, width) in self.presets.iter().zip(inked.width_presets()) {
            button.set_active(current == width);
        }
    }

    /// Redraws what shows the color and width of the tools.
    fn redraw(&self) {
        for sample in &self.samples {
            sample.queue_draw();
        }
        // The dots are no parents of the samples, so GTK does not redraw them
        // with them.
        for preset in &self.presets {
            if let Some(dot) = preset.child() {
                dot.queue_draw();
            }
        }
    }

    /// Opens the choices when `button` is tapped while its tool is already
    /// chosen.
    fn open_on_second_tap(self: &Rc<Self>, button: &gtk::ToggleButton) {
        // The tap that chooses the tool also arrives as a click, right after
        // the button was toggled. It must not open anything.
        let just_chosen = Rc::new(Cell::new(false));
        button.connect_toggled({
            let just_chosen = just_chosen.clone();
            move |_| {
                just_chosen.set(true);
                let just_chosen = just_chosen.clone();
                glib::idle_add_local_once(move || just_chosen.set(false));
            }
        });
        let menu = self.button.clone();
        button.connect_clicked(move |_| {
            if !just_chosen.get() {
                menu.popup();
            }
        });
    }

    /// Lets the user pick any color; it is used at once and added to the
    /// front of the tool's palette.
    fn choose_color(self: &Rc<Self>, button: &gtk::Button) {
        self.activate_inked_tool();
        let inked = self.inked();
        let current = inked.get(&self.notebook).color;
        let dialog = gtk::ColorDialog::builder()
            .title(gettext("Choose a Color"))
            .with_alpha(false)
            .modal(true)
            .build();
        let window = button.root().and_downcast::<gtk::Window>();
        let initial = gtk::gdk::RGBA::new(
            f32::from(current.red) / 255.0,
            f32::from(current.green) / 255.0,
            f32::from(current.blue) / 255.0,
            1.0,
        );
        let controls = self.clone();
        dialog.choose_rgba(
            window.as_ref(),
            Some(&initial),
            None::<&gio::Cancellable>,
            move |result| {
                // Cancelling is an error too; nothing changes then.
                let Ok(rgba) = result else {
                    return;
                };
                let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                let color = Color::rgb(
                    channel(rgba.red()),
                    channel(rgba.green()),
                    channel(rgba.blue()),
                );
                let pen = inked.get(&controls.notebook);
                inked.set(&controls.notebook, Pen { color, ..pen });
                inked.remember_color(color);
                controls.refresh();
            },
        );
    }
}

/// How far the bar is from the lower edge of the window, in pixels.
const BAR_MARGIN: i32 = 16;

/// The room at the bottom of the window that the bar takes: its margin and
/// its height, see `.tool-bar` and `.pen-tool` in `style.css`. What must not
/// lie below the bar keeps this distance.
pub const BAR_ROOM: i32 = BAR_MARGIN + 58;

/// Builds the tool bar, to be laid over the pages. Choosing a button changes
/// `notebook.tool`, `notebook.pen`, `notebook.fountain` or
/// `notebook.highlighter`.
pub fn new(notebook: &Rc<Notebook>) -> gtk::Box {
    let pen_sample = stroke_sample(notebook, Inked::Pen);
    let fountain_sample = stroke_sample(notebook, Inked::Fountain);
    let highlighter_sample = stroke_sample(notebook, Inked::Highlighter);
    let pen_tool = tool_button(
        notebook,
        Tool::Pen,
        &with_sample(draw_pen_icon, &pen_sample),
        &gettext("Pen"),
        None,
    );
    let fountain_tool = tool_button(
        notebook,
        Tool::Fountain,
        &with_sample(draw_fountain_icon, &fountain_sample),
        &gettext("Fountain Pen"),
        Some(&pen_tool),
    );
    let highlighter_tool = tool_button(
        notebook,
        Tool::Highlighter,
        &with_sample(draw_highlighter_icon, &highlighter_sample),
        &gettext("Highlighter"),
        Some(&pen_tool),
    );
    let eraser_tool = tool_button(
        notebook,
        Tool::Eraser,
        &drawn_icon(draw_eraser_icon),
        &gettext("Eraser"),
        Some(&pen_tool),
    );
    let lasso_tool = tool_button(
        notebook,
        Tool::Lasso,
        &drawn_icon(draw_lasso_icon),
        &gettext("Lasso"),
        Some(&pen_tool),
    );
    let select_tool = tool_button(
        notebook,
        Tool::Select,
        &drawn_icon(draw_select_icon),
        &gettext("Select"),
        Some(&pen_tool),
    );
    let hand_tool = tool_button(
        notebook,
        Tool::Hand,
        &drawn_icon(draw_hand_icon),
        &gettext("Hand"),
        Some(&pen_tool),
    );
    let text_tool = tool_button(
        notebook,
        Tool::Text,
        &drawn_icon(draw_text_icon),
        &gettext("Text"),
        Some(&pen_tool),
    );
    let (shape_tool, shape_menu) = shape_controls(notebook, &pen_tool);
    let tool_buttons = [
        &pen_tool,
        &fountain_tool,
        &highlighter_tool,
        &eraser_tool,
        &lasso_tool,
        &select_tool,
        &hand_tool,
        &text_tool,
        &shape_tool,
    ];
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    for button in tool_buttons {
        tools.append(button);
    }
    tools.append(&shape_menu);

    let controls = ink_controls(
        notebook,
        &pen_tool,
        [pen_sample, fountain_sample, highlighter_sample],
    );
    for button in [&pen_tool, &fountain_tool, &highlighter_tool, &shape_tool] {
        controls.open_on_second_tap(button);
    }
    // Every tool shows the colors and width it changes: the fountain pen
    // and the highlighter their own, the others the pen's.
    for button in tool_buttons {
        let controls = controls.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                controls.refresh();
            }
        });
    }
    controls.refresh();

    // In a narrow window the tools scroll sideways, so the bar never gets
    // wider than the page area.
    let scroller = gtk::ScrolledWindow::builder()
        .child(&tools)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .build();

    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::End)
        .margin_start(BAR_MARGIN)
        .margin_end(BAR_MARGIN)
        .margin_bottom(BAR_MARGIN)
        .css_classes(["tool-bar"])
        .build();
    bar.append(&scroller);
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    bar.append(&controls.button);
    // The pen is not offered: there is always a tool to write with.
    bar.append(&customize_button(
        &pen_tool,
        &[
            (Tool::Fountain, fountain_tool),
            (Tool::Highlighter, highlighter_tool),
            (Tool::Eraser, eraser_tool),
            (Tool::Lasso, lasso_tool),
            (Tool::Select, select_tool),
            (Tool::Hand, hand_tool),
            (Tool::Text, text_tool),
            (Tool::Shape, shape_tool),
        ],
    ));
    bar
}

/// The button at the end of the bar that opens a switch for each of `tools`,
/// to show or hide it. Also hides those the user has hidden before.
fn customize_button(
    pen_tool: &gtk::ToggleButton,
    tools: &[(Tool, gtk::ToggleButton)],
) -> gtk::MenuButton {
    let hidden = settings::get().hidden_tools;
    let switches = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for (tool, button) in tools {
        let tool = *tool;
        button.set_visible(!hidden.contains(&tool));
        let switch = adw::SwitchRow::builder()
            .title(button.tooltip_text().unwrap_or_default())
            .active(button.is_visible())
            .build();
        let (pen_tool, button) = (pen_tool.clone(), button.clone());
        switch.connect_active_notify(move |switch| {
            let shown = switch.is_active();
            button.set_visible(shown);
            // A tool that is not on the bar cannot stay chosen: nothing
            // would show what the pen does.
            if !shown && button.is_active() {
                pen_tool.set_active(true);
            }
            settings::update(|settings| {
                settings.hidden_tools.retain(|hidden| *hidden != tool);
                if !shown {
                    settings.hidden_tools.push(tool);
                }
            });
        });
        switches.append(&switch);
    }
    // Scrolls if the window is too low for all switches.
    let scroller = gtk::ScrolledWindow::builder()
        .child(&switches)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(450)
        .width_request(240)
        .build();
    gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .direction(gtk::ArrowType::Up)
        .popover(&gtk::Popover::builder().child(&scroller).build())
        .tooltip_text(gettext("Choose Tools"))
        .css_classes(["flat", "circular", "pen-tool"])
        .build()
}

/// The shape tool's button, which shows the chosen shape, and a menu
/// button next to it to choose the shape.
fn shape_controls(
    notebook: &Rc<Notebook>,
    group: &gtk::ToggleButton,
) -> (gtk::ToggleButton, gtk::MenuButton) {
    use kritzel_core::ShapeKind;
    let icon = shape_icon({
        let notebook = notebook.clone();
        move || notebook.shape.get()
    });
    let tool = tool_button(
        notebook,
        Tool::Shape,
        &icon,
        &gettext("Shapes"),
        Some(group),
    );

    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let popover = gtk::Popover::builder().child(&choices).build();
    for (shape, label) in [
        (ShapeKind::Line, gettext("Line")),
        (ShapeKind::Arrow, gettext("Arrow")),
        (ShapeKind::Rectangle, gettext("Rectangle")),
        (ShapeKind::Ellipse, gettext("Ellipse")),
    ] {
        let button = gtk::Button::builder()
            .child(&shape_icon(move || shape))
            .tooltip_text(&label)
            .css_classes(["flat", "pen-tool"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        let notebook = notebook.clone();
        let tool = tool.clone();
        let icon = icon.clone();
        let popover = popover.clone();
        button.connect_clicked(move |_| {
            notebook.shape.set(shape);
            icon.queue_draw();
            tool.set_active(true);
            popover.popdown();
        });
        choices.append(&button);
    }
    let menu = gtk::MenuButton::builder()
        .icon_name("pan-up-symbolic")
        .direction(gtk::ArrowType::Up)
        .popover(&popover)
        .tooltip_text(gettext("Choose Shape"))
        .css_classes(["flat"])
        .build();
    // The user can hide the tool, and the menu is of no use without it.
    tool.bind_property("visible", &menu, "visible")
        .sync_create()
        .build();
    (tool, menu)
}

/// An 18 pixel icon drawn by `draw` in the text color, like a symbolic
/// icon. Kritzel draws its tool icons itself, since icon themes such as
/// Adwaita and Breeze lack some of them.
pub fn drawn_icon(draw: fn(&gtk::cairo::Context)) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |area, cr, _, _| {
        let color = area.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        cr.set_line_width(1.5);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        draw(cr);
    });
    area
}

/// A pen, tip at the bottom left.
fn draw_pen_icon(cr: &gtk::cairo::Context) {
    cr.move_to(3.0, 15.0);
    cr.line_to(4.0, 11.0);
    cr.line_to(12.5, 2.5);
    cr.line_to(15.5, 5.5);
    cr.line_to(7.0, 14.0);
    cr.close_path();
    cr.move_to(4.0, 11.0);
    cr.line_to(7.0, 14.0);
    let _ = cr.stroke();
}

/// The nib of a fountain pen, tip at the bottom left, with its slit and
/// the breather hole.
fn draw_fountain_icon(cr: &gtk::cairo::Context) {
    cr.move_to(2.5, 15.5);
    cr.line_to(4.0, 9.5);
    cr.line_to(11.0, 3.0);
    cr.line_to(15.0, 7.0);
    cr.line_to(8.5, 14.0);
    cr.close_path();
    let _ = cr.stroke();
    cr.move_to(2.5, 15.5);
    cr.line_to(8.0, 10.0);
    let _ = cr.stroke();
    cr.arc(9.3, 8.7, 1.2, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}

/// An eraser block, tilted, with its rubber end filled.
fn draw_eraser_icon(cr: &gtk::cairo::Context) {
    cr.move_to(2.5, 11.0);
    cr.line_to(9.5, 4.0);
    cr.line_to(15.5, 10.0);
    cr.line_to(10.0, 15.5);
    cr.line_to(7.0, 15.5);
    cr.close_path();
    let _ = cr.stroke();
    cr.move_to(2.5, 11.0);
    cr.line_to(5.5, 8.0);
    cr.line_to(11.5, 14.0);
    cr.line_to(10.0, 15.5);
    cr.line_to(7.0, 15.5);
    cr.close_path();
    let _ = cr.fill();
}

/// A dashed loop with a tail, like the lasso on the page.
fn draw_lasso_icon(cr: &gtk::cairo::Context) {
    cr.set_dash(&[2.5, 2.0], 0.0);
    cr.save().ok();
    cr.translate(9.0, 7.5);
    cr.scale(7.0, 5.0);
    cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
    cr.restore().ok();
    let _ = cr.stroke();
    cr.set_dash(&[], 0.0);
    cr.move_to(5.0, 11.5);
    cr.curve_to(4.0, 14.0, 6.0, 16.0, 4.0, 16.5);
    let _ = cr.stroke();
}

/// A mouse pointer arrow.
fn draw_select_icon(cr: &gtk::cairo::Context) {
    cr.move_to(5.0, 3.0);
    cr.line_to(5.0, 14.5);
    cr.line_to(8.0, 11.5);
    cr.line_to(10.5, 16.0);
    cr.line_to(12.0, 15.0);
    cr.line_to(9.5, 10.5);
    cr.line_to(13.5, 10.5);
    cr.close_path();
    let _ = cr.stroke();
}

/// A capital T with a text cursor beside it.
/// An open hand.
fn draw_hand_icon(cr: &gtk::cairo::Context) {
    // Four fingers, and the palm below them.
    for (x, top) in [(5.0, 4.0), (8.0, 2.5), (11.0, 3.0), (14.0, 5.0)] {
        cr.move_to(x, 9.0);
        cr.line_to(x, top);
    }
    cr.move_to(5.0, 9.0);
    cr.line_to(5.0, 11.0);
    cr.curve_to(5.0, 15.0, 8.0, 16.0, 10.0, 16.0);
    cr.curve_to(13.0, 16.0, 14.0, 14.0, 14.0, 11.0);
    cr.line_to(14.0, 9.0);
    // The thumb.
    cr.move_to(5.0, 11.0);
    cr.line_to(3.0, 8.5);
    let _ = cr.stroke();
}

/// A marker with a slanted tip, pointing down.
fn draw_highlighter_icon(cr: &gtk::cairo::Context) {
    cr.move_to(5.0, 2.0);
    cr.line_to(5.0, 9.0);
    cr.line_to(7.0, 12.0);
    cr.line_to(7.0, 16.0);
    cr.line_to(11.0, 14.0);
    cr.line_to(11.0, 12.0);
    cr.line_to(13.0, 9.0);
    cr.line_to(13.0, 2.0);
    cr.move_to(5.0, 9.0);
    cr.line_to(13.0, 9.0);
    let _ = cr.stroke();
}

/// Three lines, from thin to thick.
fn draw_width_icon(cr: &gtk::cairo::Context) {
    for (y, thickness) in [(3.0, 1.0), (8.0, 2.5), (14.0, 4.5)] {
        cr.set_line_width(thickness);
        cr.move_to(3.0, y);
        cr.line_to(15.0, y);
        let _ = cr.stroke();
    }
}

fn draw_text_icon(cr: &gtk::cairo::Context) {
    cr.move_to(3.0, 4.0);
    cr.line_to(12.0, 4.0);
    cr.move_to(7.5, 4.0);
    cr.line_to(7.5, 15.0);
    cr.move_to(14.5, 9.0);
    cr.line_to(14.5, 15.0);
    let _ = cr.stroke();
}

/// A small drawing of the shape `shape()` returns, in the text color.
fn shape_icon(shape: impl Fn() -> kritzel_core::ShapeKind + 'static) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |area, cr, width, height| {
        let color = area.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        cr.set_line_width(1.5);
        let margin = 2.0;
        let (right, bottom) = (f64::from(width) - margin, f64::from(height) - margin);
        let points = kritzel_ink::shape_points(
            shape(),
            (margin as f32, margin as f32),
            (right as f32, bottom as f32),
        );
        for (x, y) in points {
            cr.line_to(f64::from(x), f64::from(y));
        }
        let _ = cr.stroke();
    });
    area
}

/// The color and width button with what it opens: the palette, three widths
/// and a slider for all others.
fn ink_controls(
    notebook: &Rc<Notebook>,
    pen_tool: &gtk::ToggleButton,
    samples: [gtk::DrawingArea; 3],
) -> Rc<InkControls> {
    let palette = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::Center)
        .build();

    let labels = [gettext("Thin"), gettext("Medium"), gettext("Thick")];
    let presets = std::array::from_fn(|index| {
        let icon = tip_dot({
            let notebook = notebook.clone();
            move || {
                let inked = Inked::for_tool(notebook.tool.get());
                Pen {
                    width: inked.width_presets()[index],
                    ..inked.get(&notebook)
                }
            }
        });
        toggle_button(&icon, &labels[index], None)
    });
    let preset_row = gtk::Box::builder()
        .spacing(16)
        .halign(gtk::Align::Center)
        .build();
    for button in &presets {
        preset_row.append(button);
    }

    let width_scale = gtk::Scale::builder()
        .orientation(gtk::Orientation::Horizontal)
        .draw_value(true)
        .digits(1)
        .width_request(220)
        .build();
    width_scale.set_increments(0.5, 2.0);
    width_scale.update_property(&[gtk::accessible::Property::Label(&gettext("Width"))]);

    let choices = gtk::Box::new(gtk::Orientation::Vertical, 8);
    choices.append(&palette);
    choices.append(&preset_row);
    choices.append(&width_scale);
    let button = gtk::MenuButton::builder()
        .child(&drawn_icon(draw_width_icon))
        .direction(gtk::ArrowType::Up)
        .popover(&gtk::Popover::builder().child(&choices).build())
        .tooltip_text(gettext("Color and Width"))
        .css_classes(["flat", "circular", "pen-tool"])
        .build();

    let controls = Rc::new(InkControls {
        notebook: notebook.clone(),
        button,
        palette,
        presets,
        width_scale,
        refreshing: Cell::new(false),
        samples,
        pen_tool: pen_tool.clone(),
    });
    controls.width_scale.connect_value_changed({
        let controls = controls.clone();
        move |scale| {
            if !controls.refreshing.get() {
                controls.set_width(scale.value() as f32);
            }
        }
    });
    for (index, button) in controls.presets.iter().enumerate() {
        let controls = controls.clone();
        button.connect_clicked(move |button| {
            controls.activate_inked_tool();
            let width = controls.inked().width_presets()[index];
            // Moving the slider changes the width.
            controls.width_scale.set_value(f64::from(width));
            // A click on the current width would switch its button off.
            button.set_active(true);
        });
    }
    controls
}

/// A dot in the color of `pen()` that grows with its width.
fn tip_dot(pen: impl Fn() -> Pen + 'static) -> gtk::DrawingArea {
    let dot = gtk::DrawingArea::builder()
        .content_width(24)
        .content_height(24)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    dot.set_draw_func(move |area, cr, width, height| {
        let pen = pen();
        let diameter = (f64::from(pen.width) * 1.2).clamp(3.0, f64::from(width.min(height)));
        set_color(cr, pen.color);
        cr.arc(
            f64::from(width) / 2.0,
            f64::from(height) / 2.0,
            diameter / 2.0,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill_preserve();
        ring(area, cr);
    });
    dot
}

/// A short stroke in the color of `inked` that gets thicker with its width.
fn stroke_sample(notebook: &Rc<Notebook>, inked: Inked) -> gtk::DrawingArea {
    let sample = gtk::DrawingArea::builder()
        .content_width(22)
        .content_height(8)
        .halign(gtk::Align::Center)
        .build();
    let notebook = notebook.clone();
    sample.set_draw_func(move |area, cr, width, height| {
        let pen = inked.get(&notebook);
        let (width, height) = (f64::from(width), f64::from(height));
        // Spread over the widths of this tool, so that all of them look
        // different. The root gives the thin ones more room. One point less
        // than the height leaves room for the ring.
        let (min, max) = inked.width_range();
        let share = ((f64::from(pen.width).clamp(min, max) - min) / (max - min)).sqrt();
        let thickness = 1.5 + share * (height - 2.5);
        let radius = thickness / 2.0;
        let middle = height / 2.0;
        let quarter = std::f64::consts::FRAC_PI_2;
        cr.arc(width - radius - 0.5, middle, radius, -quarter, quarter);
        cr.arc(radius + 0.5, middle, radius, quarter, 3.0 * quarter);
        cr.close_path();
        set_color(cr, pen.color);
        let _ = cr.fill_preserve();
        ring(area, cr);
    });
    sample
}

/// A tool icon with a stroke sample below it.
fn with_sample(icon: fn(&gtk::cairo::Context), sample: &gtk::DrawingArea) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    content.append(&drawn_icon(icon));
    content.append(sample);
    content
}

/// A round swatch of `color`, `size` logical pixels wide.
fn swatch(color: Color, size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |area, cr, width, height| {
        let radius = f64::from(width.min(height)) / 2.0;
        cr.arc(
            f64::from(width) / 2.0,
            f64::from(height) / 2.0,
            radius - 0.5,
            0.0,
            std::f64::consts::TAU,
        );
        set_color(cr, color);
        let _ = cr.fill_preserve();
        ring(area, cr);
    });
    area
}

/// Strokes the current path as a thin ring in the text color, which keeps
/// black visible on a dark bar.
fn ring(widget: &impl IsA<gtk::Widget>, cr: &gtk::cairo::Context) {
    let color = widget.color();
    cr.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        0.3,
    );
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

fn set_color(cr: &gtk::cairo::Context, color: Color) {
    cr.set_source_rgb(
        f64::from(color.red) / 255.0,
        f64::from(color.green) / 255.0,
        f64::from(color.blue) / 255.0,
    );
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
