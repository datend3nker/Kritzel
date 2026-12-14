//! Pen samples: one input event as the canvas needs it.
//!
//! GTK delivers pen input through `GestureStylus`. The canvas does not read
//! the gesture itself; it gets a `PenSample` built here. Everything after
//! this point treats every source the same way, so a source that is not a
//! real pen only has to produce samples, like the stylus simulator in
//! `debug.rs`.

use std::cell::RefCell;
use std::collections::HashSet;

use adw::gtk::{self, gdk, glib, prelude::*};

use crate::debug;

/// What produced a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    /// A pen on a graphics tablet or a pen display.
    Stylus,
    /// A mouse or touchpad.
    Mouse,
    /// The mouse acting as a pen, see `debug::simulate_stylus`.
    SimulatedStylus,
}

/// One position of the pen with everything the device reported about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenSample {
    /// Position in widget coordinates (logical pixels).
    pub x: f64,
    pub y: f64,
    /// From 0.0 to 1.0; `None` if the device has no pressure axis.
    pub pressure: Option<f64>,
    /// Tilt along x and y, from -1.0 to 1.0; `None` if not reported.
    pub tilt: Option<(f64, f64)>,
    /// Whether the eraser end of the pen is used.
    pub eraser: bool,
    pub device: Device,
    /// How many motion events GTK merged into this one since the last
    /// frame. The canvas does not draw them yet; the latency work in E2.4
    /// needs the number.
    pub backlog: usize,
    /// When the event happened, in milliseconds on GTK's event clock. Only
    /// differences between samples are meaningful.
    pub time_ms: u32,
    /// Whether the Shift key is held.
    pub shift: bool,
}

impl PenSample {
    /// Reads the current event of `gesture` at (`x`, `y`).
    ///
    /// With the stylus simulator on, mouse samples come back as pen samples.
    pub fn from_gesture(gesture: &gtk::GestureStylus, x: f64, y: f64) -> Self {
        if let Some(tool) = gesture.device_tool() {
            log_new_tool(&tool);
        }
        let tool = gesture.device_tool().map(|tool| tool.tool_type());
        let source = gesture.current_event_device().map(|device| device.source());
        let device = match source {
            Some(gdk::InputSource::Pen) => Device::Stylus,
            // Some drivers report the pen as a plain pointer but still name
            // the tool.
            _ if tool.is_some() => Device::Stylus,
            _ => Device::Mouse,
        };
        let tilt = gesture
            .axis(gdk::AxisUse::Xtilt)
            .zip(gesture.axis(gdk::AxisUse::Ytilt));
        let sample = Self {
            x,
            y,
            pressure: gesture.axis(gdk::AxisUse::Pressure),
            tilt,
            eraser: tool == Some(gdk::DeviceToolType::Eraser),
            device,
            backlog: gesture.backlog().map_or(0, |events| events.len()),
            time_ms: gesture.current_event_time(),
            shift: gesture
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK),
        };
        if sample.device == Device::Mouse && debug::options().simulate_stylus {
            debug::simulate_stylus(sample)
        } else {
            sample
        }
    }

    /// One line with every value, for the debug log. Values the device does
    /// not report show up as `None`.
    pub fn describe(&self) -> String {
        format!(
            "x={:.1} y={:.1} pressure={:?} tilt={:?} eraser={} device={:?} backlog={}",
            self.x, self.y, self.pressure, self.tilt, self.eraser, self.device, self.backlog,
        )
    }
}

/// Logs a pen tool (tip, eraser, ...) the first time it is used, so the
/// debug report shows which pens were used and which axes they offer.
fn log_new_tool(tool: &gdk::DeviceTool) {
    thread_local! {
        static SEEN: RefCell<HashSet<(gdk::DeviceToolType, u64, u64)>> = RefCell::default();
    }
    // Pen tip and eraser of one pen are separate tools, but may share the
    // serial, so the type is part of the key.
    let key = (tool.tool_type(), tool.serial(), tool.hardware_id());
    if !SEEN.with_borrow_mut(|seen| seen.insert(key)) {
        return;
    }
    glib::g_info!(
        crate::logging::DOMAIN,
        "Pen tool used: {:?}, serial {:#x}, hardware ID {:#x}, axes {:?}",
        tool.tool_type(),
        tool.serial(),
        tool.hardware_id(),
        tool.axes()
    );
}

/// Whether the current event of `gesture` comes from a finger on a touch
/// screen.
///
/// The device is asked first. A driver may still report a finger as a plain
/// mouse, for example when touch arrives as emulated pointer events; such
/// events are told apart by their type. (Assumption: this is what happens on
/// Windows, not verified there yet.)
pub fn is_touch(gesture: &gtk::GestureStylus) -> bool {
    let from_touch_screen = gesture
        .current_event_device()
        .is_some_and(|device| device.source() == gdk::InputSource::Touchscreen);
    let is_touch_event = gesture.current_event().is_some_and(|event| {
        matches!(
            event.event_type(),
            gdk::EventType::TouchBegin
                | gdk::EventType::TouchUpdate
                | gdk::EventType::TouchEnd
                | gdk::EventType::TouchCancel
        )
    });
    from_touch_screen || is_touch_event
}
