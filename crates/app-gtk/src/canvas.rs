//! The surface the user writes on.
//!
//! Part of the pen spike (roadmap E2): it turns pen input into strokes,
//! draws them with the portable renderer (`kritzel-render`) and shows the
//! result as a texture. Every pen event is also logged, so we can see which
//! values a device actually delivers.

use adw::gtk;
use adw::gtk::{gdk, glib, graphene};
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// GLib log domain for pen events. Show the messages with
/// `G_MESSAGES_DEBUG=kritzel cargo run`.
const LOG_DOMAIN: &str = "kritzel";

/// Stroke width at full pressure, in logical pixels.
const STROKE_WIDTH: f32 = 4.0;

/// Pressure used for input without a pressure axis, such as a mouse. Full
/// pressure gives these devices a clearly visible line.
const PRESSURE_WITHOUT_AXIS: f32 = 1.0;

glib::wrapper! {
    /// The canvas widget. See the module comment.
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    pub fn new() -> Self {
        glib::Object::new()
    }
}

/// The widget's internals. GTK splits a custom widget into this part, which
/// holds the state and implements the virtual methods, and the public
/// wrapper type above.
mod imp {
    use std::cell::RefCell;

    use kritzel_ink::{Stroke, StrokePoint};
    use kritzel_render::Raster;

    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        state: RefCell<State>,
    }

    #[derive(Default)]
    struct State {
        /// Strokes that are finished.
        strokes: Vec<Stroke>,
        /// The stroke being written right now, if the pen is down.
        current: Option<Stroke>,
        /// Pixels of everything drawn so far. `None` until the widget has a
        /// size.
        raster: Option<Raster>,
        /// The raster as a texture GTK can show. Reset whenever the raster
        /// changes and rebuilt on the next frame.
        texture: Option<gdk::Texture>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "KritzelCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {
        fn constructed(&self) {
            self.parent_constructed();
            let canvas = self.obj();
            canvas.set_hexpand(true);
            canvas.set_vexpand(true);

            // GestureStylus gives access to pressure and tilt. By default it
            // only reacts to tablet tools; turning that off lets a mouse draw
            // as well, which helps when no pen is at hand. The property is
            // set by name because the typed setter needs GTK 4.10 bindings.
            let stylus = gtk::GestureStylus::new();
            stylus.set_property("stylus-only", false);
            stylus.connect_proximity(|gesture, x, y| log_pen_event(gesture, "proximity", x, y));
            stylus.connect_down(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas.imp().pen_down(gesture, x, y)
            ));
            stylus.connect_motion(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas.imp().pen_motion(gesture, x, y)
            ));
            stylus.connect_up(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas.imp().pen_up(gesture, x, y)
            ));
            canvas.add_controller(stylus);
        }
    }

    impl WidgetImpl for Canvas {
        /// Called when the widget gets a new size. The raster must match the
        /// size in device pixels, so it is rebuilt and everything redrawn.
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);

            let scale = self.obj().scale_factor();
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            state.raster = Raster::new(
                (width * scale) as u32,
                (height * scale) as u32,
                scale as f32,
            );
            if let Some(raster) = &mut state.raster {
                for stroke in state.strokes.iter().chain(&state.current) {
                    raster.draw_stroke(stroke);
                }
            }
            state.texture = None;
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let Some(raster) = &state.raster else {
                return;
            };
            let texture = state.texture.get_or_insert_with(|| texture_from(raster));

            let obj = self.obj();
            let bounds = graphene::Rect::new(0.0, 0.0, obj.width() as f32, obj.height() as f32);
            snapshot.append_texture(texture, &bounds);
        }
    }

    impl Canvas {
        fn pen_down(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            log_pen_event(gesture, "down", x, y);
            // The eraser is not implemented yet; it must not draw.
            if is_eraser(gesture) {
                return;
            }
            self.state.borrow_mut().current = Some(Stroke::new(STROKE_WIDTH));
            self.add_point(gesture, x, y);
        }

        fn pen_motion(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            log_pen_event(gesture, "motion", x, y);
            // Motion is also reported while the pen hovers; only draw while
            // a stroke is in progress.
            if self.state.borrow().current.is_some() {
                self.add_point(gesture, x, y);
            }
        }

        fn pen_up(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            log_pen_event(gesture, "up", x, y);
            if self.state.borrow().current.is_none() {
                return;
            }
            self.add_point(gesture, x, y);

            let mut state = self.state.borrow_mut();
            if let Some(stroke) = state.current.take() {
                state.strokes.push(stroke);
            }
        }

        /// Adds a point to the current stroke and draws the new piece.
        fn add_point(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            let pressure = gesture
                .axis(gdk::AxisUse::Pressure)
                .map_or(PRESSURE_WITHOUT_AXIS, |pressure| pressure as f32);
            let point = StrokePoint {
                x: x as f32,
                y: y as f32,
                pressure,
            };

            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let Some(stroke) = &mut state.current else {
                return;
            };
            stroke.push(point);
            if let Some(raster) = &mut state.raster {
                raster.draw_stroke_end(stroke);
            }
            state.texture = None;
            self.obj().queue_draw();
        }
    }

    /// Copies the raster into a texture.
    ///
    /// This copies the whole raster on every frame, which may be too slow
    /// for large windows. Measuring that is part of roadmap E2.4.
    fn texture_from(raster: &Raster) -> gdk::Texture {
        let bytes = glib::Bytes::from(raster.data());
        gdk::MemoryTexture::new(
            raster.width() as i32,
            raster.height() as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &bytes,
            raster.width() as usize * 4,
        )
        .upcast()
    }
}

fn is_eraser(gesture: &gtk::GestureStylus) -> bool {
    gesture
        .device_tool()
        .is_some_and(|tool| tool.tool_type() == gdk::DeviceToolType::Eraser)
}

/// Logs one pen event with every value the spike needs to look at.
///
/// Axes the device does not report are logged as `None`. `x` and `y` are in
/// widget coordinates (logical pixels).
fn log_pen_event(gesture: &gtk::GestureStylus, phase: &str, x: f64, y: f64) {
    // GTK merges the motion events of one frame into one. The backlog holds
    // the merged ones; its size tells how many samples drawing misses
    // without reading it, which matters for the latency work in E2.4.
    let backlog = gesture.backlog().map_or(0, |events| events.len());
    glib::g_debug!(
        LOG_DOMAIN,
        "pen {}: x={:.1} y={:.1} pressure={:?} tilt=({:?}, {:?}) tool={:?} eraser={} backlog={}",
        phase,
        x,
        y,
        gesture.axis(gdk::AxisUse::Pressure),
        gesture.axis(gdk::AxisUse::Xtilt),
        gesture.axis(gdk::AxisUse::Ytilt),
        gesture.device_tool().map(|tool| tool.tool_type()),
        is_eraser(gesture),
        backlog,
    );
}
