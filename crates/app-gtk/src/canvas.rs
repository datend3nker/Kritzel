//! One page of a notebook: the surface the user writes on.
//!
//! The canvas turns pen input into strokes on its page of the notebook,
//! draws them with the portable renderer (`kritzel-render`) and shows the
//! result as a texture. Every pen event is also logged, so we can see which
//! values a device actually delivers.
//!
//! The canvas is as large as its page times the notebook's zoom: at zoom 1,
//! one point on the page is one logical pixel on screen.

use std::rc::Rc;

use adw::gtk;
use adw::gtk::{gdk, glib, graphene};
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::notebook::Notebook;

/// GLib log domain for pen events. Show the messages with
/// `G_MESSAGES_DEBUG=kritzel cargo run`.
const LOG_DOMAIN: &str = "kritzel";

/// Pressure used for input without a pressure axis, such as a mouse. Full
/// pressure gives these devices a clearly visible line.
const PRESSURE_WITHOUT_AXIS: f32 = 1.0;

glib::wrapper! {
    /// The canvas widget. See the module comment.
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    /// Creates the canvas for the page at `page_index` of `notebook`.
    pub fn new(notebook: Rc<Notebook>, page_index: usize) -> Self {
        let canvas: Self = glib::Object::new();
        let imp = canvas.imp();
        imp.notebook
            .set(notebook)
            .expect("the notebook is only set once");
        imp.page_index.set(page_index);
        canvas
    }
}

/// The widget's internals. GTK splits a custom widget into this part, which
/// holds the state and implements the virtual methods, and the public
/// wrapper type above.
mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use kritzel_core::{Document, PageSize, Stroke, StrokePoint};
    use kritzel_render::Raster;

    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        /// The notebook the page belongs to, shared with the other pages.
        /// Set once in `Canvas::new`.
        pub(super) notebook: OnceCell<Rc<Notebook>>,
        /// Which page of the document this canvas shows.
        pub(super) page_index: Cell<usize>,
        state: RefCell<State>,
    }

    #[derive(Default)]
    struct State {
        /// The stroke being written right now, if the pen is down.
        current: Option<Stroke>,
        /// Pixels of the page with everything drawn on it. `None` until the
        /// widget has a size.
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
            canvas.set_halign(gtk::Align::Center);
            canvas.add_css_class("page");

            // GestureStylus gives access to pressure and tilt. By default it
            // only reacts to tablet tools; turning that off lets a mouse draw
            // as well, which helps when no pen is at hand.
            let stylus = gtk::GestureStylus::new();
            stylus.set_stylus_only(false);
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
        /// Asks for exactly the size of the page at the current zoom.
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let size = self.page_size();
            let length = match orientation {
                gtk::Orientation::Horizontal => size.width,
                _ => size.height,
            };
            let length = (f64::from(length) * self.notebook().zoom.get()).ceil() as i32;
            (length, length, -1, -1)
        }

        /// Called when the widget gets a new size, for example after
        /// zooming. The raster must match the size in device pixels, so it
        /// is rebuilt and everything redrawn at the new resolution.
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);

            let scale = self.obj().scale_factor();
            let zoom = self.notebook().zoom.get();
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            // Points on the page to device pixels: zoom to logical pixels,
            // then the screen's scale factor to device pixels.
            state.raster = Raster::new(
                (width * scale) as u32,
                (height * scale) as u32,
                (f64::from(scale) * zoom) as f32,
            );
            if let Some(raster) = &mut state.raster {
                let document = self.document().borrow();
                let page = &document.pages()[self.page_index.get()];
                for stroke in page.strokes.iter().chain(&state.current) {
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
        fn notebook(&self) -> &Rc<Notebook> {
            self.notebook.get().expect("set in Canvas::new")
        }

        fn document(&self) -> &RefCell<Document> {
            &self.notebook().document
        }

        fn page_size(&self) -> PageSize {
            self.document().borrow().pages()[self.page_index.get()].size
        }

        fn pen_down(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            log_pen_event(gesture, "down", x, y);
            // Fingers scroll and zoom; they never write. Denying the touch
            // hands it to the scrolled window around the pages. This also
            // keeps a hand resting on a touch screen from leaving ink.
            if is_touch(gesture) {
                gesture.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            // The eraser is not implemented yet; it must not draw.
            if is_eraser(gesture) {
                return;
            }
            self.state.borrow_mut().current = {
                let pen = self.notebook().pen.get();
                Some(Stroke::new(pen.width, pen.color))
            };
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

            if let Some(stroke) = self.state.borrow_mut().current.take() {
                let mut document = self.document().borrow_mut();
                let page = document
                    .page_mut(self.page_index.get())
                    .expect("the page of a canvas exists");
                page.strokes.push(stroke);
            }
        }

        /// Adds a point to the current stroke and draws the new piece.
        ///
        /// `x` and `y` are in widget coordinates; dividing by the zoom turns
        /// them into points on the page.
        fn add_point(&self, gesture: &gtk::GestureStylus, x: f64, y: f64) {
            let pressure = gesture
                .axis(gdk::AxisUse::Pressure)
                .map_or(PRESSURE_WITHOUT_AXIS, |pressure| pressure as f32);
            let zoom = self.notebook().zoom.get();
            let point = StrokePoint {
                x: (x / zoom) as f32,
                y: (y / zoom) as f32,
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

fn is_touch(gesture: &gtk::GestureStylus) -> bool {
    gesture
        .current_event_device()
        .is_some_and(|device| device.source() == gdk::InputSource::Touchscreen)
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
