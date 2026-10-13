//! One page of a notebook: the surface the user writes on.
//!
//! The canvas turns pen samples (see `pen.rs`) into strokes on its page of
//! the notebook, draws them with the portable renderer (`kritzel-render`)
//! and shows the result as a texture. Every sample is also logged, so we can
//! see which values a device actually delivers.
//!
//! The canvas is as large as its page times the notebook's zoom: at zoom 1,
//! one point on the page is one logical pixel on screen.

use std::rc::Rc;

use adw::gtk;
use adw::gtk::{gdk, glib, graphene};
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::cursor::{self, Shape};
use crate::debug;
use crate::notebook::Notebook;
use crate::pen::{self, PenSample};
use crate::toolbar::{Pen, Tool};

/// GLib log domain for pen samples.
const LOG_DOMAIN: &str = "kritzel";

/// Pressure used for input without a pressure axis, such as a mouse. Full
/// pressure gives these devices a clearly visible line.
const PRESSURE_WITHOUT_AXIS: f32 = 1.0;

/// Radius of the eraser on screen, in logical pixels. It stays the same
/// size on screen at every zoom.
const ERASER_RADIUS: f64 = 8.0;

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
        assert!(
            imp.notebook.set(notebook).is_ok(),
            "the notebook is only set once"
        );
        imp.page_index.set(page_index);
        canvas
    }

    /// Draws the page again from the document, after its strokes changed
    /// outside the canvas, for example by undo.
    pub fn redraw(&self) {
        self.imp().redraw();
    }
}

/// The widget's internals. GTK splits a custom widget into this part, which
/// holds the state and implements the virtual methods, and the public
/// wrapper type above.
mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use kritzel_core::{Brush, Changed, Document, PageSize, Stroke, StrokePoint};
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
        /// While the eraser is down: indices of the strokes it touched. They
        /// are hidden at once and removed from the document when the eraser
        /// lifts, so one eraser stroke is one undo step.
        erased: Option<Vec<usize>>,
        /// Tool, pen and zoom the current cursor was made for, so it is only
        /// made again when one of them changes.
        cursor_for: Option<(Tool, Pen, f64)>,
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
            stylus.connect_proximity(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas
                    .imp()
                    .report("proximity", &PenSample::from_gesture(gesture, x, y))
            ));
            stylus.connect_down(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| {
                    // Fingers scroll and zoom; they never write. Denying the
                    // touch hands it to the scrolled window around the pages.
                    // This also keeps a hand resting on a touch screen from
                    // leaving ink.
                    if pen::is_touch(gesture) {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    }
                    canvas
                        .imp()
                        .pen_down(&PenSample::from_gesture(gesture, x, y));
                }
            ));
            stylus.connect_motion(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas
                    .imp()
                    .pen_motion(&PenSample::from_gesture(gesture, x, y))
            ));
            stylus.connect_up(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas.imp().pen_up(&PenSample::from_gesture(gesture, x, y))
            ));
            canvas.add_controller(stylus);

            // Shows the tool as cursor whenever the pointer or pen hovers
            // the page, so changes in the tool bar or zoom show up there.
            let hover = gtk::EventControllerMotion::new();
            hover.connect_enter(glib::clone!(
                #[weak]
                canvas,
                move |_, _, _| canvas.imp().update_cursor()
            ));
            hover.connect_motion(glib::clone!(
                #[weak]
                canvas,
                move |_, _, _| canvas.imp().update_cursor()
            ));
            canvas.add_controller(hover);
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
            // Points on the page to device pixels: zoom to logical pixels,
            // then the screen's scale factor to device pixels.
            let raster = Raster::new(
                (width * scale) as u32,
                (height * scale) as u32,
                (f64::from(scale) * zoom) as f32,
            );
            self.state.borrow_mut().raster = raster;
            self.redraw();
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

        /// Draws every stroke of the page, and the one being written, into a
        /// blank raster.
        pub(super) fn redraw(&self) {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            if let Some(raster) = &mut state.raster {
                raster.clear();
                let document = self.document().borrow();
                let page = &document.pages()[self.page_index.get()];
                let erased = state.erased.as_deref().unwrap_or_default();
                let kept = page
                    .strokes
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !erased.contains(index))
                    .map(|(_, stroke)| stroke);
                raster.draw_strokes(kept.chain(&state.current));
            }
            state.texture = None;
            self.obj().queue_draw();
        }

        fn page_size(&self) -> PageSize {
            self.document().borrow().pages()[self.page_index.get()].size
        }

        /// Logs the sample and shows it in the debug overlay, if it is on.
        fn report(&self, phase: &str, sample: &PenSample) {
            glib::g_debug!(LOG_DOMAIN, "pen {phase}: {}", sample.describe());
            let notebook = self.notebook();
            if let Some(label) = &notebook.debug_overlay {
                label.set_text(&debug::overlay_text(phase, sample, notebook.zoom.get()));
            }
        }

        fn pen_down(&self, sample: &PenSample) {
            self.report("down", sample);
            let tool = self.notebook().tool.get();
            if sample.eraser || tool == Tool::Eraser {
                self.state.borrow_mut().erased = Some(Vec::new());
                self.erase_at(sample);
                return;
            }
            let stroke = if tool == Tool::Highlighter {
                let pen = Pen::HIGHLIGHTER;
                let mut stroke = Stroke::new(pen.width, pen.color);
                stroke.brush = Brush::Highlighter;
                stroke
            } else {
                let pen = self.notebook().pen.get();
                Stroke::new(pen.width, pen.color)
            };
            self.state.borrow_mut().current = Some(stroke);
            self.add_point(sample);
        }

        fn pen_motion(&self, sample: &PenSample) {
            self.report("motion", sample);
            if self.state.borrow().erased.is_some() {
                self.erase_at(sample);
                return;
            }
            // Motion is also reported while the pen hovers; only draw while
            // a stroke is in progress.
            if self.state.borrow().current.is_some() {
                self.add_point(sample);
            }
        }

        fn pen_up(&self, sample: &PenSample) {
            self.report("up", sample);
            let erased = self.state.borrow_mut().erased.take();
            if let Some(erased) = erased {
                self.document()
                    .borrow_mut()
                    .remove_strokes(self.page_index.get(), &erased);
                self.notebook()
                    .changed(Changed::Page(self.page_index.get()));
                self.redraw();
                return;
            }
            if self.state.borrow().current.is_none() {
                return;
            }
            self.add_point(sample);

            if let Some(stroke) = self.state.borrow_mut().current.take() {
                self.document()
                    .borrow_mut()
                    .add_stroke(self.page_index.get(), stroke);
                self.notebook()
                    .changed(Changed::Page(self.page_index.get()));
            }
        }

        /// Sets a cursor that previews the chosen tool at the current zoom:
        /// a dot as wide as the pen's stroke, or a ring as large as the
        /// eraser.
        fn update_cursor(&self) {
            let notebook = self.notebook();
            let key = (notebook.tool.get(), notebook.pen.get(), notebook.zoom.get());
            if self.state.borrow().cursor_for == Some(key) {
                return;
            }
            let (tool, pen, zoom) = key;
            let cursor = match tool {
                Tool::Pen => cursor::new(Shape::Dot(pen.color), f64::from(pen.width) * zoom),
                Tool::Highlighter => {
                    let highlighter = Pen::HIGHLIGHTER;
                    cursor::new(
                        Shape::Dot(highlighter.color),
                        f64::from(highlighter.width) * zoom,
                    )
                }
                Tool::Eraser => cursor::new(Shape::Ring, ERASER_RADIUS * 2.0),
            };
            self.obj().set_cursor(Some(&cursor));
            self.state.borrow_mut().cursor_for = Some(key);
        }

        /// Hides every stroke the eraser touches at the sample's position.
        fn erase_at(&self, sample: &PenSample) {
            let zoom = self.notebook().zoom.get();
            let (x, y) = ((sample.x / zoom) as f32, (sample.y / zoom) as f32);
            let radius = (ERASER_RADIUS / zoom) as f32;

            let touched_new = {
                let mut state = self.state.borrow_mut();
                let Some(erased) = &mut state.erased else {
                    return;
                };
                let document = self.document().borrow();
                let page = &document.pages()[self.page_index.get()];
                let before = erased.len();
                for (index, stroke) in page.strokes.iter().enumerate() {
                    if !erased.contains(&index) && kritzel_ink::hits(stroke, x, y, radius) {
                        erased.push(index);
                    }
                }
                erased.len() > before
            };
            if touched_new {
                self.redraw();
            }
        }

        /// Adds a point to the current stroke and draws the new piece.
        ///
        /// The sample is in widget coordinates; dividing by the zoom turns
        /// them into points on the page.
        fn add_point(&self, sample: &PenSample) {
            let pressure = sample
                .pressure
                .map_or(PRESSURE_WITHOUT_AXIS, |pressure| pressure as f32);
            let zoom = self.notebook().zoom.get();
            let point = StrokePoint {
                x: (sample.x / zoom) as f32,
                y: (sample.y / zoom) as f32,
                pressure,
            };

            let drawn_piece = {
                let mut state = self.state.borrow_mut();
                let state = &mut *state;
                let Some(stroke) = &mut state.current else {
                    return;
                };
                stroke.push(point);
                match (&mut state.raster, stroke.brush) {
                    (Some(raster), Brush::Pen) => {
                        raster.draw_stroke_end(stroke);
                        state.texture = None;
                        true
                    }
                    _ => false,
                }
            };
            if drawn_piece {
                self.obj().queue_draw();
            } else {
                // A highlighter lies behind the ink, so the whole page is
                // drawn again. Costlier than drawing the newest piece;
                // whether it is fast enough is part of E2.4.
                self.redraw();
            }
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
