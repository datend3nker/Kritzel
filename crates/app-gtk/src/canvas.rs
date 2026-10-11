//! The surface the user writes on.
//!
//! Part of the pen spike (roadmap E2): for now it only reads pen input and
//! logs it, so we can see which values a device actually delivers. Drawing
//! follows in E2.2.

use adw::gtk;
use adw::gtk::{gdk, glib};
use gtk::prelude::*;

/// GLib log domain for pen events. Show the messages with
/// `G_MESSAGES_DEBUG=kritzel cargo run`.
const LOG_DOMAIN: &str = "kritzel";

/// Creates the canvas widget.
pub fn new() -> gtk::DrawingArea {
    let canvas = gtk::DrawingArea::builder()
        .hexpand(true)
        .vexpand(true)
        .build();

    // GestureStylus only reacts to tablet tools (pen, eraser, …), not to
    // mouse or touch, and gives access to pressure and tilt.
    let stylus = gtk::GestureStylus::new();
    stylus.connect_proximity(|gesture, x, y| log_pen_event(gesture, "proximity", x, y));
    stylus.connect_down(|gesture, x, y| log_pen_event(gesture, "down", x, y));
    stylus.connect_motion(|gesture, x, y| log_pen_event(gesture, "motion", x, y));
    stylus.connect_up(|gesture, x, y| log_pen_event(gesture, "up", x, y));
    canvas.add_controller(stylus);

    canvas
}

/// Logs one pen event with every value the spike needs to look at.
///
/// Axes the device does not report are logged as `None`. `x` and `y` are in
/// widget coordinates (logical pixels).
fn log_pen_event(gesture: &gtk::GestureStylus, phase: &str, x: f64, y: f64) {
    let tool = gesture.device_tool().map(|tool| tool.tool_type());
    let is_eraser = tool == Some(gdk::DeviceToolType::Eraser);

    glib::g_debug!(
        LOG_DOMAIN,
        "pen {}: x={:.1} y={:.1} pressure={:?} tilt=({:?}, {:?}) tool={:?} eraser={}",
        phase,
        x,
        y,
        gesture.axis(gdk::AxisUse::Pressure),
        gesture.axis(gdk::AxisUse::Xtilt),
        gesture.axis(gdk::AxisUse::Ytilt),
        tool,
        is_eraser,
    );
}
