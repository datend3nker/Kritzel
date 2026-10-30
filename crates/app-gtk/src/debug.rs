//! Debug tools for developers, switched on with the environment variable
//! `KRITZEL_DEBUG`: a comma-separated list of tool names.
//!
//! - `stylus`: the mouse acts as a pen with pressure and an eraser end, see
//!   `simulate_stylus`.
//! - `overlay`: the notebook shows the values of the latest pen sample.
//! - `latency`: the notebook measures how long new ink takes to be drawn,
//!   see `LatencyMeter`.
//!
//! The tools are for developers only, so their texts are not translated,
//! just like log messages.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;

use adw::gtk::{self, gdk, glib, prelude::*};

use crate::pen::{Device, PenSample};

/// Which debug tools are on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub simulate_stylus: bool,
    pub overlay: bool,
    pub latency: bool,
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
                "Unknown debug tool \"{name}\" in KRITZEL_DEBUG; known are: stylus, overlay, latency"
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
            "latency" => options.latency = true,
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

/// How many frames the latency shown on screen is taken from.
const LATENCY_WINDOW: usize = 120;

/// Latencies above this are not believed: the event times then do not come
/// from the clock GLib uses (see `LatencyMeter`), or the app was stuck.
const LATENCY_LIMIT_MS: u32 = 1000;

/// Measures the latency of the ink: the time from a pen event to the end
/// of painting the frame that shows it.
///
/// For each frame, the newest event drawn in it counts, so the numbers say
/// how far the tip of the ink lags behind the pen. Not included is the time
/// the compositor and screen need after Kritzel painted; a slow-motion video
/// shows the whole delay.
///
/// Assumption, not verified on every system: event times use the same
/// monotonic clock as GLib. That is the case for Wayland compositors and
/// Xorg on Linux. Where it is not, the latencies are far off and are
/// dropped, see `LATENCY_LIMIT_MS`.
pub struct LatencyMeter {
    label: gtk::Label,
    /// Time of the newest event drawn since the last frame.
    pending: Cell<Option<u32>>,
    /// The latest frames, for the numbers on screen.
    recent: RefCell<VecDeque<u32>>,
    /// All frames of the stroke in progress, logged when it ends.
    stroke: RefCell<Vec<u32>>,
    /// Whether the stroke ended, so the next frame, which shows its last
    /// piece, is the stroke's last frame.
    stroke_ended: Cell<bool>,
    /// Whether a latency was dropped as unbelievable, to warn only once.
    warned: Cell<bool>,
}

impl LatencyMeter {
    pub fn new() -> Rc<Self> {
        let label = gtk::Label::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_end(12)
            .margin_top(12)
            .xalign(0.0)
            .can_target(false)
            .css_classes(["osd", "monospace"])
            .label("latency: draw something")
            .build();
        Rc::new(Self {
            label,
            pending: Cell::new(None),
            recent: RefCell::default(),
            stroke: RefCell::default(),
            stroke_ended: Cell::new(false),
            warned: Cell::new(false),
        })
    }

    /// The label with the latest numbers, to put on top of the pages.
    pub fn label(&self) -> &gtk::Label {
        &self.label
    }

    /// Measures every frame painted while `widget` is shown.
    pub fn attach(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let weak: Weak<Self> = Rc::downgrade(self);
        widget.connect_realize(move |widget| {
            let Some(clock) = widget.frame_clock() else {
                return;
            };
            let weak = weak.clone();
            let handler = clock.connect_after_paint(move |_| {
                if let Some(meter) = weak.upgrade() {
                    meter.painted();
                }
            });
            // The frame clock belongs to the window and outlives the
            // notebook, so the handler must go with the widget.
            let handler = RefCell::new(Some(handler));
            widget.connect_unrealize(move |_| {
                if let Some(handler) = handler.take() {
                    clock.disconnect(handler);
                }
            });
        });
    }

    /// Notes that the ink of the event at `time_ms` will be in the next
    /// frame.
    pub fn drawn(&self, time_ms: u32) {
        self.pending.set(Some(time_ms));
    }

    /// Notes that the stroke ended. Its latencies are logged after the
    /// next frame.
    pub fn stroke_finished(&self) {
        self.stroke_ended.set(true);
    }

    fn painted(&self) {
        if let Some(time_ms) = self.pending.take() {
            self.measure(time_ms);
        }
        if self.stroke_ended.replace(false) {
            let latencies = self.stroke.take();
            if let Some(summary) = Summary::of(&latencies) {
                glib::g_info!(
                    "kritzel",
                    "latency of the last stroke over {} frames: {summary}",
                    latencies.len()
                );
            }
        }
    }

    fn measure(&self, time_ms: u32) {
        let now_ms = (glib::monotonic_time() / 1000) as u32;
        // Both clocks wrap around after about 49 days.
        let latency = now_ms.wrapping_sub(time_ms);
        if latency > LATENCY_LIMIT_MS {
            if !self.warned.replace(true) {
                glib::g_warning!(
                    "kritzel",
                    "Dropped a latency of {latency} ms; event times may not use the monotonic clock"
                );
            }
            return;
        }
        self.stroke.borrow_mut().push(latency);
        let mut recent = self.recent.borrow_mut();
        if recent.len() == LATENCY_WINDOW {
            recent.pop_front();
        }
        recent.push_back(latency);
        if let Some(summary) = Summary::of(recent.make_contiguous()) {
            self.label
                .set_text(&format!("latency, last {} frames\n{summary}", recent.len()));
        }
    }
}

/// Median and 95th percentile of some latencies, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Summary {
    median: u32,
    p95: u32,
}

impl Summary {
    /// `None` for no latencies. Uses the nearest rank, so both values are
    /// latencies that were measured.
    fn of(latencies: &[u32]) -> Option<Self> {
        if latencies.is_empty() {
            return None;
        }
        let mut sorted = latencies.to_vec();
        sorted.sort_unstable();
        let rank = |percent: usize| {
            let index = (sorted.len() * percent).div_ceil(100).saturating_sub(1);
            sorted[index]
        };
        Some(Self {
            median: rank(50),
            p95: rank(95),
        })
    }
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "median {} ms, p95 {} ms", self.median, self.p95)
    }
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
        let (options, unknown) = parse("stylus,lag");
        assert!(options.simulate_stylus);
        assert_eq!(unknown, ["lag"]);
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
            shift: false,
        };
        let text = overlay_text("down", &sample, 1.0);
        assert!(text.contains("pressure none"));
        assert!(text.contains("tilt     none"));
        assert!(text.contains("position 10.0, 20.0"));
    }

    #[test]
    fn summary_of_nothing_is_none() {
        assert_eq!(Summary::of(&[]), None);
    }

    #[test]
    fn summary_uses_measured_values() {
        let latencies: Vec<u32> = (1..=100).rev().collect();
        assert_eq!(
            Summary::of(&latencies),
            Some(Summary {
                median: 50,
                p95: 95
            })
        );
        assert_eq!(Summary::of(&[7]), Some(Summary { median: 7, p95: 7 }));
    }
}
