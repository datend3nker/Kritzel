//! The notebook view: the pages of one document, one below the other, with
//! a header bar above them that holds the pen tools.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::gtk;
use adw::gtk::glib;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Document;

use crate::canvas::Canvas;
use crate::debug;
use crate::toolbar::{self, Pen};

/// Space around and between the pages, in logical pixels.
const PAGE_GAP: i32 = 24;

/// Smallest and largest zoom. The upper limit keeps memory in check: every
/// page holds a pixel buffer of its full size on screen (about 32 MB for A4
/// at zoom 2 on a HiDPI screen) until `render` gets a tile cache.
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

/// How much one step of the scroll wheel zooms with Ctrl held.
const ZOOM_STEP: f64 = 1.1;

/// What the notebook view and its pages share: the document, the pen
/// chosen in the tool bar and the zoom.
#[derive(Debug)]
pub struct Notebook {
    pub document: RefCell<Document>,
    pub pen: Cell<Pen>,
    /// Logical pixels per point on the page.
    pub zoom: Cell<f64>,
    /// Shows the latest pen sample, if the debug overlay is on.
    pub debug_overlay: Option<gtk::Label>,
}

/// Builds the view for `document`.
pub fn new(document: Document) -> adw::ToolbarView {
    let notebook = Rc::new(Notebook {
        document: RefCell::new(document),
        pen: Cell::new(Pen::DEFAULT),
        zoom: Cell::new(1.0),
        debug_overlay: debug::options().overlay.then(debug::new_overlay_label),
    });

    let pages = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(PAGE_GAP)
        .margin_top(PAGE_GAP)
        .margin_bottom(PAGE_GAP)
        .margin_start(PAGE_GAP)
        .margin_end(PAGE_GAP)
        .build();
    for index in 0..notebook.document.borrow().pages().len() {
        pages.append(&Canvas::new(notebook.clone(), index));
    }

    let add_page = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add Page"))
        .build();
    add_page.connect_clicked({
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |_| {
            let index = notebook.document.borrow_mut().add_page();
            pages.append(&Canvas::new(notebook.clone(), index));
        }
    });

    // The tools take the place of the title: one bar instead of two leaves
    // more room for the page. The title is still the window title.
    let header_bar = adw::HeaderBar::builder()
        .title_widget(&toolbar::new(&notebook))
        .build();
    header_bar.pack_start(&add_page);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&pages)
        .css_classes(["notebook-desk"])
        .build();
    add_zoom_controllers(&notebook, &pages, &scrolled);
    match &notebook.debug_overlay {
        Some(label) => {
            let overlay = gtk::Overlay::builder().child(&scrolled).build();
            overlay.add_overlay(label);
            view.set_content(Some(&overlay));
        }
        None => view.set_content(Some(&scrolled)),
    }
    view
}

/// Lets the user zoom: pinch with two fingers on a touch screen or touchpad,
/// or turn the scroll wheel while holding Ctrl.
fn add_zoom_controllers(notebook: &Rc<Notebook>, pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) {
    // A pinch scales relative to the zoom at its start.
    let zoom_at_start = Rc::new(Cell::new(1.0));
    let pinch = gtk::GestureZoom::new();
    pinch.connect_begin({
        let notebook = notebook.clone();
        let zoom_at_start = zoom_at_start.clone();
        move |gesture, _| {
            zoom_at_start.set(notebook.zoom.get());
            // Two fingers zoom, so they must not scroll at the same time.
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    pinch.connect_scale_changed({
        let notebook = notebook.clone();
        let pages = pages.clone();
        let scrolled = scrolled.clone();
        move |gesture, scale| {
            let center = gesture.bounding_box_center().unwrap_or_default();
            zoom_to(
                &notebook,
                &pages,
                &scrolled,
                zoom_at_start.get() * scale,
                center,
            );
        }
    });
    scrolled.add_controller(pinch);

    // The scroll event does not say where the pointer is, so it is tracked
    // separately to zoom around it.
    let pointer = Rc::new(Cell::new((0.0, 0.0)));
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion({
        let pointer = pointer.clone();
        move |_, x, y| pointer.set((x, y))
    });
    scrolled.add_controller(motion);

    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // Capture phase, so it runs before the scrolled window scrolls.
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    wheel.connect_scroll({
        let notebook = notebook.clone();
        let pages = pages.clone();
        let scrolled = scrolled.clone();
        move |controller, _, dy| {
            if !controller
                .current_event_state()
                .contains(gtk::gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let zoom = notebook.zoom.get() * ZOOM_STEP.powf(-dy);
            zoom_to(&notebook, &pages, &scrolled, zoom, pointer.get());
            glib::Propagation::Stop
        }
    });
    scrolled.add_controller(wheel);
}

/// Sets the zoom and scrolls so that the content under `anchor` (in
/// coordinates of the scrolled window) stays where it is.
fn zoom_to(
    notebook: &Notebook,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    zoom: f64,
    anchor: (f64, f64),
) {
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    let ratio = zoom / notebook.zoom.get();
    if ratio == 1.0 {
        return;
    }
    notebook.zoom.set(zoom);

    let mut page = pages.first_child();
    while let Some(widget) = page {
        widget.queue_resize();
        page = widget.next_sibling();
    }

    // The new scroll range is only known after the pages are laid out again,
    // which happens before idle callbacks run. The gaps between the pages do
    // not scale, so the anchor drifts slightly; good enough for now.
    let (anchor_x, anchor_y) = anchor;
    let hadjustment = scrolled.hadjustment();
    let vadjustment = scrolled.vadjustment();
    let x = (hadjustment.value() + anchor_x) * ratio - anchor_x;
    let y = (vadjustment.value() + anchor_y) * ratio - anchor_y;
    glib::idle_add_local_once(move || {
        hadjustment.set_value(x);
        vadjustment.set_value(y);
    });
}
