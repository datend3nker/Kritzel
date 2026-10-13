//! The notebook view: the pages of one document, one below the other, with
//! a header bar above them that holds the pen tools.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::gtk;
use adw::gtk::{gio, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Changed, Document};

use crate::canvas::Canvas;
use crate::debug;
use crate::sidebar;
use crate::toolbar::{self, Pen, Tool};

/// Space around and between the pages, in logical pixels.
const PAGE_GAP: i32 = 24;

/// Smallest and largest zoom. The upper limit keeps memory in check: every
/// page holds a pixel buffer of its full size on screen (about 32 MB for A4
/// at zoom 2 on a HiDPI screen) until `render` gets a tile cache.
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

/// How much one step of the scroll wheel zooms with Ctrl held.
const ZOOM_STEP: f64 = 1.1;

/// What the notebook view and its pages share: the document, the tool and
/// pen chosen in the tool bar, and the zoom.
pub struct Notebook {
    pub document: RefCell<Document>,
    pub tool: Cell<Tool>,
    pub pen: Cell<Pen>,
    /// Logical pixels per point on the page.
    pub zoom: Cell<f64>,
    /// Shows the latest pen sample, if the debug overlay is on.
    pub debug_overlay: Option<gtk::Label>,
    /// The actions `notebook.undo` and `notebook.redo`. They are only
    /// enabled while there is something to undo or redo.
    undo_action: gio::SimpleAction,
    redo_action: gio::SimpleAction,
    /// The action `notebook.delete-selection`, enabled while strokes are
    /// selected.
    delete_action: gio::SimpleAction,
    /// The page that holds the lasso selection. Only one page has a
    /// selection at a time.
    selection_owner: RefCell<Option<glib::WeakRef<Canvas>>>,
    /// Called after every change to the document, see `connect_changed`.
    listeners: RefCell<Vec<Listener>>,
}

/// A function called with every change to the document.
type Listener = Box<dyn Fn(Changed)>;

impl Notebook {
    /// Tells everyone interested that the document changed. Call after
    /// every change to the document.
    pub fn changed(&self, changed: Changed) {
        {
            let document = self.document.borrow();
            self.undo_action.set_enabled(document.can_undo());
            self.redo_action.set_enabled(document.can_redo());
        }
        for listener in self.listeners.borrow().iter() {
            listener(changed);
        }
    }

    /// Makes `canvas` the page with the selection, and clears the selection
    /// on the page that had it before.
    pub fn take_selection(&self, canvas: &Canvas) {
        let previous = self.selection_owner.replace(Some(canvas.downgrade()));
        if let Some(previous) = previous.and_then(|weak| weak.upgrade())
            && previous != *canvas
        {
            previous.clear_selection();
        }
    }

    /// Clears the selection, wherever it is.
    pub fn clear_selection(&self) {
        let owner = self
            .selection_owner
            .borrow()
            .as_ref()
            .and_then(|weak| weak.upgrade());
        if let Some(owner) = owner {
            owner.clear_selection();
        }
    }

    /// Enables deleting the selection while there is one.
    pub fn selection_changed(&self, has_selection: bool) {
        self.delete_action.set_enabled(has_selection);
    }

    /// Calls `listener` after every change to the document.
    ///
    /// The notebook keeps the listener as long as it lives, so a listener
    /// should hold widgets only weakly; holding a widget that holds the
    /// notebook would keep both alive forever.
    pub fn connect_changed(&self, listener: impl Fn(Changed) + 'static) {
        self.listeners.borrow_mut().push(Box::new(listener));
    }
}

/// Builds the view for `document`.
pub fn new(document: Document) -> adw::ToolbarView {
    let notebook = Rc::new(Notebook {
        document: RefCell::new(document),
        tool: Cell::new(Tool::Pen),
        pen: Cell::new(Pen::DEFAULT),
        zoom: Cell::new(1.0),
        debug_overlay: debug::options().overlay.then(debug::new_overlay_label),
        undo_action: gio::SimpleAction::new("undo", None),
        redo_action: gio::SimpleAction::new("redo", None),
        delete_action: gio::SimpleAction::new("delete-selection", None),
        selection_owner: RefCell::default(),
        listeners: RefCell::default(),
    });
    notebook.undo_action.set_enabled(false);
    notebook.redo_action.set_enabled(false);
    notebook.delete_action.set_enabled(false);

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
            notebook.changed(Changed::PageAdded(index));
        }
    });

    // The tools take the place of the title: one bar instead of two leaves
    // more room for the page. The title is still the window title.
    let header_bar = adw::HeaderBar::builder()
        .title_widget(&toolbar::new(&notebook))
        .build();
    header_bar.pack_start(&history_button(
        "edit-undo-symbolic",
        &gettext("Undo"),
        "notebook.undo",
    ));
    header_bar.pack_start(&history_button(
        "edit-redo-symbolic",
        &gettext("Redo"),
        "notebook.redo",
    ));
    header_bar.pack_end(&add_page);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    add_history_actions(&notebook, &pages, &view);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&pages)
        .css_classes(["notebook-desk"])
        .build();
    add_zoom_controllers(&notebook, &pages, &scrolled);
    let content = gtk::Overlay::builder().child(&scrolled).build();
    content.add_overlay(&selection_bar(&notebook));
    if let Some(label) = &notebook.debug_overlay {
        content.add_overlay(label);
    }

    let page_list = sidebar::new(&notebook, {
        let pages = pages.clone();
        move |index| scroll_to_page(&pages, &scrolled, index)
    });
    let split_view = adw::OverlaySplitView::builder()
        .sidebar(&page_list)
        .content(&content)
        .show_sidebar(false)
        .build();
    let show_pages = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text(gettext("Show Pages"))
        .build();
    show_pages.update_property(&[gtk::accessible::Property::Label(&gettext("Show Pages"))]);
    show_pages
        .bind_property("active", &split_view, "show-sidebar")
        .bidirectional()
        .build();
    header_bar.pack_start(&show_pages);

    view.set_content(Some(&split_view));
    view
}

/// A floating button at the bottom of the pages that deletes the selection.
/// It slides in while strokes are selected; on a tablet there may be no
/// Delete key.
fn selection_bar(notebook: &Notebook) -> gtk::Revealer {
    let delete = gtk::Button::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("user-trash-symbolic")
                .label(gettext("Delete"))
                .build(),
        )
        .action_name("notebook.delete-selection")
        .css_classes(["pill", "osd"])
        .build();
    let revealer = gtk::Revealer::builder()
        .child(&delete)
        .transition_type(gtk::RevealerTransitionType::SlideUp)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::End)
        .margin_bottom(24)
        .reveal_child(false)
        .build();
    let weak_revealer = revealer.downgrade();
    notebook
        .delete_action
        .connect_enabled_notify(move |action| {
            if let Some(revealer) = weak_revealer.upgrade() {
                revealer.set_reveal_child(action.is_enabled());
            }
        });
    revealer
}

/// A header bar button that triggers `action`.
fn history_button(icon_name: &str, label: &str, action: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon_name)
        .tooltip_text(label)
        .action_name(action)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Connects the undo and redo actions to the document and the pages, and
/// adds their keyboard shortcuts to `view`.
fn add_history_actions(notebook: &Rc<Notebook>, pages: &gtk::Box, view: &adw::ToolbarView) {
    notebook.delete_action.connect_activate({
        let notebook = notebook.clone();
        move |_, _| {
            let owner = notebook
                .selection_owner
                .borrow()
                .as_ref()
                .and_then(|weak| weak.upgrade());
            if let Some(owner) = owner {
                owner.delete_selection();
            }
        }
    });
    notebook.undo_action.connect_activate({
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |_, _| {
            // The selection would point at the wrong strokes afterwards.
            notebook.clear_selection();
            let changed = notebook.document.borrow_mut().undo();
            show_change(&notebook, &pages, changed);
        }
    });
    notebook.redo_action.connect_activate({
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |_, _| {
            notebook.clear_selection();
            let changed = notebook.document.borrow_mut().redo();
            show_change(&notebook, &pages, changed);
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&notebook.undo_action);
    actions.add_action(&notebook.redo_action);
    actions.add_action(&notebook.delete_action);
    view.insert_action_group("notebook", Some(&actions));

    // Global scope: the shortcuts work wherever the focus is in the window,
    // as long as the notebook is shown.
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.set_scope(gtk::ShortcutScope::Global);
    for (trigger, action) in [
        ("<Control>z", "notebook.undo"),
        ("<Control><Shift>z", "notebook.redo"),
        ("<Control>y", "notebook.redo"),
        ("Delete", "notebook.delete-selection"),
        ("BackSpace", "notebook.delete-selection"),
    ] {
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(trigger),
            Some(gtk::NamedAction::new(action)),
        ));
    }
    view.add_controller(shortcuts);
}

/// Updates the pages after undo or redo changed the document.
fn show_change(notebook: &Rc<Notebook>, pages: &gtk::Box, changed: Option<Changed>) {
    let Some(changed) = changed else {
        return;
    };
    match changed {
        Changed::Page(index) => {
            if let Some(canvas) = canvas_at(pages, index) {
                canvas.redraw();
            }
        }
        Changed::PageAdded(index) => pages.append(&Canvas::new(notebook.clone(), index)),
        // Only the last page can be added or removed.
        Changed::PageRemoved(_) => {
            if let Some(last) = pages.last_child() {
                pages.remove(&last);
            }
        }
    }
    notebook.changed(changed);
}

/// Scrolls so that the page at `index` starts at the top, with the gap
/// above it still visible.
fn scroll_to_page(pages: &gtk::Box, scrolled: &gtk::ScrolledWindow, index: usize) {
    let Some(canvas) = canvas_at(pages, index) else {
        return;
    };
    // Page positions are relative to the box of pages, which starts below a
    // gap; so the page's top, measured in the box, leaves that gap above it.
    if let Some(bounds) = canvas.compute_bounds(pages) {
        scrolled.vadjustment().set_value(f64::from(bounds.y()));
    }
}

/// The canvas of the page at `index`.
fn canvas_at(pages: &gtk::Box, index: usize) -> Option<Canvas> {
    let mut child = pages.first_child();
    for _ in 0..index {
        child = child?.next_sibling();
    }
    child?.downcast().ok()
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
