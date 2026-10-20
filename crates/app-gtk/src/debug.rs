//! Debug tools for developers, switched on with the environment variable
//! `KRITZEL_DEBUG`: a comma-separated list of tool names.
//!
//! - `stylus`: the mouse acts as a pen with pressure and an eraser end, see
//!   `simulate_stylus`.
//! - `overlay`: the notebook shows the values of the latest pen sample.
//!
//! The tools are for developers only, so their texts are not translated,
//! just like log messages.

use std::cell::Cell;
use std::sync::OnceLock;

use adw::gtk::{self, gdk, glib, prelude::*};

use crate::pen::{Device, PenSample};

/// Which debug tools are on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub simulate_stylus: bool,
    pub overlay: bool,
}

/// The debug tools chosen in `KRITZEL_DEBUG`, read once at first use.
pub fn options() -> Options {
    static OPTIONS: OnceLock<Options> = OnceLock::new();
    *OPTIONS.get_or_init(|| {
        let value = std::env::var("KRITZEL_DEBUG").unwrap_or_default();
        let (options, unknown) = parse(&value);
        for name in unknown {
            glib::g_warning!(
                "kritzel",
                "Unknown debug tool \"{name}\" in KRITZEL_DEBUG; known are: stylus, overlay"
            );
        }
        options
    })
}

/// Parses the value of `KRITZEL_DEBUG`. Returns the options and the names
/// that are not known.
fn parse(value: &str) -> (Options, Vec<&str>) {
    let mut options = Options::default();
    let mut unknown = Vec::new();
    for name in value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        match name {
            "stylus" => options.simulate_stylus = true,
            "overlay" => options.overlay = true,
            _ => unknown.push(name),
        }
    }
    (options, unknown)
}

/// What the simulated pen reports, changed with the keyboard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimulatedPen {
    pub pressure: f64,
    pub eraser: bool,
}

thread_local! {
    /// GTK runs on one thread, so the state lives in a thread-local cell.
    static SIMULATED_PEN: Cell<SimulatedPen> = const {
        Cell::new(SimulatedPen { pressure: 0.5, eraser: false })
    };
}

pub fn simulated_pen() -> SimulatedPen {
    SIMULATED_PEN.get()
}

/// Turns a mouse sample into the sample a pen would produce, with the
/// pressure and eraser end chosen on the keyboard. Tilt is not simulated.
///
/// Called by `PenSample::from_gesture`, so a simulated pen takes the same
/// path through the app as a real one.
pub fn simulate_stylus(sample: PenSample) -> PenSample {
    let pen = simulated_pen();
    PenSample {
        pressure: Some(pen.pressure),
        eraser: pen.eraser,
        device: Device::SimulatedStylus,
        ..sample
    }
}

/// Lets the keyboard control the simulated pen while `widget` has focus:
/// `1` to `9` set the pressure to 10 % to 90 %, `0` to 100 %, `e` switches
/// between the tip and the eraser end.
pub fn add_simulator_keys(widget: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|_, key, _, _| {
        let mut pen = simulated_pen();
        if let Some(digit) = key.to_unicode().and_then(|c| c.to_digit(10)) {
            pen.pressure = if digit == 0 {
                1.0
            } else {
                f64::from(digit) / 10.0
            };
        } else if key == gdk::Key::e {
            pen.eraser = !pen.eraser;
        } else {
            return glib::Propagation::Proceed;
        }
        SIMULATED_PEN.set(pen);
        glib::g_debug!("kritzel", "simulated pen: {pen:?}");
        glib::Propagation::Stop
    });
    widget.add_controller(keys);
}

/// Creates the label of the overlay. It ignores input, so it never gets in
/// the way of the pen.
pub fn new_overlay_label() -> gtk::Label {
    gtk::Label::builder()
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .margin_end(12)
        .margin_bottom(12)
        .xalign(0.0)
        .can_target(false)
        .css_classes(["osd", "monospace"])
        .label("waiting for pen input")
        .build()
}

/// The overlay text for one sample: one value per line.
pub fn overlay_text(phase: &str, sample: &PenSample, zoom: f64) -> String {
    let optional = |value: Option<String>| value.unwrap_or_else(|| "none".to_owned());
    let mut text = format!(
        "pen {phase}\n\
         device   {:?}\n\
         position {:.1}, {:.1}\n\
         pressure {}\n\
         tilt     {}\n\
         eraser   {}\n\
         backlog  {}\n\
         zoom     {zoom:.2}",
        sample.device,
        sample.x,
        sample.y,
        optional(sample.pressure.map(|pressure| format!("{pressure:.2}"))),
        optional(sample.tilt.map(|(x, y)| format!("{x:.2}, {y:.2}"))),
        sample.eraser,
        sample.backlog,
    );
    if options().simulate_stylus {
        text.push_str("\nkeys     1-0 pressure, e eraser");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_value_turns_nothing_on() {
        assert_eq!(parse(""), (Options::default(), vec![]));
    }

    #[test]
    fn names_are_separated_by_commas() {
        let (options, unknown) = parse("stylus, overlay");
        assert!(options.simulate_stylus);
        assert!(options.overlay);
        assert!(unknown.is_empty());
    }

    #[test]
    fn unknown_names_are_reported() {
        let (options, unknown) = parse("stylus,latency");
        assert!(options.simulate_stylus);
        assert_eq!(unknown, ["latency"]);
    }

    #[test]
    fn overlay_shows_missing_values_as_none() {
        let sample = PenSample {
            x: 10.0,
            y: 20.0,
            pressure: None,
            tilt: None,
            eraser: false,
            device: Device::Mouse,
            backlog: 0,
            time_ms: 0,
        };
        let text = overlay_text("down", &sample, 1.0);
        assert!(text.contains("pressure none"));
        assert!(text.contains("tilt     none"));
        assert!(text.contains("position 10.0, 20.0"));
    }
}
