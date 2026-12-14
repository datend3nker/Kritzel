//! Pen samples: one input event as the canvas needs it.
//!
//! GTK delivers pen input through `GestureStylus`. The canvas does not read
//! the gesture itself; it gets a `PenSample` built here. Everything after
//! this point treats every source the same way, so a source that is not a
//! real pen only has to produce samples, like the stylus simulator in
//! `debug.rs`.

use std::cell::RefCell;
use std::collections::HashSet;

use adw::gtk::{self, gdk, glib, glib::translate::IntoGlib, prelude::*};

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
    /// frame. They arrive as samples of their own, see `backlog_samples`.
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

    /// The motion events GTK merged into the current one, oldest first, as
    /// samples of their own. GTK limits the rate of motion events to one per
    /// frame; without these, strokes lose the points in between and turn
    /// angular.
    pub fn backlog_samples(gesture: &gtk::GestureStylus, current: &Self) -> Vec<Self> {
        gesture
            .backlog()
            .unwrap_or_default()
            .iter()
            .map(|past| current.earlier(past.time(), past.axes()))
            .collect()
    }

    /// The sample for an earlier event of the same pen. `axes` are that
    /// event's values, indexed by `gdk::AxisUse`. Unlike `gesture.axis()`,
    /// which is in window coordinates, the x and y in the backlog are in the
    /// widget coordinates of the signal (checked with a pen on Linux).
    fn earlier(&self, time_ms: u32, axes: &[f64; 12]) -> Self {
        let axis = |axis: gdk::AxisUse| axes[axis.into_glib() as usize];
        Self {
            x: axis(gdk::AxisUse::X),
            y: axis(gdk::AxisUse::Y),
            pressure: self.pressure.map(|_| axis(gdk::AxisUse::Pressure)),
            tilt: self
                .tilt
                .map(|_| (axis(gdk::AxisUse::Xtilt), axis(gdk::AxisUse::Ytilt))),
            backlog: 0,
            time_ms,
            ..*self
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

#[cfg(test)]
mod tests {
    use super::*;

    fn current() -> PenSample {
        PenSample {
            x: 100.0,
            y: 50.0,
            pressure: Some(0.8),
            tilt: Some((0.1, 0.2)),
            eraser: false,
            device: Device::Stylus,
            backlog: 2,
            time_ms: 1000,
            shift: false,
        }
    }

    /// Axes as GTK reports them, indexed by `gdk::AxisUse`.
    fn axes(x: f64, y: f64, pressure: f64) -> [f64; 12] {
        let mut axes = [0.0; 12];
        axes[gdk::AxisUse::X.into_glib() as usize] = x;
        axes[gdk::AxisUse::Y.into_glib() as usize] = y;
        axes[gdk::AxisUse::Pressure.into_glib() as usize] = pressure;
        axes
    }

    #[test]
    fn earlier_sample_takes_its_values_from_the_backlog() {
        let earlier = current().earlier(990, &axes(90.0, 45.0, 0.5));
        assert_eq!((earlier.x, earlier.y), (90.0, 45.0));
        assert_eq!(earlier.pressure, Some(0.5));
        assert_eq!(earlier.time_ms, 990);
        assert_eq!(earlier.backlog, 0);
    }

    #[test]
    fn earlier_sample_has_no_pressure_if_the_device_has_none() {
        let mut now = current();
        now.pressure = None;
        now.tilt = None;
        let earlier = now.earlier(990, &axes(90.0, 45.0, 0.5));
        assert_eq!((earlier.pressure, earlier.tilt), (None, None));
    }
}
