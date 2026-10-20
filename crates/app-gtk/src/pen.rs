//! Pen samples: one input event as the canvas needs it.
//!
//! GTK delivers pen input through `GestureStylus`. The canvas does not read
//! the gesture itself; it gets a `PenSample` built here. Everything after
//! this point treats every source the same way, so a source that is not a
//! real pen only has to produce samples, like the stylus simulator in
//! `debug.rs`.

use adw::gtk::{self, gdk, prelude::*};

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
}

impl PenSample {
    /// Reads the current event of `gesture` at (`x`, `y`).
    ///
    /// With the stylus simulator on, mouse samples come back as pen samples.
    pub fn from_gesture(gesture: &gtk::GestureStylus, x: f64, y: f64) -> Self {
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

/// Whether the current event of `gesture` comes from a finger on a touch
/// screen.
pub fn is_touch(gesture: &gtk::GestureStylus) -> bool {
    gesture
        .current_event_device()
        .is_some_and(|device| device.source() == gdk::InputSource::Touchscreen)
}
