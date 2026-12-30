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
use adw::gtk::{gdk, gio, glib, graphene, gsk};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use kritzel_core::Changed;
use kritzel_render::Raster;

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

/// How long the page size must stay the same before a PDF background is
/// rendered again at the new size. While zooming, the old rendering is
/// stretched instead, since rendering a PDF page takes time.
const BACKGROUND_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// Width of a new text box, in points, unless the page is too narrow.
pub(crate) const TEXT_BOX_WIDTH: f32 = 300.0;

/// Narrowest a new text box gets, in points, near the right edge.
pub(crate) const MIN_TEXT_BOX_WIDTH: f32 = 80.0;

/// Space kept between a new text box and the right edge, in points.
const TEXT_BOX_MARGIN: f32 = 24.0;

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

    /// Renders the page's PDF background at the current size, if the page
    /// has one, is on screen and shows an older rendering. Called when the
    /// pages scroll.
    pub fn refresh_background(&self) {
        self.imp().refresh_background();
    }

    /// Draws the page again for the part that came into view, if the
    /// raster does not hold it yet. Call after scrolling.
    pub fn update_area(&self) {
        self.imp().update_area();
    }

    /// Draws the page sharp again at the current zoom, after a series of
    /// zoom steps in which it only stretched its old picture.
    pub fn settle_zoom(&self) {
        self.imp().settle_zoom();
    }

    /// Whether the widget has its size for the page's current origin and
    /// size. After an endless page changed its extent, it is not until GTK
    /// lays it out again.
    pub fn is_laid_out(&self) -> bool {
        self.imp().is_laid_out()
    }

    /// Forgets the lasso selection on this page.
    pub fn clear_selection(&self) {
        self.imp().clear_selection();
    }

    /// Removes the selected strokes and text boxes from the page, as one
    /// undoable change.
    pub fn delete_selection(&self) {
        self.imp().delete_selection();
    }

    /// Puts the selection on `clipboard` for other apps. Returns whether
    /// there was a selection to copy.
    pub fn copy_selection(&self, clipboard: &gdk::Clipboard) -> bool {
        match self.imp().copied_selection() {
            Some(copied) => {
                copied.put_on(clipboard);
                true
            }
            None => false,
        }
    }
}

/// Color of the lasso and the selection frame: the GNOME accent blue.
const SELECTION_COLOR: (f64, f64, f64) = (0.21, 0.52, 0.89);

/// Space between the selected strokes and their frame, in logical pixels.
const SELECTION_PADDING: f64 = 6.0;

/// Radius of the round handle that moves the selection, in logical pixels.
/// Only the handle moves it; a lasso drawn anywhere else, even inside the
/// selection, selects anew.
const HANDLE_RADIUS: f64 = 9.0;

/// How far above the selection frame the handle sits, in logical pixels.
const HANDLE_GAP: f64 = 14.0;

/// How close to a handle the pen must come to grab it, in logical
/// pixels. More than the radius: a pen tip is hard to place exactly.
const HANDLE_REACH: f64 = 20.0;

/// Half the side of the square handle at the frame's lower right corner
/// that resizes the selection, in logical pixels.
const CORNER_HANDLE_SIZE: f64 = 7.0;

/// Most pixels the rendering of a page's PDF background may have: 64 MB.
/// Zoomed in further, the background is a little blurry, but memory stays
/// in check; the ink and text are always drawn sharp.
const MAX_BACKGROUND_PIXELS: u64 = 16_000_000;

/// Draws a page with everything on it into `raster`: its PDF `background`
/// if any, paper, `images`, `strokes` and `texts` in the `layers`. The
/// arguments are what is shown, which is not always all of the page.
fn draw_content<'a>(
    raster: &mut Raster,
    background: Option<&kritzel_pdf::Image>,
    page: &kritzel_core::Page,
    images: impl IntoIterator<Item = &'a kritzel_core::ImageBox>,
    layers: &[kritzel_core::Layer],
    strokes: impl IntoIterator<Item = &'a kritzel_core::Stroke>,
    texts: &'a [kritzel_core::TextBox],
) {
    if let Some(image) = background {
        raster.draw_background(&image.pixels, image.width, image.height, page.size);
    }
    raster.draw_paper(page);
    raster.draw_images(images);
    raster.draw_layers(layers, strokes, texts);
}

/// What a `Raster` is made like, apart from the widget, so it can be made
/// on another thread.
#[derive(Clone, Copy)]
struct RasterSpec {
    width: u32,
    height: u32,
    scale: f32,
    origin: (f32, f32),
}

impl RasterSpec {
    fn make(self) -> Option<Raster> {
        Raster::for_area(self.width, self.height, self.scale, self.origin)
    }
}

/// The raster the canvas needs for the current view and zoom.
struct RasterPlan {
    /// The part of the widget it holds, in logical pixels.
    area: Option<graphene::Rect>,
    zoom: f64,
    /// `None` if no part of the page is near the view.
    spec: Option<RasterSpec>,
}

/// The size to render a PDF background at when the page is `width` ×
/// `height` device pixels: that size, or smaller with the same proportions
/// if it would take too much memory.
fn background_size(width: u32, height: u32) -> (u32, u32) {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= MAX_BACKGROUND_PIXELS {
        return (width, height);
    }
    let shrink = (MAX_BACKGROUND_PIXELS as f64 / pixels as f64).sqrt();
    (
        ((f64::from(width) * shrink) as u32).max(1),
        ((f64::from(height) * shrink) as u32).max(1),
    )
}

/// Longest side of the picture a copied selection becomes, in pixels.
const COPY_MAX_PIXELS: f32 = 4096.0;

/// Smallest and largest side of a picture, in points, when it is stretched.
const MIN_IMAGE_SIDE: f32 = 8.0;
const MAX_IMAGE_SIDE: f32 = 10_000.0;

/// How close, in radians (about 3 degrees), a turned picture comes to a
/// step of 15 degrees before it snaps to it.
const IMAGE_SNAP: f32 = 0.05;

/// Smallest and largest scale one drag of the corner handle gives, so
/// strokes cannot shrink to nothing or grow without end by accident.
const MIN_SCALE: f32 = 0.1;
const MAX_SCALE: f32 = 10.0;

/// How far the pen must move on a text box with the text tool before it
/// moves the box instead of opening it for editing, in points.
const TEXT_DRAG_THRESHOLD: f32 = 4.0;

/// Width of the strip at the right edge of a text box that changes its
/// width instead of moving it, in points.
const TEXT_RESIZE_STRIP: f32 = 10.0;

/// The widget's internals. GTK splits a custom widget into this part, which
/// holds the state and implements the virtual methods, and the public
/// wrapper type above.
mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use kritzel_core::{Brush, Document, PageSize, Stroke, StrokePoint, TextBox, Transform};
    use kritzel_ink::Bounds;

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

    /// What a page depends on for its raster: width, height, screen scale,
    /// zoom and the page's origin.
    type Allocation = (i32, i32, i32, f64, (f32, f32));

    #[derive(Default)]
    struct State {
        /// The stroke being written right now, if the pen is down.
        current: Option<Stroke>,
        /// With the shape tool: where the pen went down, in points.
        shape_start: Option<(f32, f32)>,
        /// With the hand tool: where the pen was last, in the coordinates of
        /// the scrolled window, which stand still while the page moves.
        hand_from: Option<(f64, f64)>,
        /// GTK's event time of the first sample of `current`, to give every
        /// point its time since the stroke started.
        current_started_ms: u32,
        /// Whether something shown lies above the layer of `current`, so
        /// its newest piece cannot simply be drawn on top.
        current_covered: bool,
        /// While the eraser is down: indices of the strokes it touched. They
        /// are hidden at once and removed from the document when the eraser
        /// lifts, so one eraser stroke is one undo step.
        erased: Option<Vec<usize>>,
        /// Tool, pen and zoom the current cursor was made for, so it is only
        /// made again when one of them changes.
        cursor_for: Option<(Tool, Pen, f64)>,
        /// While the lasso is drawn: its points, in points on the page.
        pub(super) lasso: Option<Vec<(f32, f32)>>,
        /// What the lasso selected.
        pub(super) selection: Selection,
        /// While the selection is moved or resized by a handle.
        drag: Option<Drag>,
        /// While the one selected picture is moved, stretched or turned by
        /// a handle.
        image_edit: Option<ImageEdit>,
        /// While an end of the selected shape is dragged.
        shape_edit: Option<ShapeEdit>,
        /// The text box being edited, if any.
        editor: Option<TextEditor>,
        /// While the text tool holds a text box: which one and how.
        text_drag: Option<TextDrag>,
        /// The page's PDF background, rendered at some size; stretched to the
        /// page until it is rendered again at the current size.
        background: Option<kritzel_pdf::Image>,
        /// A pending rendering of the background, see `BACKGROUND_DELAY`.
        background_timer: Option<glib::SourceId>,
        /// Pixels of the page with everything drawn on it. `None` until the
        /// widget has a size.
        raster: Option<Raster>,
        /// The origin and size of the page the widget last got its size
        /// for. An endless page grows and shrinks; then the widget needs a
        /// new size.
        allocated_for: Option<((f32, f32), PageSize)>,
        /// The part of the widget the raster holds, in logical pixels.
        /// Only what is in view and a screen around it is drawn, so long
        /// pages and high zoom need little memory (roadmap E19.1).
        area: Option<graphene::Rect>,
        /// The zoom the raster was drawn at. While the notebook is zooming,
        /// it is shown stretched by the zoom over this.
        raster_zoom: f64,
        /// The raster as a texture GTK can show. Reset whenever the raster
        /// changes and rebuilt on the next frame.
        texture: Option<gdk::Texture>,
        /// Number of the raster being drawn on another thread, see
        /// `settle_zoom`. Anything that makes a raster or changes the page
        /// takes it away, and the result is dropped.
        pending_raster: Option<u64>,
        /// Counts the rasters drawn on another thread.
        raster_jobs: u64,
        /// While a selection or text box is dragged: it, drawn on its own.
        lifted: Option<Lifted>,
        /// Width, height, screen scale, zoom and page origin the widget was
        /// last laid out for, see `size_allocate`.
        allocation: Option<Allocation>,
        /// The stroke being written, drawn on its own small raster. Writing
        /// changes this raster for every new point; changing the big one
        /// would send all of it to the screen again each time, which is
        /// slow on large pages.
        live: Option<Live>,
    }

    /// The part of the stroke being written that is drawn so far, on a
    /// see-through raster around it.
    pub(super) struct Live {
        pub(super) raster: Raster,
        /// The raster as a texture; reset whenever it changes.
        pub(super) texture: Option<gdk::Texture>,
    }

    /// What is dragged, drawn once into textures of its own at the place
    /// where the drag started. Dragging then only moves these textures on
    /// screen instead of drawing the page again for every motion of the
    /// pen. Until it is put down, it lies above everything on the page,
    /// even above upper layers.
    struct Lifted {
        /// Highlighter strokes, laid over the page with multiply blending,
        /// as they are drawn on the page. `None` without any.
        highlights: Option<gdk::Texture>,
        /// Everything else.
        ink: gdk::Texture,
    }

    /// A text field right on the page, over the text box, for typing its
    /// Markdown, with a bar above it. A native text field gives input
    /// methods, spell checking and accessibility for free (ADR 0010).
    struct TextEditor {
        ui: crate::markdown_editor::MarkdownEditor,
        /// Index of the text box on the page, or `None` for a new one.
        index: Option<usize>,
        /// The text box as it was when editing started.
        text: TextBox,
    }

    impl TextEditor {
        /// The text box with what was typed and chosen so far.
        fn typed(&self) -> TextBox {
            // The field shows whole numbers. A size in between, as from an
            // import, stays as it was until another one is chosen. GTK
            // rounds halves to even, like printf.
            let chosen = self.ui.size.value();
            let size = if chosen == f64::from(self.text.size).round_ties_even() {
                self.text.size
            } else {
                chosen as f32
            };
            TextBox {
                markdown: crate::markdown_editor::markdown(&self.ui.view.buffer()),
                size,
                ..self.text.clone()
            }
        }
    }

    /// A text box held with the text tool. Lifting the pen without moving
    /// opens it for editing.
    #[derive(Debug, Clone)]
    struct TextDrag {
        index: usize,
        /// The box as it was when the pen came down.
        text: TextBox,
        /// Whether the right edge was taken, which changes the width.
        resize: bool,
        start: (f32, f32),
        offset: (f32, f32),
    }

    impl TextDrag {
        fn moved(&self) -> bool {
            self.offset.0.hypot(self.offset.1) >= TEXT_DRAG_THRESHOLD
        }

        /// The box at its new place or width.
        fn result(&self) -> TextBox {
            let mut text = self.text.clone();
            if self.resize {
                text.width = (text.width + self.offset.0).max(MIN_TEXT_BOX_WIDTH);
            } else {
                text.x += self.offset.0;
                text.y += self.offset.1;
            }
            text
        }
    }

    /// What the lasso selected on the page.
    #[derive(Debug, Clone, Default)]
    pub(super) struct Selection {
        /// Indices of the selected strokes.
        strokes: Vec<usize>,
        /// Indices of the selected pictures.
        images: Vec<usize>,
        /// Indices of the selected text boxes.
        texts: Vec<usize>,
    }

    impl Selection {
        fn is_empty(&self) -> bool {
            self.strokes.is_empty() && self.images.is_empty() && self.texts.is_empty()
        }
    }

    /// What a handle of a single selected picture does.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum ImageHandle {
        Move,
        /// Stretches the picture by its lower right corner, freely.
        Stretch,
        /// Turns the picture about its middle.
        Turn,
        /// Shears the picture sideways by the middle of its lower side.
        Shear,
    }

    /// The one selected picture, held by one of its handles.
    #[derive(Debug, Clone)]
    pub(super) struct ImageEdit {
        pub(super) index: usize,
        pub(super) handle: ImageHandle,
        /// The picture as it was when the pen came down.
        pub(super) before: kritzel_core::ImageBox,
        /// The picture as dragged so far.
        pub(super) now: kritzel_core::ImageBox,
        /// Where the pen came down, in points on the page.
        pub(super) start: (f32, f32),
    }

    impl ImageEdit {
        /// Follows the pen to `point`.
        /// With `keep_shape` the picture keeps its proportions when stretched.
        pub(super) fn follow(&mut self, point: (f32, f32), keep_shape: bool) {
            let before = &self.before;
            match self.handle {
                ImageHandle::Move => {
                    self.now.x = before.x + point.0 - self.start.0;
                    self.now.y = before.y + point.1 - self.start.1;
                }
                ImageHandle::Stretch => {
                    // The upper left corner stays; the lower right corner
                    // follows the pen along the picture's own sides. Its
                    // distance from the upper left one is the width plus
                    // the shear over the height, and the height.
                    let (sin, cos) = before.angle.sin_cos();
                    let [corner, ..] = before.corners();
                    let (dx, dy) = (point.0 - corner.0, point.1 - corner.1);
                    let (along, down) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                    let mut height = down;
                    let mut width = along - before.skew * down;
                    if keep_shape {
                        let scale = (width * before.width + height * before.height)
                            / (before.width.powi(2) + before.height.powi(2));
                        (width, height) = (scale * before.width, scale * before.height);
                    }
                    let width = width.clamp(MIN_IMAGE_SIDE, MAX_IMAGE_SIDE);
                    let height = height.clamp(MIN_IMAGE_SIDE, MAX_IMAGE_SIDE);
                    // The upper left corner lies this far from the middle.
                    let (left, top) = (-width / 2.0 - before.skew * height / 2.0, -height / 2.0);
                    let center = (
                        corner.0 - (left * cos - top * sin),
                        corner.1 - (left * sin + top * cos),
                    );
                    self.now = kritzel_core::ImageBox {
                        x: center.0 - width / 2.0,
                        y: center.1 - height / 2.0,
                        width,
                        height,
                        ..before.clone()
                    };
                }
                ImageHandle::Shear => {
                    // The lower side's middle follows the pen along the
                    // picture's width.
                    let (sin, cos) = before.angle.sin_cos();
                    let along = (point.0 - self.start.0) * cos + (point.1 - self.start.1) * sin;
                    self.now.skew = (before.skew + 2.0 * along / before.height).clamp(
                        -kritzel_core::ImageBox::MAX_SKEW,
                        kritzel_core::ImageBox::MAX_SKEW,
                    );
                }
                ImageHandle::Turn => {
                    let (cx, cy) = before.center();
                    let around = |(x, y): (f32, f32)| (y - cy).atan2(x - cx);
                    let turned = before.angle + around(point) - around(self.start);
                    // Close to a step of 15 degrees, it snaps to it.
                    let step = std::f32::consts::PI / 12.0;
                    let nearest = (turned / step).round() * step;
                    self.now.angle = match (turned - nearest).abs() < IMAGE_SNAP {
                        true => nearest,
                        false => turned,
                    };
                }
            }
        }
    }

    /// An end of a shape, held by its handle.
    struct ShapeEdit {
        /// The stroke's index on the page.
        index: usize,
        /// Whether the shape's `to` is held, else its `from`.
        to: bool,
        /// The stroke when the pen came down.
        before: Stroke,
        /// The stroke as the pen has dragged it so far.
        now: Stroke,
    }

    impl ShapeEdit {
        /// Follows the pen to `point`: the held end goes there and the
        /// shape's line is drawn anew.
        fn follow(&mut self, point: (f32, f32)) {
            let Some(mut shape) = self.before.shape else {
                return;
            };
            if self.to {
                shape.to = point;
            } else {
                shape.from = point;
            }
            self.now = kritzel_ink::reshaped(&self.before, shape);
        }
    }

    /// The selection, held by one of its handles.
    #[derive(Debug, Clone, Copy)]
    struct Drag {
        /// Where the pen came down, in points on the page.
        start: (f32, f32),
        /// The frame around the selection when the pen came down, without
        /// padding, in points on the page.
        frame: Bounds,
        /// Whether the corner handle was taken, which resizes the
        /// selection; the other handle moves it.
        resize: bool,
        /// What the drag does to the selection so far.
        transform: Transform,
    }

    impl Drag {
        /// Follows the pen to `point`. Resizing keeps the frame's
        /// proportions: the corner follows the pen along the frame's
        /// diagonal, while the opposite corner stays in place.
        fn follow(&mut self, point: (f32, f32)) {
            let (dx, dy) = (point.0 - self.start.0, point.1 - self.start.1);
            if !self.resize {
                self.transform = Transform::moving((dx, dy));
                return;
            }
            let width = self.frame.max_x - self.frame.min_x;
            let height = self.frame.max_y - self.frame.min_y;
            let diagonal = width * width + height * height;
            let scale = if diagonal > 0.0 {
                1.0 + (dx * width + dy * height) / diagonal
            } else {
                1.0
            };
            self.transform = Transform {
                about: (self.frame.min_x, self.frame.min_y),
                scale: scale.clamp(MIN_SCALE, MAX_SCALE),
                offset: (0.0, 0.0),
            };
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "KritzelCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {
        /// A popover is a child of the canvas and must be removed with it.
        fn dispose(&self) {
            if let Some(editor) = self.state.borrow_mut().editor.take() {
                editor.ui.bar.unparent();
                editor.ui.view.unparent();
            }
        }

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
                    let settings = crate::settings::get();
                    if pen::is_touch(gesture) && !settings.fingers_write {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    }
                    let mut sample = PenSample::from_gesture(gesture, x, y);
                    // Only the pen tip and the left mouse button write. The
                    // pen's side buttons and the right mouse button come in
                    // as other buttons: they erase if the user chose so,
                    // else they are handed on. Without this they drew lines.
                    if gesture.current_button() > gdk::BUTTON_PRIMARY {
                        if !settings.side_button_erases {
                            gesture.set_state(gtk::EventSequenceState::Denied);
                            return;
                        }
                        sample.eraser = true;
                    }
                    canvas.imp().pen_down(&sample);
                }
            ));
            stylus.connect_motion(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| {
                    let current = PenSample::from_gesture(gesture, x, y);
                    let canvas = canvas.imp();
                    for earlier in PenSample::backlog_samples(gesture, &current) {
                        canvas.pen_motion(&earlier);
                    }
                    canvas.pen_motion(&current);
                }
            ));
            stylus.connect_up(glib::clone!(
                #[weak]
                canvas,
                move |gesture, x, y| canvas.imp().pen_up(&PenSample::from_gesture(gesture, x, y))
            ));
            // Another gesture took over, for example a pinch when a second
            // finger comes down while the first one writes.
            stylus.connect_cancel(glib::clone!(
                #[weak]
                canvas,
                move |_, _| canvas.imp().pen_cancel()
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

            self.state.borrow_mut().allocated_for = Some((self.page_origin(), self.page_size()));
            // The raster only has to be made anew for another size, zoom or
            // screen scale. A child of the page asking for room (the text
            // field) lays out the page again without any of them changing,
            // and drawing the page for that would make typing slow.
            let zooming = self.notebook().zooming.get();
            let key = (
                width,
                height,
                self.obj().scale_factor(),
                self.notebook().zoom.get(),
                self.page_origin(),
            );
            let unchanged = {
                let mut state = self.state.borrow_mut();
                let unchanged = state.raster.is_some() && state.allocation == Some(key);
                // Zooming draws the old picture stretched until it settles;
                // the key stays, so the raster is made anew then.
                if !zooming {
                    state.allocation = Some(key);
                }
                unchanged
            };
            if !unchanged && !zooming {
                self.rebuild_raster();
                self.schedule_background();
            }
            // An endless page fits itself to the view once it is laid out:
            // when the notebook opens, and to catch up with scrolling that
            // happened while it waited for its new size.
            if self.document().borrow().pages()[self.page_index.get()].endless {
                glib::idle_add_local_once(glib::clone!(
                    #[weak(rename_to = canvas)]
                    self.obj(),
                    move || {
                        if let Some(scrolled) = canvas
                            .ancestor(gtk::ScrolledWindow::static_type())
                            .and_downcast::<gtk::ScrolledWindow>()
                        {
                            let imp = canvas.imp();
                            crate::endless::fit_page(
                                imp.notebook(),
                                &canvas,
                                imp.page_index.get(),
                                &scrolled,
                            );
                        }
                    }
                ));
            }
            self.place_editor();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            // While being laid out the first time, the page may not know
            // yet where it is in view; drawing knows, and asks for the
            // right raster once it is done.
            if !self.raster_covers_view() {
                glib::idle_add_local_once(glib::clone!(
                    #[weak(rename_to = canvas)]
                    self.obj(),
                    move || canvas.imp().update_area()
                ));
            }
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let (Some(raster), Some(area)) = (&state.raster, state.area) else {
                return;
            };
            let transform = Self::lifted_transform(state);
            // After zooming and before drawing sharp again, the picture is
            // stretched to the new zoom.
            let stretch = match state.raster_zoom {
                drawn_at if drawn_at > 0.0 => (self.notebook().zoom.get() / drawn_at) as f32,
                _ => 1.0,
            };
            let area = graphene::Rect::new(
                area.x() * stretch,
                area.y() * stretch,
                area.width() * stretch,
                area.height() * stretch,
            );
            let texture = state.texture.get_or_insert_with(|| texture_from(raster));
            let obj = self.obj();
            let bounds = graphene::Rect::new(0.0, 0.0, obj.width() as f32, obj.height() as f32);
            let zoom = self.notebook().zoom.get();
            // Scales the lifted textures about the transform's point, then
            // moves them, all in logical pixels of the widget.
            let place = |snapshot: &gtk::Snapshot| {
                let (about_x, about_y) = self.widget_point(transform.about);
                let (dx, dy) = transform.offset;
                snapshot.translate(&graphene::Point::new(
                    (about_x + f64::from(dx) * zoom) as f32,
                    (about_y + f64::from(dy) * zoom) as f32,
                ));
                snapshot.scale(transform.scale, transform.scale);
                snapshot.translate(&graphene::Point::new(-about_x as f32, -about_y as f32));
            };
            match &state.lifted {
                None => snapshot.append_texture(texture, &area),
                Some(lifted) => {
                    // Dragged beyond the edge, it does not cover the
                    // neighboring pages.
                    snapshot.push_clip(&bounds);
                    match &lifted.highlights {
                        None => snapshot.append_texture(texture, &area),
                        Some(highlights) => {
                            snapshot.push_blend(gsk::BlendMode::Multiply);
                            snapshot.append_texture(texture, &area);
                            snapshot.pop();
                            snapshot.save();
                            place(snapshot);
                            snapshot.append_texture(highlights, &area);
                            snapshot.restore();
                            snapshot.pop();
                        }
                    }
                    snapshot.save();
                    place(snapshot);
                    snapshot.append_texture(&lifted.ink, &area);
                    snapshot.restore();
                    snapshot.pop();
                }
            }

            if let Some(live) = &mut state.live {
                let ((left, top), (width, height)) = live.raster.page_area();
                let (x, y) = self.widget_point((left, top));
                let area = graphene::Rect::new(
                    x as f32,
                    y as f32,
                    (f64::from(width) * zoom) as f32,
                    (f64::from(height) * zoom) as f32,
                );
                let texture = live
                    .texture
                    .get_or_insert_with(|| texture_from(&live.raster));
                snapshot.append_texture(texture, &area);
            }

            // The shape being dragged, as a plain line over the page.
            if let (Some(_), Some(shape)) = (state.shape_start, &state.current) {
                let cr = snapshot.append_cairo(&bounds);
                let color = shape.color;
                cr.set_source_rgb(
                    f64::from(color.red) / 255.0,
                    f64::from(color.green) / 255.0,
                    f64::from(color.blue) / 255.0,
                );
                cr.set_line_width(f64::from(shape.width) * zoom);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                for point in &shape.points {
                    let (x, y) = self.widget_point((point.x, point.y));
                    cr.line_to(x, y);
                }
                let _ = cr.stroke();
            }

            // The text field and its bar are children of this widget, which
            // GTK draws only if the widget says so.
            if let Some(editor) = &state.editor {
                let (view, bar) = (editor.ui.view.clone(), editor.ui.bar.clone());
                obj.snapshot_child(&view, snapshot);
                obj.snapshot_child(&bar, snapshot);
            }

            // The lasso and the selection frame are part of the interface,
            // not of the page, so they are drawn by GTK on top.
            // One picture alone has a frame that turns with it and handles
            // of its own; anything else a frame around all of it.
            let single = self.selected_image(state);
            let frame = match single {
                Some(_) => None,
                None => self.selection_bounds_in(state),
            };
            let adjusted = match &state.shape_edit {
                Some(edit) => Some(edit.now.clone()),
                None => self.selected_shape(state).map(|(_, stroke)| stroke),
            };
            let ends = adjusted
                .and_then(|stroke| stroke.shape)
                .filter(|_| state.drag.is_none())
                .map(|shape| self.shape_handles(&shape));
            if state.lasso.is_none() && frame.is_none() && single.is_none() && ends.is_none() {
                return;
            }
            let cr = snapshot.append_cairo(&bounds);
            let (red, green, blue) = SELECTION_COLOR;
            cr.set_source_rgb(red, green, blue);
            cr.set_line_width(1.5);
            cr.set_dash(&[6.0, 4.0], 0.0);
            if let Some(lasso) = &state.lasso {
                for &point in lasso {
                    let (x, y) = self.widget_point(point);
                    cr.line_to(x, y);
                }
                cr.close_path();
            }
            if let Some((_, image)) = &single {
                let center = self.widget_point(image.center());
                for (number, corner) in image.corners().into_iter().enumerate() {
                    let (x, y) =
                        away_from(center, self.widget_point(corner), SELECTION_PADDING * 1.4);
                    match number {
                        0 => cr.move_to(x, y),
                        _ => cr.line_to(x, y),
                    }
                }
                cr.close_path();
            }
            if let Some(frame) = frame {
                let (left, top) = self.widget_point((frame.min_x, frame.min_y));
                cr.rectangle(
                    left - SELECTION_PADDING,
                    top - SELECTION_PADDING,
                    f64::from(frame.max_x - frame.min_x) * zoom + 2.0 * SELECTION_PADDING,
                    f64::from(frame.max_y - frame.min_y) * zoom + 2.0 * SELECTION_PADDING,
                );
            }
            // Drawing into a snapshot cannot fail in a way we could handle.
            let _ = cr.stroke();
            if let Some((_, image)) = &single {
                cr.set_dash(&[], 0.0);
                cr.set_line_width(2.0);
                for (handle, (x, y)) in self.image_handles(image) {
                    match handle {
                        ImageHandle::Stretch => cr.rectangle(
                            x - CORNER_HANDLE_SIZE,
                            y - CORNER_HANDLE_SIZE,
                            2.0 * CORNER_HANDLE_SIZE,
                            2.0 * CORNER_HANDLE_SIZE,
                        ),
                        _ => cr.arc(x, y, HANDLE_RADIUS, 0.0, std::f64::consts::TAU),
                    }
                    let _ = cr.fill_preserve();
                    cr.set_source_rgb(1.0, 1.0, 1.0);
                    match handle {
                        // An open circle inside says "turn".
                        ImageHandle::Turn => {
                            cr.new_sub_path();
                            cr.arc(x, y, HANDLE_RADIUS * 0.5, 0.5, std::f64::consts::TAU - 0.5);
                        }
                        // A dash says "slide sideways".
                        ImageHandle::Shear => {
                            cr.move_to(x - HANDLE_RADIUS * 0.5, y);
                            cr.line_to(x + HANDLE_RADIUS * 0.5, y);
                        }
                        _ => {}
                    }
                    let _ = cr.stroke();
                    let (red, green, blue) = SELECTION_COLOR;
                    cr.set_source_rgb(red, green, blue);
                }
            }
            if let Some(frame) = frame {
                cr.set_dash(&[], 0.0);
                cr.set_line_width(2.0);
                let (x, y) = self.handle_center(frame);
                cr.arc(x, y, HANDLE_RADIUS, 0.0, std::f64::consts::TAU);
                let (x, y) = self.corner_handle_center(frame);
                cr.new_sub_path();
                cr.rectangle(
                    x - CORNER_HANDLE_SIZE,
                    y - CORNER_HANDLE_SIZE,
                    2.0 * CORNER_HANDLE_SIZE,
                    2.0 * CORNER_HANDLE_SIZE,
                );
                let _ = cr.fill_preserve();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                let _ = cr.stroke();
            }
            if let Some(ends) = ends {
                cr.set_dash(&[], 0.0);
                cr.set_line_width(2.0);
                for (x, y) in ends {
                    cr.new_sub_path();
                    cr.arc(x, y, HANDLE_RADIUS, 0.0, std::f64::consts::TAU);
                    cr.set_source_rgb(red, green, blue);
                    let _ = cr.fill_preserve();
                    cr.set_source_rgb(1.0, 1.0, 1.0);
                    let _ = cr.stroke();
                }
            }
        }
    }

    impl Canvas {
        pub(super) fn notebook(&self) -> &Rc<Notebook> {
            self.notebook.get().expect("set in Canvas::new")
        }

        fn document(&self) -> &RefCell<Document> {
            &self.notebook().document
        }

        /// Draws every stroke of the page, and the one being written, into a
        /// blank raster.
        pub(super) fn redraw(&self) {
            let mut guard = self.state.borrow_mut();
            let state = &mut *guard;
            // The page changed while a sharp raster was drawn on another
            // thread. That raster is out of date now, so the page is drawn
            // on the old one for the moment and made sharp again after.
            let was_pending = state.pending_raster.is_some();
            if was_pending && self.notebook().zooming.get() {
                state.pending_raster = None;
            }
            let resettle = was_pending && !self.notebook().zooming.get();
            if let Some(raster) = &mut state.raster {
                raster.clear();
                let document = self.document().borrow();
                let page = &document.pages()[self.page_index.get()];
                if state
                    .allocated_for
                    .is_some_and(|extent| extent != (page.origin, page.size))
                {
                    // An endless page grew or shrank. Drawing waits for the
                    // new size, which brings a new raster and draws again.
                    state.allocated_for = None;
                    self.obj().queue_resize();
                    return;
                }
                let still: Vec<&kritzel_core::ImageBox> = (page.images.iter().enumerate())
                    .filter(|(index, _)| {
                        (state.drag.is_none() || !state.selection.images.contains(index))
                            && (state.image_edit.as_ref()).is_none_or(|edit| edit.index != *index)
                    })
                    .map(|(_, image)| image)
                    .collect();
                let erased = state.erased.as_deref().unwrap_or_default();
                // What is dragged is left out here and drawn by `lift`;
                // the document changes only when the drag ends.
                let dragged =
                    |index: &usize| state.drag.is_some() && state.selection.strokes.contains(index);
                let kept = page
                    .strokes
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !erased.contains(index) && !dragged(index))
                    .map(|(index, stroke)| match &state.shape_edit {
                        Some(edit) if edit.index == index => &edit.now,
                        _ => stroke,
                    });
                let mut texts = page.texts.clone();
                match (&state.text_drag, &state.editor) {
                    _ if state.drag.is_some() => {
                        texts = (page.texts.iter().enumerate())
                            .filter(|(index, _)| !state.selection.texts.contains(index))
                            .map(|(_, text)| text.clone())
                            .collect();
                    }
                    (Some(drag), _) if drag.moved() => {
                        texts.remove(drag.index);
                    }
                    // While a box is edited, the text field in its place
                    // shows it.
                    (
                        _,
                        Some(TextEditor {
                            index: Some(index), ..
                        }),
                    ) => {
                        texts.remove(*index);
                    }
                    _ => {}
                }
                draw_content(
                    raster,
                    state.background.as_ref(),
                    page,
                    still,
                    document.layers(),
                    kept.chain(&state.current),
                    &texts,
                );
            }
            state.texture = None;
            state.live = None;
            drop(guard);
            self.lift();
            if resettle && self.is_plain() {
                self.settle_zoom();
            }
        }

        /// Draws what is dragged, if anything, into `State::lifted`, at its
        /// place when the drag started, and shows the page again.
        fn lift(&self) {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            state.lifted = None;
            self.obj().queue_draw();
            let Some(raster) = &state.raster else {
                return;
            };
            let document = self.document().borrow();
            let page = &document.pages()[self.page_index.get()];
            let (strokes, images, mut texts): (
                Vec<&Stroke>,
                Vec<&kritzel_core::ImageBox>,
                Vec<TextBox>,
            ) = match state.drag {
                Some(_) => (
                    (state.selection.strokes.iter())
                        .map(|&index| &page.strokes[index])
                        .collect(),
                    (state.selection.images.iter())
                        .map(|&index| &page.images[index])
                        .collect(),
                    (state.selection.texts.iter())
                        .map(|&index| page.texts[index].clone())
                        .collect(),
                ),
                None => (Vec::new(), Vec::new(), Vec::new()),
            };
            let images = match &state.image_edit {
                Some(edit) => vec![&edit.now],
                None => images,
            };
            // A box that changes its width is laid out anew for every
            // motion, at its place; a moved box keeps its layout.
            let text = state
                .text_drag
                .as_ref()
                .filter(|drag| drag.moved())
                .map(|drag| match drag.resize {
                    true => drag.result(),
                    false => drag.text.clone(),
                });
            texts.extend(text);
            if strokes.is_empty() && images.is_empty() && texts.is_empty() {
                return;
            }
            let (highlights, ink): (Vec<&Stroke>, Vec<&Stroke>) = strokes
                .into_iter()
                .partition(|stroke| stroke.brush == Brush::Highlighter);
            let highlights = (!highlights.is_empty()).then(|| {
                let mut highlight_raster = raster.blank_like();
                highlight_raster.draw_layers(document.layers(), highlights, []);
                texture_from(&highlight_raster)
            });
            let mut ink_raster = raster.blank_like();
            ink_raster.draw_images(images);
            ink_raster.draw_layers(document.layers(), ink, &texts);
            state.lifted = Some(Lifted {
                highlights,
                ink: texture_from(&ink_raster),
            });
        }

        /// How what is lifted has been moved or resized since the drag
        /// started, in points on the page.
        fn lifted_transform(state: &State) -> Transform {
            if let Some(drag) = &state.drag {
                return drag.transform;
            }
            match &state.text_drag {
                Some(drag) if !drag.resize => Transform::moving(drag.offset),
                _ => Transform::moving((0.0, 0.0)),
            }
        }

        /// Renders the background again after `BACKGROUND_DELAY`, replacing
        /// a rendering that is already planned.
        fn schedule_background(&self) {
            if let Some(timer) = self.state.borrow_mut().background_timer.take() {
                timer.remove();
            }
            let canvas = self.obj().downgrade();
            let timer = glib::timeout_add_local_once(BACKGROUND_DELAY, move || {
                if let Some(canvas) = canvas.upgrade() {
                    canvas.imp().state.borrow_mut().background_timer = None;
                    canvas.imp().refresh_background();
                }
            });
            self.state.borrow_mut().background_timer = Some(timer);
        }

        pub(super) fn refresh_background(&self) {
            let Some(background) =
                self.document().borrow().pages()[self.page_index.get()].background
            else {
                return;
            };
            // The whole page at the screen's resolution; the raster may hold
            // only part of it.
            let obj = self.obj();
            let scale = obj.scale_factor();
            let size = background_size((obj.width() * scale) as u32, (obj.height() * scale) as u32);
            if size.0 == 0 || size.1 == 0 {
                return;
            }
            let current = self
                .state
                .borrow()
                .background
                .as_ref()
                .is_some_and(|image| (image.width, image.height) == size);
            // Pages off screen wait until they are scrolled into view.
            if current || !self.is_on_screen() {
                return;
            }
            let notebook = self.notebook();
            let Some(pdf) = notebook.pdf(background.pdf) else {
                return;
            };
            let image = pdf.render_page(background.page, size.0, size.1);
            self.state.borrow_mut().background = image;
            self.redraw();
        }

        /// The part of the widget to draw: what is in view, with `margin`
        /// logical pixels around it, within the widget. `None` if nothing of
        /// it is near the view.
        fn visible_area(&self, margin: f32) -> Option<graphene::Rect> {
            let canvas = self.obj();
            let scrolled = canvas
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()?;
            let origin = scrolled.compute_point(&*canvas, &graphene::Point::new(0.0, 0.0))?;
            let view = graphene::Rect::new(
                origin.x() - margin,
                origin.y() - margin,
                scrolled.width() as f32 + 2.0 * margin,
                scrolled.height() as f32 + 2.0 * margin,
            );
            let widget =
                graphene::Rect::new(0.0, 0.0, canvas.width() as f32, canvas.height() as f32);
            let area = view.intersection(&widget)?;
            // Whole pixels, so the raster lines up with the screen.
            let left = area.x().floor();
            let top = area.y().floor();
            let width = (area.x() + area.width()).ceil() - left;
            let height = (area.y() + area.height()).ceil() - top;
            // Less than a pixel cannot get a raster; it counts as out of view.
            (width >= 1.0 && height >= 1.0).then(|| graphene::Rect::new(left, top, width, height))
        }

        /// Makes a raster for the part of the page in view and a screen
        /// around it, and draws the page into it; pages far from the view
        /// get none.
        fn rebuild_raster(&self) {
            self.state.borrow_mut().pending_raster = None;
            let plan = self.plan_raster();
            let raster = plan.spec.and_then(RasterSpec::make);
            self.install_raster(&plan, raster, false);
        }

        /// What `rebuild_raster` makes: which part of the page, how large.
        fn plan_raster(&self) -> RasterPlan {
            let area = self.visible_area(self.raster_margin());
            let scale = self.obj().scale_factor();
            let zoom = self.notebook().zoom.get();
            let origin = self.page_origin();
            // Points on the page to device pixels: zoom to logical pixels,
            // then the screen's scale factor to device pixels.
            let spec = area.map(|area| RasterSpec {
                width: (area.width() as i32 * scale) as u32,
                height: (area.height() as i32 * scale) as u32,
                scale: (f64::from(scale) * zoom) as f32,
                origin: (
                    origin.0 + (f64::from(area.x()) / zoom) as f32,
                    origin.1 + (f64::from(area.y()) / zoom) as f32,
                ),
            });
            RasterPlan { area, zoom, spec }
        }

        /// Makes `raster`, planned by `plan`, the one shown. `drawn` says
        /// the page is drawn into it already; else it is blank and drawn
        /// here.
        fn install_raster(&self, plan: &RasterPlan, raster: Option<Raster>, drawn: bool) {
            let mut state = self.state.borrow_mut();
            // Without a raster before and after there is nothing to draw
            // again. Drawing would only ask for another raster, see
            // `snapshot`, and fail the same way, over and over.
            let changed = state.raster.is_some() || raster.is_some();
            state.area = raster.as_ref().and(plan.area);
            state.raster_zoom = plan.zoom;
            state.raster = raster;
            state.texture = None;
            state.live = None;
            drop(state);
            if drawn {
                self.lift();
            } else if changed {
                self.redraw();
            }
        }

        /// Like `rebuild_raster`, but the page is drawn on another thread.
        /// Until it is done, the old raster stays, stretched to the zoom.
        /// Only for a page that nothing is done to, see `is_plain`: it is
        /// drawn as the document holds it.
        fn rebuild_raster_apart(&self) {
            let plan = self.plan_raster();
            let Some(spec) = plan.spec else {
                self.rebuild_raster();
                return;
            };
            let (page, layers) = {
                let document = self.document().borrow();
                (
                    document.pages()[self.page_index.get()].clone(),
                    document.layers().to_vec(),
                )
            };
            let (job, background) = {
                let mut state = self.state.borrow_mut();
                state.raster_jobs += 1;
                state.pending_raster = Some(state.raster_jobs);
                (state.raster_jobs, state.background.clone())
            };
            let canvas = self.obj().downgrade();
            glib::spawn_future_local(async move {
                let raster = gio::spawn_blocking(move || {
                    let mut raster = spec.make()?;
                    draw_content(
                        &mut raster,
                        background.as_ref(),
                        &page,
                        &page.images,
                        &layers,
                        &page.strokes,
                        &page.texts,
                    );
                    Some(raster)
                })
                .await
                .ok()
                .flatten();
                let Some(canvas) = canvas.upgrade() else {
                    return;
                };
                let imp = canvas.imp();
                if imp.state.borrow().pending_raster != Some(job) {
                    // The page changed meanwhile and was drawn anew.
                    return;
                }
                // Zooming went on: settling makes a raster for the zoom it
                // ends at.
                if imp.notebook().zooming.get() {
                    imp.state.borrow_mut().pending_raster = None;
                    return;
                }
                // Something is being drawn or dragged, which this raster
                // does not hold. The raster stays pending, so `redraw`
                // makes a sharp one when that is done.
                if !imp.is_plain() {
                    return;
                }
                imp.state.borrow_mut().pending_raster = None;
                // The view may have moved while drawing. A raster that
                // misses part of it would show a gap for a moment, so the
                // page is drawn again for where the view is now.
                let covers = match (imp.visible_area(0.0), plan.area) {
                    (None, _) => true,
                    (Some(needed), Some(held)) => held.contains_rect(&needed),
                    (Some(_), None) => false,
                };
                if covers {
                    let drawn = raster.is_some();
                    imp.install_raster(&plan, raster, drawn);
                } else {
                    imp.rebuild_raster_apart();
                }
            });
        }

        /// Whether nothing is dragged, edited or written on the page, so
        /// drawing it takes only the document.
        fn is_plain(&self) -> bool {
            let state = self.state.borrow();
            state.drag.is_none()
                && state.image_edit.is_none()
                && state.shape_edit.is_none()
                && state.editor.is_none()
                && state.text_drag.is_none()
                && state.current.is_none()
                && state.lifted.is_none()
                && state.erased.as_ref().is_none_or(Vec::is_empty)
        }

        /// How far around the view the raster reaches, in logical pixels:
        /// a screen, so scrolling a little needs no new raster.
        fn raster_margin(&self) -> f32 {
            self.obj()
                .ancestor(gtk::ScrolledWindow::static_type())
                .map_or(0.0, |scrolled| scrolled.height() as f32)
        }

        /// Whether the raster holds everything of the page in view.
        fn raster_covers_view(&self) -> bool {
            // The stretched picture is made to fit when zooming settles.
            if self.notebook().zooming.get() {
                return true;
            }
            let held = self.state.borrow().area;
            match (self.visible_area(0.0), held) {
                (None, _) => true,
                (Some(needed), Some(held)) => held.contains_rect(&needed),
                (Some(_), None) => false,
            }
        }

        /// See `Canvas::settle_zoom`.
        pub(super) fn settle_zoom(&self) {
            // Drawing takes long at a high zoom, so it is not done on the
            // thread that shows the interface, if the page allows it.
            if self.is_plain() {
                self.rebuild_raster_apart();
            } else {
                self.rebuild_raster();
            }
            self.schedule_background();
        }

        /// See `Canvas::update_area`.
        pub(super) fn update_area(&self) {
            // A raster is being drawn for the view; when it arrives it is
            // checked against the view then.
            if self.notebook().zooming.get() || self.state.borrow().pending_raster.is_some() {
                return;
            }
            // A page that left the view keeps its raster while it is near,
            // for scrolling back, and gives it up once it is far.
            let far = self.state.borrow().raster.is_some()
                && self.visible_area(self.raster_margin()).is_none();
            if far || !self.raster_covers_view() {
                self.rebuild_raster();
            }
        }

        /// Whether any part of the page is inside the visible part of the
        /// scrolled window around the pages.
        fn is_on_screen(&self) -> bool {
            let canvas = self.obj();
            let Some(scrolled) = canvas
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
            else {
                return false;
            };
            let Some(bounds) = canvas.compute_bounds(&scrolled) else {
                return false;
            };
            let visible =
                graphene::Rect::new(0.0, 0.0, scrolled.width() as f32, scrolled.height() as f32);
            bounds.intersection(&visible).is_some()
        }

        /// The one selected stroke, if it is a shape that can be adjusted.
        fn selected_shape(&self, state: &State) -> Option<(usize, Stroke)> {
            let selection = &state.selection;
            let [index] = selection.strokes[..] else {
                return None;
            };
            if !selection.texts.is_empty() {
                return None;
            }
            let document = self.document().borrow();
            let stroke = document.pages()[self.page_index.get()].strokes.get(index)?;
            stroke.shape.is_some().then(|| (index, stroke.clone()))
        }

        /// Where the handles at the ends of `shape` sit in the widget:
        /// `from` first, then `to`.
        fn shape_handles(&self, shape: &kritzel_core::Shape) -> [(f64, f64); 2] {
            [self.widget_point(shape.from), self.widget_point(shape.to)]
        }

        /// The frame around the selection, in points on the page, moved
        /// and resized along while it is dragged. `None` without a
        /// selection.
        fn selection_bounds_in(&self, state: &State) -> Option<Bounds> {
            if state.shape_edit.is_some() {
                return None;
            }
            if let Some(drag) = &state.drag {
                return Some(drag.frame.transformed(&drag.transform));
            }
            let document = self.document().borrow();
            let page = &document.pages()[self.page_index.get()];
            kritzel_ink::content_bounds(
                (state.selection.strokes.iter()).map(|&index| &page.strokes[index]),
                (state.selection.images.iter()).map(|&index| &page.images[index]),
                (state.selection.texts.iter()).map(|&index| {
                    let text = &page.texts[index];
                    (text, text_height(text))
                }),
            )
        }

        /// See `Canvas::is_laid_out`.
        pub(super) fn is_laid_out(&self) -> bool {
            self.state.borrow().allocated_for == Some((self.page_origin(), self.page_size()))
        }

        /// The point of the page at the widget's top left corner.
        fn page_origin(&self) -> (f32, f32) {
            self.document().borrow().pages()[self.page_index.get()].origin
        }

        /// The sample's position in points on the page. The sample is in
        /// logical pixels of the widget, which starts at the page's origin.
        fn page_point(&self, sample: &PenSample) -> (f32, f32) {
            let zoom = self.notebook().zoom.get();
            let (left, top) = self.page_origin();
            (
                left + (sample.x / zoom) as f32,
                top + (sample.y / zoom) as f32,
            )
        }

        /// Where a point on the page lies in the widget, in logical pixels.
        fn widget_point(&self, (x, y): (f32, f32)) -> (f64, f64) {
            let zoom = self.notebook().zoom.get();
            let (left, top) = self.page_origin();
            (f64::from(x - left) * zoom, f64::from(y - top) * zoom)
        }

        /// The one selected picture and its index, if the selection is only
        /// that. It comes as dragged so far.
        fn selected_image(&self, state: &State) -> Option<(usize, kritzel_core::ImageBox)> {
            let selection = &state.selection;
            if !selection.strokes.is_empty()
                || !selection.texts.is_empty()
                || selection.images.len() != 1
            {
                return None;
            }
            let index = selection.images[0];
            if let Some(edit) = &state.image_edit {
                return Some((index, edit.now.clone()));
            }
            let document = self.document().borrow();
            let image = document.pages()[self.page_index.get()].images.get(index)?;
            Some((index, image.clone()))
        }

        /// Where the handles of the single selected `image` sit, in
        /// logical pixels, turning with it: the one that moves it above
        /// the middle of its top side, the one that stretches it at the
        /// lower right corner and the one that turns it at the upper right
        /// corner.
        fn image_handles(&self, image: &kritzel_core::ImageBox) -> [(ImageHandle, (f64, f64)); 4] {
            let corners = image.corners().map(|corner| self.widget_point(corner));
            let center = self.widget_point(image.center());
            let top_middle = (
                (corners[0].0 + corners[1].0) / 2.0,
                (corners[0].1 + corners[1].1) / 2.0,
            );
            [
                (
                    ImageHandle::Move,
                    away_from(center, top_middle, SELECTION_PADDING + HANDLE_GAP),
                ),
                (
                    ImageHandle::Stretch,
                    away_from(center, corners[2], SELECTION_PADDING * 1.4),
                ),
                (
                    ImageHandle::Turn,
                    away_from(center, corners[1], SELECTION_PADDING + HANDLE_GAP / 2.0),
                ),
                (
                    ImageHandle::Shear,
                    away_from(
                        center,
                        (
                            (corners[2].0 + corners[3].0) / 2.0,
                            (corners[2].1 + corners[3].1) / 2.0,
                        ),
                        SELECTION_PADDING + HANDLE_GAP / 2.0,
                    ),
                ),
            ]
        }

        /// Where the handle of a selection with `bounds` (in points) sits,
        /// in logical pixels: centered above its frame, or below it when
        /// the frame touches the top of the page.
        fn handle_center(&self, bounds: Bounds) -> (f64, f64) {
            let (left, top) = self.widget_point((bounds.min_x, bounds.min_y));
            let (right, bottom) = self.widget_point((bounds.max_x, bounds.max_y));
            let x = (left + right) / 2.0;
            let above = top - SELECTION_PADDING - HANDLE_GAP;
            let y = if above >= HANDLE_RADIUS {
                above
            } else {
                bottom + SELECTION_PADDING + HANDLE_GAP
            };
            (x, y)
        }

        /// Where the handle that resizes a selection with `bounds` (in
        /// points) sits, in logical pixels: on the lower right corner of
        /// its frame.
        fn corner_handle_center(&self, bounds: Bounds) -> (f64, f64) {
            let (right, bottom) = self.widget_point((bounds.max_x, bounds.max_y));
            (right + SELECTION_PADDING, bottom + SELECTION_PADDING)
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

        /// Where the sample is, in the coordinates of the scrolled window
        /// around the pages. Unlike the canvas's own, they do not change
        /// when the page moves under the pen.
        fn in_scrolled_window(&self, sample: &PenSample) -> Option<(f64, f64)> {
            let canvas = self.obj();
            let scrolled = canvas
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()?;
            let point = canvas.compute_point(
                &scrolled,
                &graphene::Point::new(sample.x as f32, sample.y as f32),
            )?;
            Some((f64::from(point.x()), f64::from(point.y())))
        }

        /// Hand tool: scrolls so that the page stays under the pen.
        fn hand_move(&self, sample: &PenSample) {
            let (Some(from), Some(to)) = (
                self.state.borrow().hand_from,
                self.in_scrolled_window(sample),
            ) else {
                return;
            };
            let Some(scrolled) = self
                .obj()
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
            else {
                return;
            };
            for (adjustment, moved) in [
                (scrolled.hadjustment(), from.0 - to.0),
                (scrolled.vadjustment(), from.1 - to.1),
            ] {
                adjustment.set_value(adjustment.value() + moved);
            }
            self.state.borrow_mut().hand_from = Some(to);
        }

        fn pen_down(&self, sample: &PenSample) {
            self.report("down", sample);
            // The text field takes the pen itself; anywhere else ends the
            // editing.
            if self.on_editor(sample) {
                return;
            }
            self.close_editor();
            let tool = self.notebook().tool.get();
            if sample.eraser || tool == Tool::Eraser {
                // Erasing changes the strokes, so a selection would point at
                // the wrong ones.
                self.obj().clear_selection();
                self.state.borrow_mut().erased = Some(Vec::new());
                self.erase_at(sample);
                return;
            }
            if tool == Tool::Hand {
                self.state.borrow_mut().hand_from = self.in_scrolled_window(sample);
                return;
            }
            if tool == Tool::Text {
                self.text_down(sample);
                return;
            }
            if tool == Tool::Shape {
                self.state.borrow_mut().shape_start = Some(self.page_point(sample));
                self.update_shape(sample);
                return;
            }
            if matches!(tool, Tool::Lasso | Tool::Select) {
                self.lasso_down(sample);
                return;
            }
            let notebook = self.notebook();
            let (pen, brush) = match tool {
                Tool::Highlighter => (notebook.highlighter.get(), Brush::Highlighter),
                Tool::Fountain => (notebook.fountain.get(), Brush::Fountain),
                _ => (notebook.pen.get(), Brush::Pen),
            };
            let mut stroke = Stroke::new(pen.width, pen.color);
            stroke.brush = brush;
            stroke.layer = self.notebook().layer.get();
            stroke.started_at_ms = now_ms();
            let covered = {
                let document = self.document().borrow();
                covers(&document, self.page_index.get(), stroke.layer)
            };
            let mut state = self.state.borrow_mut();
            state.current = Some(stroke);
            state.current_started_ms = sample.time_ms;
            state.current_covered = covered;
            drop(state);
            self.add_point(sample);
        }

        fn pen_motion(&self, sample: &PenSample) {
            self.report("motion", sample);
            if self.state.borrow().hand_from.is_some() {
                self.hand_move(sample);
                return;
            }
            if self.state.borrow().erased.is_some() {
                self.erase_at(sample);
                return;
            }
            let point = self.page_point(sample);
            {
                let mut state = self.state.borrow_mut();
                if let Some(drag) = &mut state.drag {
                    drag.follow(point);
                    drop(state);
                    self.obj().queue_draw();
                    return;
                }
                if let Some(edit) = &mut state.image_edit {
                    edit.follow(point, sample.shift);
                    drop(state);
                    self.lift();
                    self.obj().queue_draw();
                    return;
                }
                if let Some(edit) = &mut state.shape_edit {
                    edit.follow(point);
                    drop(state);
                    self.redraw();
                    return;
                }
                let lifted = state.lifted.is_some();
                if let Some(drag) = &mut state.text_drag {
                    drag.offset = (point.0 - drag.start.0, point.1 - drag.start.1);
                    let (moved, resize) = (drag.moved(), drag.resize);
                    drop(state);
                    if moved != lifted {
                        // The box is taken off the page or put back.
                        self.redraw();
                    } else if moved && resize {
                        self.lift();
                    } else {
                        self.obj().queue_draw();
                    }
                    return;
                }
                if let Some(lasso) = &mut state.lasso {
                    if self.notebook().tool.get() == Tool::Select {
                        let (x0, y0) = lasso[0];
                        *lasso = vec![(x0, y0), (point.0, y0), point, (x0, point.1)];
                    } else {
                        lasso.push(point);
                    }
                    drop(state);
                    self.obj().queue_draw();
                    return;
                }
            }
            if self.state.borrow().shape_start.is_some() {
                self.update_shape(sample);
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
            if self.state.borrow_mut().hand_from.take().is_some() {
                return;
            }
            let erased = self.state.borrow_mut().erased.take();
            if let Some(erased) = erased {
                self.document()
                    .borrow_mut()
                    .remove_items(self.page_index.get(), &erased, &[], &[]);
                self.notebook()
                    .changed(Changed::Page(self.page_index.get()));
                self.redraw();
                return;
            }
            if self.lasso_up() {
                return;
            }
            if self.state.borrow().shape_start.is_some() {
                self.update_shape(sample);
                self.state.borrow_mut().shape_start = None;
                let shape = self.state.borrow_mut().current.take();
                // A tap without moving leaves no shape.
                if let Some(shape) = shape.filter(|shape| {
                    kritzel_ink::bounds([shape])
                        .is_some_and(|b| b.max_x - b.min_x + b.max_y - b.min_y > 1.0)
                }) {
                    let page = self.page_index.get();
                    self.document().borrow_mut().add_stroke(page, shape);
                    self.notebook().changed(Changed::Page(page));
                }
                self.redraw();
                return;
            }
            let text_drag = self.state.borrow_mut().text_drag.take();
            if let Some(drag) = text_drag {
                if drag.moved() {
                    let page = self.page_index.get();
                    self.document()
                        .borrow_mut()
                        .set_text(page, drag.index, drag.result());
                    self.notebook().changed(Changed::Page(page));
                    self.redraw();
                } else if !self.run_text_action(&drag) {
                    self.open_editor(Some(drag.index), drag.text);
                }
                return;
            }
            if self.state.borrow().current.is_none() {
                return;
            }
            self.add_point(sample);

            // Taken first: the borrow must end before the block borrows again.
            let finished = self.state.borrow_mut().current.take();
            if let Some(stroke) = finished {
                // The finished stroke moves from its own raster onto the
                // page's, which goes to the screen once.
                {
                    let mut state = self.state.borrow_mut();
                    if state.live.take().is_some()
                        && let Some(raster) = &mut state.raster
                    {
                        raster.draw_stroke(&stroke);
                        state.texture = None;
                    }
                }
                self.obj().queue_draw();
                self.document()
                    .borrow_mut()
                    .add_stroke(self.page_index.get(), stroke);
                self.notebook()
                    .changed(Changed::Page(self.page_index.get()));
            }
            if let Some(latency) = &self.notebook().latency {
                latency.stroke_finished();
            }
        }

        /// Forgets what the pen or finger was doing since it went down, as
        /// if it never had: a cancelled gesture gets no `pen_up`.
        fn pen_cancel(&self) {
            let was_busy = {
                let mut state = self.state.borrow_mut();
                // `|` and not `||`: every one of them has to be taken.
                state.current.take().is_some()
                    | state.shape_start.take().is_some()
                    | state.hand_from.take().is_some()
                    | state.erased.take().is_some()
                    | state.lasso.take().is_some()
                    | state.drag.take().is_some()
                    | state.image_edit.take().is_some()
                    | state.shape_edit.take().is_some()
                    | state.text_drag.take().is_some()
            };
            // Shows what was hidden while it was erased or dragged. A finger
            // that only scrolls ends up here too and needs no redraw.
            if was_busy {
                self.redraw();
            }
        }

        /// A tap on a task box ticks it, a tap on a web link opens it.
        /// Returns whether the tap hit one; else it edits the text box.
        fn run_text_action(&self, drag: &TextDrag) -> bool {
            let text = &drag.text;
            let action = kritzel_text::action_at(
                &text.markdown,
                text.width,
                text.size,
                drag.start.0 - text.x,
                drag.start.1 - text.y,
            );
            match action {
                Some(kritzel_text::Action::ToggleTask { range }) => {
                    let page = self.page_index.get();
                    let ticked = TextBox {
                        markdown: kritzel_text::toggle_task(&text.markdown, range),
                        ..text.clone()
                    };
                    self.document()
                        .borrow_mut()
                        .set_text(page, drag.index, ticked);
                    self.notebook().changed(Changed::Page(page));
                    self.redraw();
                    true
                }
                Some(kritzel_text::Action::OpenLink { url })
                    if crate::page_tools::page_id_in(&url).is_some() =>
                {
                    let id = url.trim_start_matches(crate::page_tools::PAGE_LINK_PREFIX);
                    let _ = self
                        .obj()
                        .activate_action("app.open-page", Some(&id.to_variant()));
                    true
                }
                Some(kritzel_text::Action::OpenLink { url }) => {
                    let window = self.obj().root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(&url).launch(
                        window.as_ref(),
                        None::<&gio::Cancellable>,
                        move |result| {
                            if let Err(error) = result {
                                glib::g_warning!(LOG_DOMAIN, "Could not open {url}: {error}");
                            }
                        },
                    );
                    true
                }
                Some(kritzel_text::Action::OpenNote { name }) => {
                    let _ = self
                        .obj()
                        .activate_action("app.open-note", Some(&name.to_variant()));
                    true
                }
                None => false,
            }
        }

        /// With the shape tool: makes the shape from where the pen went
        /// down to the sample the stroke being drawn, shown at once.
        fn update_shape(&self, sample: &PenSample) {
            let Some(start) = self.state.borrow().shape_start else {
                return;
            };
            let end = self.page_point(sample);
            let notebook = self.notebook();
            let pen = notebook.pen.get();
            let mut stroke = Stroke::new(pen.width, pen.color);
            stroke.layer = notebook.layer.get();
            stroke.started_at_ms = now_ms();
            let shape = kritzel_core::Shape {
                kind: notebook.shape.get(),
                from: start,
                to: end,
            };
            self.state.borrow_mut().current = Some(kritzel_ink::reshaped(&stroke, shape));
            // `snapshot` shows the shape as a line over the page; drawing
            // the whole page again for every move would make dragging lag.
            self.obj().queue_draw();
        }

        /// Sets a cursor that previews the chosen tool at the current zoom:
        /// a dot as wide as the pen's stroke, or a ring as large as the
        /// eraser.
        fn update_cursor(&self) {
            let notebook = self.notebook();
            let tool = notebook.tool.get();
            let pen = match tool {
                Tool::Highlighter => notebook.highlighter.get(),
                Tool::Fountain => notebook.fountain.get(),
                _ => notebook.pen.get(),
            };
            let key = (tool, pen, notebook.zoom.get());
            if self.state.borrow().cursor_for == Some(key) {
                return;
            }
            let (tool, pen, zoom) = key;
            let cursor = match tool {
                Tool::Pen | Tool::Highlighter | Tool::Fountain => {
                    cursor::new(Shape::Dot(pen.color), f64::from(pen.width) * zoom)
                }
                Tool::Eraser => cursor::new(Shape::Ring, ERASER_RADIUS * 2.0),
                Tool::Select => gdk::Cursor::from_name("default", None)
                    .unwrap_or_else(|| cursor::new(Shape::Ring, 4.0)),
                Tool::Lasso | Tool::Shape => gdk::Cursor::from_name("crosshair", None)
                    .unwrap_or_else(|| cursor::new(Shape::Ring, 4.0)),
                Tool::Hand => gdk::Cursor::from_name("grab", None)
                    .unwrap_or_else(|| cursor::new(Shape::Ring, 4.0)),
                Tool::Text => gdk::Cursor::from_name("text", None)
                    .unwrap_or_else(|| cursor::new(Shape::Ring, 4.0)),
            };
            self.obj().set_cursor(Some(&cursor));
            self.state.borrow_mut().cursor_for = Some(key);
        }

        /// The selection as a picture, with the Markdown of its text boxes.
        pub(super) fn copied_selection(&self) -> Option<crate::clipboard::Copied> {
            let state = self.state.borrow();
            let selection = &state.selection;
            if selection.is_empty() {
                return None;
            }
            let document = self.document().borrow();
            let page = &document.pages()[self.page_index.get()];
            let strokes: Vec<&Stroke> = (selection.strokes.iter())
                .map(|&index| &page.strokes[index])
                .collect();
            let images: Vec<&kritzel_core::ImageBox> = (selection.images.iter())
                .map(|&index| &page.images[index])
                .collect();
            let texts: Vec<&TextBox> = (selection.texts.iter())
                .map(|&index| &page.texts[index])
                .collect();
            let area = kritzel_ink::content_bounds(
                strokes.iter().copied(),
                images.iter().copied(),
                texts.iter().map(|&text| (text, text_height(text))),
            )?;
            // Twice the page's resolution, but at most this many pixels on
            // a side.
            let (width, height) = (area.max_x - area.min_x, area.max_y - area.min_y);
            let scale = (COPY_MAX_PIXELS / width.max(height)).min(2.0);
            let mut raster = Raster::for_area(
                (width * scale).ceil() as u32,
                (height * scale).ceil() as u32,
                scale,
                (area.min_x, area.min_y),
            )?;
            raster.draw_images(images);
            raster.draw_layers(document.layers(), strokes, texts.iter().copied());
            let markdown = (!texts.is_empty()).then(|| {
                let parts: Vec<&str> = texts.iter().map(|text| text.markdown.as_str()).collect();
                parts.join("\n\n")
            });
            Some(crate::clipboard::Copied {
                picture: texture_from(&raster),
                markdown,
            })
        }

        pub(super) fn clear_selection(&self) {
            let had_selection = !std::mem::take(&mut self.state.borrow_mut().selection).is_empty();
            if had_selection {
                self.notebook().selection_changed(false);
                self.obj().queue_draw();
            }
        }

        pub(super) fn delete_selection(&self) {
            let selection = std::mem::take(&mut self.state.borrow_mut().selection);
            if selection.is_empty() {
                return;
            }
            let page = self.page_index.get();
            self.document().borrow_mut().remove_items(
                page,
                &selection.strokes,
                &selection.images,
                &selection.texts,
            );
            self.notebook().selection_changed(false);
            self.notebook().changed(Changed::Page(page));
            self.redraw();
        }

        /// With the text tool: a touch on a text box edits it, anywhere else
        /// starts a new text box there.
        fn text_down(&self, sample: &PenSample) {
            self.close_editor();
            let (x, y) = self.page_point(sample);
            let new = {
                let document = self.document().borrow();
                let page = &document.pages()[self.page_index.get()];
                // The box on top: on the highest layer, and of those the
                // last one, as they are drawn.
                let hit = page.texts.iter().enumerate().filter(|(_, text)| {
                    if !document.layer_shown(text.layer) {
                        return false;
                    }
                    text_bounds(text).contains(x, y)
                });
                let hit = hit.max_by_key(|(index, text)| (text.layer, *index));
                if let Some((index, text)) = hit {
                    // Moving the pen moves the box, or changes its width at
                    // the right edge; lifting it at once opens the editor.
                    self.state.borrow_mut().text_drag = Some(TextDrag {
                        index,
                        text: text.clone(),
                        resize: x >= text.x + text.width - TEXT_RESIZE_STRIP,
                        start: (x, y),
                        offset: (0.0, 0.0),
                    });
                    return;
                }
                let room = page.origin.0 + page.size.width - x - TEXT_BOX_MARGIN;
                TextBox {
                    x,
                    y,
                    width: room.clamp(MIN_TEXT_BOX_WIDTH, TEXT_BOX_WIDTH),
                    size: self.notebook().text_size.get(),
                    markdown: String::new(),
                    layer: self.notebook().layer.get(),
                }
            };
            self.open_editor(None, new);
        }

        fn open_editor(&self, index: Option<usize>, text: TextBox) {
            let ui = crate::markdown_editor::new(&text.markdown, text.size);
            // The field grows with the text, so the box needs a new place.
            ui.view.buffer().connect_changed(glib::clone!(
                #[weak(rename_to = canvas)]
                self.obj(),
                move |_| canvas.queue_allocate()
            ));
            ui.size.connect_value_changed(glib::clone!(
                #[weak(rename_to = canvas)]
                self.obj(),
                move |_| canvas.queue_allocate()
            ));
            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak(rename_to = canvas)]
                self.obj(),
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if key == gdk::Key::Escape {
                        canvas.imp().close_editor();
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
            ));
            ui.view.add_controller(keys);
            ui.bar.set_parent(&*self.obj());
            ui.view.set_parent(&*self.obj());
            let view = ui.view.clone();
            self.state.borrow_mut().editor = Some(TextEditor { ui, index, text });
            self.place_editor();
            self.redraw();
            view.grab_focus();
        }

        /// Puts the text field over its text box and the bar above it. The
        /// field is as wide as the box and as high as its text needs.
        fn place_editor(&self) {
            let state = self.state.borrow();
            let Some(editor) = &state.editor else {
                return;
            };
            let zoom = self.notebook().zoom.get();
            let (left, top) = self.widget_point((editor.text.x, editor.text.y));
            let width = ((f64::from(editor.text.width) * zoom) as i32).max(1);
            // The size field may show a size not yet taken over.
            let size = editor.ui.size.value();
            crate::markdown_editor::set_font_size(&editor.ui, size * zoom);
            let (_, height, _, _) = editor.ui.view.measure(gtk::Orientation::Vertical, width);
            let height = height.max((size * zoom) as i32);
            editor.ui.view.allocate(
                width,
                height,
                -1,
                Some(
                    gsk::Transform::new().translate(&graphene::Point::new(left as f32, top as f32)),
                ),
            );
            let (_, bar_width, _, _) = editor.ui.bar.measure(gtk::Orientation::Horizontal, -1);
            let (_, bar_height, _, _) =
                editor.ui.bar.measure(gtk::Orientation::Vertical, bar_width);
            // Above the field, or below it at the top of the page.
            let gap = 8;
            let bar_top = if top as i32 >= bar_height + gap {
                top as i32 - bar_height - gap
            } else {
                top as i32 + height + gap
            };
            editor.ui.bar.allocate(
                bar_width.max(width.min(360)),
                bar_height,
                -1,
                Some(
                    gsk::Transform::new()
                        .translate(&graphene::Point::new(left as f32, bar_top as f32)),
                ),
            );
        }

        /// Whether `sample` lies on the text field, which handles the pen
        /// itself.
        fn on_editor(&self, sample: &PenSample) -> bool {
            let state = self.state.borrow();
            let Some(editor) = &state.editor else {
                return false;
            };
            let canvas = self.obj();
            [
                editor.ui.view.upcast_ref::<gtk::Widget>(),
                editor.ui.bar.upcast_ref(),
            ]
            .into_iter()
            .filter_map(|widget| widget.compute_bounds(&*canvas))
            .any(|bounds| {
                bounds.contains_point(&graphene::Point::new(sample.x as f32, sample.y as f32))
            })
        }

        /// Takes over what was typed and closes the editor. An emptied text
        /// box is removed; every change can be undone.
        fn close_editor(&self) {
            let Some(editor) = self.state.borrow_mut().editor.take() else {
                return;
            };
            // A size typed into the field counts even without Enter.
            editor.ui.size.update();
            let mut typed = editor.typed();
            // Longer text would make the notebook impossible to open again.
            if typed.markdown.len() > TextBox::MAX_LENGTH {
                let end = typed.markdown.floor_char_boundary(TextBox::MAX_LENGTH);
                typed.markdown.truncate(end);
                // Translators: shown when a text box holds more than 1 MiB.
                let message = gettextrs::gettext("The text was too long and was shortened");
                self.notebook().toast(&message);
            }
            if typed.size != editor.text.size {
                // New boxes take the size chosen last.
                self.notebook().text_size.set(typed.size);
            }
            editor.ui.bar.unparent();
            editor.ui.view.unparent();

            let page = self.page_index.get();
            let empty = typed.markdown.trim().is_empty();
            {
                let mut document = self.document().borrow_mut();
                match editor.index {
                    None if empty => return,
                    None => {
                        document.add_text(page, typed);
                    }
                    Some(index) if empty => document.remove_text(page, index),
                    Some(index) => document.set_text(page, index, typed),
                }
            }
            self.notebook().changed(Changed::Page(page));
            self.redraw();
        }

        /// With the lasso tool: a touch on one of the selection's handles
        /// starts moving or resizing it, anywhere else starts a new lasso.
        fn lasso_down(&self, sample: &PenSample) {
            let point = self.page_point(sample);
            let single = self.selected_image(&self.state.borrow());
            if let Some((index, image)) = single {
                let grabbed = (self.image_handles(&image).into_iter())
                    .map(|(handle, (x, y))| (handle, (sample.x - x).hypot(sample.y - y)))
                    .filter(|&(_, distance)| distance <= HANDLE_REACH)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((handle, _)) = grabbed {
                    self.state.borrow_mut().image_edit = Some(ImageEdit {
                        index,
                        handle,
                        before: image.clone(),
                        now: image,
                        start: point,
                    });
                    // The picture leaves the page and is lifted.
                    self.redraw();
                    return;
                }
            }
            let shape = self.selected_shape(&self.state.borrow());
            if let Some((index, before)) = shape {
                let ends = self.shape_handles(&before.shape.expect("a shape was selected"));
                let grabbed = (ends.into_iter().enumerate())
                    .map(|(number, (x, y))| (number == 1, (sample.x - x).hypot(sample.y - y)))
                    .filter(|&(_, distance)| distance <= HANDLE_REACH)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((to, _)) = grabbed {
                    self.state.borrow_mut().shape_edit = Some(ShapeEdit {
                        index,
                        to,
                        now: before.clone(),
                        before,
                    });
                    self.redraw();
                    return;
                }
            }
            let drag = {
                let state = self.state.borrow();
                self.selection_bounds_in(&state).and_then(|frame| {
                    let distance = |(x, y): (f64, f64)| (sample.x - x).hypot(sample.y - y);
                    let to_move = distance(self.handle_center(frame));
                    let to_resize = distance(self.corner_handle_center(frame));
                    // The nearer handle wins where both are in reach.
                    (to_move.min(to_resize) <= HANDLE_REACH).then_some(Drag {
                        start: point,
                        frame,
                        resize: to_resize < to_move,
                        transform: Transform::moving((0.0, 0.0)),
                    })
                })
            };
            if drag.is_some() {
                self.state.borrow_mut().drag = drag;
                self.redraw();
                return;
            }
            if self.notebook().tool.get() == Tool::Select && self.select_down(point) {
                return;
            }
            self.obj().clear_selection();
            self.notebook().take_selection(&self.obj());
            self.state.borrow_mut().lasso = Some(vec![point]);
            self.obj().queue_draw();
        }

        /// With the select tool: a touch inside the selection frame or on an
        /// object starts moving the selection, selecting the object first
        /// if it is not selected yet. Returns false on empty paper, where a
        /// rectangle is dragged instead.
        fn select_down(&self, point: (f32, f32)) -> bool {
            let inside = |frame: Bounds| {
                (frame.min_x..=frame.max_x).contains(&point.0)
                    && (frame.min_y..=frame.max_y).contains(&point.1)
            };
            let frame = self.selection_bounds_in(&self.state.borrow());
            let frame = match frame.filter(|&frame| inside(frame)) {
                Some(frame) => frame,
                None => {
                    let Some(hit) = self.item_at(point) else {
                        return false;
                    };
                    self.state.borrow_mut().selection = hit;
                    self.notebook().selection_changed(true);
                    let frame = self.selection_bounds_in(&self.state.borrow());
                    let Some(frame) = frame else {
                        return false;
                    };
                    frame
                }
            };
            self.state.borrow_mut().drag = Some(Drag {
                start: point,
                frame,
                resize: false,
                transform: Transform::moving((0.0, 0.0)),
            });
            self.redraw();
            true
        }

        /// The topmost object of the current layers at `point`, as a
        /// selection of just it: a stroke the point touches, else a text
        /// box or picture it lies in.
        fn item_at(&self, point: (f32, f32)) -> Option<Selection> {
            let document = self.document().borrow();
            let on_current_layer = self.notebook().on_current_layer(&document);
            let page = &document.pages()[self.page_index.get()];
            let radius = (ERASER_RADIUS / self.notebook().zoom.get()) as f32;
            let inside = |bounds: kritzel_ink::Bounds| {
                (bounds.min_x..=bounds.max_x).contains(&point.0)
                    && (bounds.min_y..=bounds.max_y).contains(&point.1)
            };
            let stroke = (page.strokes.iter().enumerate()).rev().find(|(_, stroke)| {
                on_current_layer(stroke.layer)
                    && kritzel_ink::hits(stroke, point.0, point.1, radius)
            });
            if let Some((index, _)) = stroke {
                return Some(Selection {
                    strokes: vec![index],
                    ..Selection::default()
                });
            }
            let text = (page.texts.iter().enumerate())
                .rev()
                .find(|(_, text)| on_current_layer(text.layer) && inside(text_bounds(text)));
            if let Some((index, _)) = text {
                return Some(Selection {
                    texts: vec![index],
                    ..Selection::default()
                });
            }
            (page.images.iter().enumerate())
                .rev()
                .find(|(_, image)| inside(image_bounds(image)))
                .map(|(index, _)| Selection {
                    images: vec![index],
                    ..Selection::default()
                })
        }

        /// Ends a drag or a lasso. Returns whether one was in progress.
        fn lasso_up(&self) -> bool {
            let edit = self.state.borrow_mut().image_edit.take();
            if let Some(edit) = edit {
                let page = self.page_index.get();
                if edit.now != edit.before {
                    self.document()
                        .borrow_mut()
                        .set_image(page, edit.index, edit.now);
                    self.notebook().changed(Changed::Page(page));
                }
                self.redraw();
                return true;
            }
            let edit = self.state.borrow_mut().shape_edit.take();
            if let Some(edit) = edit {
                let page = self.page_index.get();
                self.document()
                    .borrow_mut()
                    .set_stroke(page, edit.index, edit.now);
                self.notebook().changed(Changed::Page(page));
                self.redraw();
                return true;
            }
            let (drag, lasso) = {
                let mut state = self.state.borrow_mut();
                (state.drag.take(), state.lasso.take())
            };
            let page = self.page_index.get();
            if let Some(drag) = drag {
                let selection = self.state.borrow().selection.clone();
                let Selection {
                    strokes,
                    images,
                    texts,
                } = &selection;
                let mut document = self.document().borrow_mut();
                if drag.resize {
                    document.scale_items(page, strokes, images, texts, drag.transform);
                } else {
                    let (dx, dy) = drag.transform.offset;
                    document.move_items(page, strokes, images, texts, dx, dy);
                }
                drop(document);
                self.notebook().changed(Changed::Page(page));
                self.redraw();
                return true;
            }
            let Some(lasso) = lasso else {
                return false;
            };
            let selection = {
                let document = self.document().borrow();
                let on_current_layer = self.notebook().on_current_layer(&document);
                let page = &document.pages()[page];
                Selection {
                    strokes: (page.strokes.iter().enumerate())
                        .filter(|(_, stroke)| {
                            on_current_layer(stroke.layer)
                                && kritzel_ink::lasso_captures(stroke, &lasso)
                        })
                        .map(|(index, _)| index)
                        .collect(),
                    images: (page.images.iter().enumerate())
                        .filter(|(_, image)| {
                            kritzel_ink::lasso_captures_area(image_bounds(image), &lasso)
                        })
                        .map(|(index, _)| index)
                        .collect(),
                    texts: (page.texts.iter().enumerate())
                        .filter(|(_, text)| {
                            on_current_layer(text.layer)
                                && kritzel_ink::lasso_captures_area(text_bounds(text), &lasso)
                        })
                        .map(|(index, _)| index)
                        .collect(),
                }
            };
            let selected = !selection.is_empty();
            self.state.borrow_mut().selection = selection;
            self.notebook().selection_changed(selected);
            self.obj().queue_draw();
            true
        }

        /// Hides every stroke the eraser touches at the sample's position.
        fn erase_at(&self, sample: &PenSample) {
            let (x, y) = self.page_point(sample);
            let radius = (ERASER_RADIUS / self.notebook().zoom.get()) as f32;

            let touched_new = {
                let mut state = self.state.borrow_mut();
                let Some(erased) = &mut state.erased else {
                    return;
                };
                let document = self.document().borrow();
                let on_current_layer = self.notebook().on_current_layer(&document);
                let page = &document.pages()[self.page_index.get()];
                let before = erased.len();
                for (index, stroke) in page.strokes.iter().enumerate() {
                    if on_current_layer(stroke.layer)
                        && !erased.contains(&index)
                        && kritzel_ink::hits(stroke, x, y, radius)
                    {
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
        fn add_point(&self, sample: &PenSample) {
            let pressure = sample
                .pressure
                .map_or(PRESSURE_WITHOUT_AXIS, |pressure| pressure as f32);
            let started_ms = self.state.borrow().current_started_ms;
            let (x, y) = self.page_point(sample);
            let point = StrokePoint {
                x,
                y,
                pressure,
                // GTK's event clock wraps around after about 49 days.
                time_ms: sample.time_ms.wrapping_sub(started_ms),
                tilt: sample.tilt.map(|(x, y)| (x as f32, y as f32)),
            };

            let drawn_piece = {
                let mut state = self.state.borrow_mut();
                let state = &mut *state;
                let Some(stroke) = &mut state.current else {
                    return;
                };
                stroke.push(point);
                match (&state.raster, stroke.brush) {
                    (Some(raster), Brush::Pen | Brush::Fountain) if !state.current_covered => {
                        draw_live(&mut state.live, raster, stroke);
                        true
                    }
                    _ => false,
                }
            };
            if let Some(latency) = &self.notebook().latency {
                latency.drawn(sample.time_ms);
            }
            if drawn_piece {
                self.obj().queue_draw();
            } else {
                // A highlighter lies behind the ink, and ink below an upper
                // layer lies behind that layer, so the whole page is drawn
                // again. Costlier than drawing the newest piece; whether it
                // is fast enough is part of E2.4.
                self.redraw();
            }
        }
    }
}

/// How far around the stroke being written its raster reaches, in device
/// pixels, so it does not have to grow with every point.
const LIVE_ROOM: f32 = 400.0;

/// Draws the newest piece of `stroke` onto `live`, which is made, or made
/// larger by starting anew, when the stroke has left it. `raster` is the
/// page's: the live raster never reaches beyond it.
fn draw_live(live: &mut Option<imp::Live>, raster: &Raster, stroke: &kritzel_core::Stroke) {
    let Some(point) = stroke.points.last() else {
        return;
    };
    let padding = stroke.width * 3.0 + 1.0;
    let contains = |live: &imp::Live| {
        let ((left, top), (width, height)) = live.raster.page_area();
        point.x - padding >= left
            && point.y - padding >= top
            && point.x + padding <= left + width
            && point.y + padding <= top + height
    };
    if let Some(live) = live.as_mut().filter(|live| contains(live)) {
        live.raster.draw_stroke_end(stroke);
        live.texture = None;
        return;
    }
    // Around the whole stroke so far, with room to grow, within the page's
    // raster.
    let Some(around) = kritzel_ink::bounds([stroke]) else {
        return;
    };
    let ((page_left, page_top), (page_width, page_height)) = raster.page_area();
    let scale = raster.scale();
    let room = LIVE_ROOM / scale + padding;
    let left = (around.min_x - room).max(page_left);
    let top = (around.min_y - room).max(page_top);
    let right = (around.max_x + room).min(page_left + page_width);
    let bottom = (around.max_y + room).min(page_top + page_height);
    *live = Raster::see_through(
        ((right - left) * scale).ceil() as u32,
        ((bottom - top) * scale).ceil() as u32,
        scale,
        (left, top),
    )
    .map(|mut raster| {
        raster.draw_stroke(stroke);
        imp::Live {
            raster,
            texture: None,
        }
    });
}

/// Whether a stroke or text box on a shown layer above `layer` lies on the
/// page at `page`, so ink on `layer` goes below it.
fn covers(document: &kritzel_core::Document, page: usize, layer: usize) -> bool {
    let page = &document.pages()[page];
    let strokes = page.strokes.iter().map(|stroke| stroke.layer);
    strokes
        .chain(page.texts.iter().map(|text| text.layer))
        .any(|other| other > layer && document.layer_shown(other))
}

/// How tall the text box is laid out, in points.
fn text_height(text: &kritzel_core::TextBox) -> f32 {
    kritzel_text::box_height(&text.markdown, text.width, text.size)
}

/// The rectangle the text box covers, in points on the page.
/// The point `distance` beyond `to`, on the line from `from` through it.
fn away_from(from: (f64, f64), to: (f64, f64), distance: f64) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy).max(1e-6);
    (to.0 + dx / length * distance, to.1 + dy / length * distance)
}

/// The smallest upright rectangle around the picture as it is turned.
fn image_bounds(image: &kritzel_core::ImageBox) -> kritzel_ink::Bounds {
    kritzel_ink::content_bounds([], [image], []).expect("a picture has corners")
}

fn text_bounds(text: &kritzel_core::TextBox) -> kritzel_ink::Bounds {
    kritzel_ink::Bounds {
        min_x: text.x,
        min_y: text.y,
        max_x: text.x + text.width,
        max_y: text.y + text_height(text),
    }
}

/// Copies the raster into a texture GTK can show.
///
/// The canvas does this on every frame after a change, which may be too
/// slow for large windows. Measuring that is part of roadmap E2.4.
pub fn texture_from(raster: &Raster) -> gdk::Texture {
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

/// The current time in milliseconds since 1970-01-01 UTC, or zero if the
/// system clock is set before that.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::{Color, Document, Layer, PageSize, Stroke};

    fn upright_image() -> kritzel_core::ImageBox {
        kritzel_core::ImageBox {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
            angle: 0.0,
            skew: 0.0,
            png: vec![1].into(),
        }
    }

    fn edit(handle: imp::ImageHandle, start: (f32, f32)) -> imp::ImageEdit {
        imp::ImageEdit {
            index: 0,
            handle,
            before: upright_image(),
            now: upright_image(),
            start,
        }
    }

    #[test]
    fn a_picture_follows_the_pen_when_moved() {
        let mut edit = edit(imp::ImageHandle::Move, (10.0, 10.0));
        edit.follow((30.0, 5.0), false);
        assert_eq!((edit.now.x, edit.now.y), (20.0, -5.0));
    }

    #[test]
    fn a_picture_is_stretched_freely_from_its_upper_left_corner() {
        let mut edit = edit(imp::ImageHandle::Stretch, (100.0, 50.0));
        edit.follow((200.0, 80.0), false);
        let image = &edit.now;
        assert_eq!((image.x, image.y), (0.0, 0.0));
        assert_eq!((image.width, image.height), (200.0, 80.0));
    }

    #[test]
    fn a_turned_picture_is_stretched_along_its_own_sides() {
        // Turned a quarter: its own width runs down the page.
        let mut edit = edit(imp::ImageHandle::Stretch, (0.0, 0.0));
        edit.before.angle = std::f32::consts::FRAC_PI_2;
        let [corner, ..] = edit.before.corners();
        edit.follow((corner.0 - 30.0, corner.1 + 120.0), false);
        assert!((edit.now.width - 120.0).abs() < 1e-3);
        assert!((edit.now.height - 30.0).abs() < 1e-3);
        // The corner that was fixed is still where it was.
        let [moved, ..] = edit.now.corners();
        assert!((moved.0 - corner.0).abs() < 1e-3 && (moved.1 - corner.1).abs() < 1e-3);
    }

    #[test]
    fn shift_keeps_the_proportions_of_a_stretched_picture() {
        let mut edit = edit(imp::ImageHandle::Stretch, (100.0, 50.0));
        // The pen lies far from the diagonal; the picture stays 2 : 1.
        edit.follow((300.0, 100.0), true);
        let image = &edit.now;
        assert!((image.width / image.height - 2.0).abs() < 1e-4);
        assert_eq!((image.x, image.y), (0.0, 0.0));
    }

    #[test]
    fn a_sheared_picture_keeps_its_upper_left_corner_when_stretched() {
        let mut edit = edit(imp::ImageHandle::Stretch, (0.0, 0.0));
        edit.before.skew = 0.5;
        edit.before.angle = 0.3;
        let [corner, ..] = edit.before.corners();
        edit.follow((corner.0 + 150.0, corner.1 + 90.0), false);
        let [moved, ..] = edit.now.corners();
        assert!((moved.0 - corner.0).abs() < 1e-3 && (moved.1 - corner.1).abs() < 1e-3);
        assert_eq!(edit.now.skew, 0.5);
    }

    #[test]
    fn the_shear_handle_slides_the_lower_side_sideways() {
        // The lower side's middle moves 25 points right: over half the
        // height of 50, that is a shear of 1.
        let mut edit = edit(imp::ImageHandle::Shear, (50.0, 50.0));
        edit.follow((75.0, 50.0), false);
        assert!((edit.now.skew - 1.0).abs() < 1e-6);
        let [_, _, bottom_right, bottom_left] = edit.now.corners();
        assert!((bottom_right.0 - 125.0).abs() < 1e-4 && (bottom_left.0 - 25.0).abs() < 1e-4);
    }

    #[test]
    fn a_picture_turns_about_its_middle_and_snaps_to_steps() {
        // From the right of the middle (50, 25) to below it: a quarter turn.
        let mut edit = edit(imp::ImageHandle::Turn, (100.0, 25.0));
        edit.follow((51.0, 75.0), false);
        assert!((edit.now.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        // 20 degrees is not near a step of 15 and stays as it is.
        edit.follow(
            (
                50.0 + 50.0 * 20f32.to_radians().cos(),
                25.0 + 50.0 * 20f32.to_radians().sin(),
            ),
            false,
        );
        assert!((edit.now.angle - 20f32.to_radians()).abs() < 1e-4);
    }

    #[test]
    fn a_huge_pdf_background_is_rendered_smaller_in_the_same_proportions() {
        assert_eq!(background_size(2380, 3368), (2380, 3368));
        let (width, height) = background_size(9520, 13472);
        assert!(u64::from(width) * u64::from(height) <= MAX_BACKGROUND_PIXELS);
        let ratio = f64::from(width) / f64::from(height);
        assert!((ratio - 9520.0 / 13472.0).abs() < 0.001);
    }

    fn dot(x: f32, y: f32) -> kritzel_core::StrokePoint {
        kritzel_core::StrokePoint {
            x,
            y,
            pressure: 1.0,
            time_ms: 0,
            tilt: None,
        }
    }

    #[test]
    fn the_stroke_being_written_is_drawn_on_a_small_raster_of_its_own() {
        // A page raster of 2000 × 2000 points; the stroke starts in the middle.
        let page = Raster::new(2000, 2000, 1.0).unwrap();
        let mut stroke = Stroke::new(4.0, Color::BLACK);
        stroke.push(dot(1000.0, 1000.0));
        let mut live = None;
        draw_live(&mut live, &page, &stroke);
        let first = live.as_ref().expect("a raster for the first point");
        let ((_, _), (width, height)) = first.raster.page_area();
        assert!(width < 1500.0 && height < 1500.0, "{width} × {height}");

        // A point within it only draws the new piece.
        stroke.push(dot(1050.0, 1000.0));
        draw_live(&mut live, &page, &stroke);
        let ((left, top), _) = live.as_ref().unwrap().raster.page_area();
        assert!(left < 1000.0 && top < 1000.0);

        // One far outside makes a larger raster that holds the whole stroke.
        stroke.push(dot(1700.0, 1000.0));
        draw_live(&mut live, &page, &stroke);
        let ((left, _), (width, _)) = live.as_ref().unwrap().raster.page_area();
        assert!(left <= 1000.0 && left + width >= 1700.0);
    }

    #[test]
    fn only_shown_content_above_covers_new_ink() {
        let mut document = Document::new(PageSize::A4);
        document.add_layer().unwrap();
        document.add_layer().unwrap();
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        stroke.layer = 1;
        document.add_stroke(0, stroke);

        assert!(covers(&document, 0, 0));
        assert!(!covers(&document, 0, 1));
        assert!(!covers(&document, 0, 2));
        let hidden = Layer {
            visible: false,
            ..Layer::default()
        };
        document.set_layer(1, hidden);
        assert!(!covers(&document, 0, 0));
    }
}
