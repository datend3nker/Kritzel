//! The notebook view: the pages of one document, one below the other, with
//! a header bar above them and the pen tools in a bar floating over them.
//!
//! A notebook is a file in the library and is saved automatically. Every
//! change goes to the notebook's journal at once (ADR 0012). The whole file
//! is written in the background now and then (see `saving`), and when the
//! user leaves the notebook or the window closes. There is no save button.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::gtk;
use adw::gtk::{gio, glib};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Background, Changed, Document};

use crate::canvas::Canvas;
use crate::debug;
use crate::endless;
use crate::layers;
use crate::saving::{Snapshot, Written};
use crate::sidebar;
use crate::toolbar::{self, Pen, Tool};

/// Space around and between the pages, in logical pixels.
const PAGE_GAP: i32 = 24;

/// Width of the preview stored in the notebook file, in pixels. Twice the
/// size shown in the library, so it stays sharp on HiDPI screens.
pub const FILE_PREVIEW_WIDTH: u32 = 2 * crate::library::PREVIEW_WIDTH as u32;

/// How long after a change the whole notebook is saved. The journal holds
/// the changes until then; changes in between are saved together.
const SAVE_DELAY: Duration = Duration::from_secs(30);

/// How long after a change the notebook is saved when the journal cannot
/// be written, so changes are on disk soon anyway.
const SAVE_DELAY_WITHOUT_JOURNAL: Duration = Duration::from_secs(1);

thread_local! {
    /// Every open notebook, to save them all when the window closes.
    static OPEN_NOTEBOOKS: RefCell<Vec<Weak<Notebook>>> = RefCell::default();
}

/// Whether the notebook at `path` is open in a view.
pub fn is_open(path: &std::path::Path) -> bool {
    OPEN_NOTEBOOKS.with_borrow(|open| {
        open.iter()
            .filter_map(Weak::upgrade)
            .any(|notebook| notebook.path == path)
    })
}

/// Scrolls a notebook's view to the page at an index.
type ShowPage = Box<dyn Fn(usize)>;

/// Makes the open notebooks follow the setting whether fingers write.
pub fn apply_finger_setting() {
    let open = OPEN_NOTEBOOKS.with_borrow(|open| open.clone());
    for notebook in open.iter().filter_map(Weak::upgrade) {
        notebook.apply_finger_setting();
    }
}

/// The path of the open notebook that has a page with `id`, if any. Pages
/// added since the last save count, so a fresh link works.
pub fn open_notebook_with_page(id: u64) -> Option<PathBuf> {
    OPEN_NOTEBOOKS.with_borrow(|open| {
        open.iter().filter_map(Weak::upgrade).find_map(|notebook| {
            let found = notebook.document.borrow().page_by_id(id).is_some();
            found.then(|| notebook.path.clone())
        })
    })
}

/// Scrolls the open notebook at `path` to its page with `id`. Returns
/// whether it is open and has the page.
pub fn show_page(path: &std::path::Path, id: u64) -> bool {
    let notebook = OPEN_NOTEBOOKS.with_borrow(|open| {
        open.iter()
            .filter_map(Weak::upgrade)
            .find(|notebook| notebook.path == path)
    });
    let Some(notebook) = notebook else {
        return false;
    };
    let Some(index) = notebook.document.borrow().page_by_id(id) else {
        return false;
    };
    if let Some(scroll) = &*notebook.show_page.borrow() {
        scroll(index);
    }
    true
}

/// Saves the notebook at `path` now, if it is open and has unsaved
/// changes.
pub fn save_open(path: &std::path::Path) {
    let notebook = OPEN_NOTEBOOKS.with_borrow(|open| {
        open.iter()
            .filter_map(Weak::upgrade)
            .find(|notebook| notebook.path == path)
    });
    if let Some(notebook) = notebook {
        notebook.save_now();
    }
}

/// Saves the notebook at `path` and no longer counts it as open, so it can
/// be opened again. Called when its page leaves the navigation. The view
/// itself may live on: its widgets and actions hold the notebook, so
/// waiting for the last reference to go would never happen.
pub fn close(path: &std::path::Path) {
    let closed: Vec<Rc<Notebook>> = OPEN_NOTEBOOKS.with_borrow_mut(|open| {
        let (closed, rest) = open
            .drain(..)
            .partition(|notebook| notebook.upgrade().is_some_and(|n| n.path == path));
        *open = rest;
        closed.iter().filter_map(Weak::upgrade).collect()
    });
    for notebook in closed {
        notebook.save_now();
    }
}

/// Saves every open notebook that has unsaved changes. Called when the
/// window closes.
pub fn save_all() {
    let open: Vec<Rc<Notebook>> =
        OPEN_NOTEBOOKS.with_borrow(|open| open.iter().filter_map(Weak::upgrade).collect());
    for notebook in open {
        notebook.save_now();
    }
}

/// Smallest and largest zoom. Ink is drawn only for the part of a page in
/// view. A PDF background is rendered for the whole page, but at most at
/// `canvas::MAX_BACKGROUND_PIXELS`, so it gets blurry when zoomed in far
/// while the ink stays sharp.
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 8.0;

/// How long after the last zoom step the pages are drawn sharp again.
const ZOOM_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// How much one step of the scroll wheel zooms with Ctrl held.
const ZOOM_STEP: f64 = 1.1;

/// What the notebook view and its pages share: the document, the tool and
/// pen chosen in the tool bar, and the zoom.
pub struct Notebook {
    pub document: RefCell<Document>,
    pub tool: Cell<Tool>,
    /// What the shape tool draws.
    pub shape: Cell<kritzel_core::ShapeKind>,
    pub pen: Cell<Pen>,
    /// What the highlighter draws with.
    pub highlighter: Cell<Pen>,
    /// What the fountain pen draws with: its color, and the width of its
    /// nib.
    pub fountain: Cell<Pen>,
    /// The layer new strokes and text boxes go on. Kept on a shown layer
    /// whenever there is one, so new ink does not vanish.
    pub layer: Cell<usize>,
    /// The text size new text boxes get: the one chosen last.
    pub text_size: Cell<f32>,
    /// Logical pixels per point on the page.
    pub zoom: Cell<f64>,
    /// Whether the zoom changed a moment ago and may change again. The
    /// pages then show their old picture, stretched, instead of drawing
    /// everything anew for every step; see `ZOOM_SETTLE`.
    pub zooming: Cell<bool>,
    /// Ends `zooming` after the last step.
    zoom_settle: RefCell<Option<glib::SourceId>>,
    /// Shows the latest pen sample, if the debug overlay is on.
    pub debug_overlay: Option<gtk::Label>,
    /// Measures how long new ink takes to show, if that debug tool is on.
    pub latency: Option<Rc<debug::LatencyMeter>>,
    /// The actions `notebook.undo` and `notebook.redo`. They are only
    /// enabled while there is something to undo or redo.
    undo_action: gio::SimpleAction,
    redo_action: gio::SimpleAction,
    /// The action `notebook.delete-selection`, enabled while something is
    /// selected.
    delete_action: gio::SimpleAction,
    /// The action `notebook.delete-page`, enabled while there is more than
    /// one page.
    delete_page_action: gio::SimpleAction,
    /// The page that holds the lasso selection. Only one page has a
    /// selection at a time.
    selection_owner: RefCell<Option<glib::WeakRef<Canvas>>>,
    /// Called after every change to the document, see `connect_changed`.
    listeners: RefCell<Vec<Listener>>,
    /// The attached PDF files of the document, read once when the notebook
    /// opens; `None` for a file that could not be read.
    pdfs: Vec<Option<kritzel_pdf::PdfFile>>,
    /// The latest backgrounds `draw_preview` rendered, the newest last, at
    /// most `CACHED_BACKGROUNDS`.
    backgrounds: RefCell<Vec<(PreviewBackground, Option<kritzel_pdf::Image>)>>,
    /// The notebook's file.
    path: PathBuf,
    /// Whether there are changes that are not saved yet.
    unsaved: Cell<bool>,
    /// The pending delayed save, if one is scheduled.
    save_timer: RefCell<Option<glib::SourceId>>,
    /// Generation of the latest snapshot taken for saving, see `saving`.
    /// The journal continues it.
    save_version: Cell<u64>,
    /// The journal of steps since the latest snapshot. Started at the
    /// first change after it.
    journal: RefCell<Option<kritzel_io::journal::Journal>>,
    /// Whether writing the journal failed; then the notebook is saved
    /// sooner instead.
    journal_failed: Cell<bool>,
    /// The version last written to the file, shared with save threads.
    written: Written,
    /// Whether a save is running in the background.
    saving_in_background: Cell<bool>,
    /// Where to tell the user that saving failed. Weak, because the window
    /// holds the pages, which hold the notebook.
    pub(crate) toasts: glib::WeakRef<adw::ToastOverlay>,
    /// Scrolls the pages, see `apply_finger_setting`.
    scrolled: glib::WeakRef<gtk::ScrolledWindow>,
    /// Scrolls to the page at an index; set once the view exists. Weak
    /// parts, so the notebook and its view do not hold each other.
    show_page: RefCell<Option<ShowPage>>,
    /// The notebook itself, for the delayed save.
    weak_self: Weak<Notebook>,
}

/// A PDF page as a preview's background, and its size in pixels.
type PreviewBackground = (Background, (u32, u32));

/// How many PDF backgrounds `Notebook::draw_preview` keeps.
const CACHED_BACKGROUNDS: usize = 4;

/// A function called with every change to the document.
type Listener = Box<dyn Fn(Changed)>;

impl Drop for Notebook {
    /// Saves what is left when the view goes away, as a last resort; the
    /// app saves earlier when the user leaves a notebook.
    fn drop(&mut self) {
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        if (self.unsaved.get() || self.saving_in_background.get())
            && let Err(error) = self.snapshot().write()
        {
            glib::g_warning!("kritzel", "Could not save {}: {error}", self.path.display());
        }
    }
}

impl Notebook {
    /// While fingers write, one finger must not scroll: the scrolled window
    /// would take the touch from the page as soon as the finger moves up or
    /// down, which ends the stroke and keeps two fingers from zooming.
    fn apply_finger_setting(&self) {
        if let Some(scrolled) = self.scrolled.upgrade() {
            scrolled.set_kinetic_scrolling(!crate::settings::get().fingers_write);
        }
    }

    /// Tells everyone interested that the document changed. Call after
    /// every change to the document.
    pub fn changed(&self, changed: Changed) {
        {
            let document = self.document.borrow();
            if let Some(layer) = layer_after(&document, self.layer.get(), changed) {
                self.layer.set(layer);
            }
            self.undo_action.set_enabled(document.can_undo());
            self.redo_action.set_enabled(document.can_redo());
            self.delete_page_action
                .set_enabled(document.pages().len() > 1);
        }
        for listener in self.listeners.borrow().iter() {
            listener(changed);
        }
        self.unsaved.set(true);
        self.write_journal();
        self.schedule_save();
    }

    /// Appends the steps since the last call to the journal.
    fn write_journal(&self) {
        let steps = self.document.borrow_mut().take_steps();
        if steps.is_empty() || self.journal_failed.get() {
            return;
        }
        let mut journal = self.journal.borrow_mut();
        let result = match &mut *journal {
            Some(journal) => journal.append(&steps),
            None => kritzel_io::journal::Journal::create(&self.path, self.save_version.get())
                .and_then(|created| journal.insert(created).append(&steps)),
        };
        if let Err(error) = result {
            glib::g_warning!(
                "kritzel",
                "Could not write the journal of {}, saving more often instead: {error}",
                self.path.display()
            );
            self.journal_failed.set(true);
            *journal = None;
        }
    }

    /// The attached PDF at `index`, if it could be read.
    pub fn pdf(&self, index: usize) -> Option<&kritzel_pdf::PdfFile> {
        self.pdfs.get(index)?.as_ref()
    }

    /// The attached PDFs, as for `draw_page`.
    pub fn pdfs(&self) -> &[Option<kritzel_pdf::PdfFile>] {
        &self.pdfs
    }

    /// The page at `index` drawn `width` pixels wide, like `draw_page`.
    /// Keeps the latest PDF backgrounds: each stroke draws the preview of
    /// its page again, and rendering the PDF page each time would slow
    /// down writing.
    pub fn draw_preview(&self, index: usize, width: u32) -> Option<kritzel_render::Raster> {
        let document = self.document.borrow();
        draw_page_on(&document, index, width, |background, size| {
            let key = (background, size);
            let cached = self
                .backgrounds
                .borrow()
                .iter()
                .find(|(cached, _)| *cached == key)
                .map(|(_, image)| image.clone());
            if let Some(image) = cached {
                return image;
            }
            let image = self
                .pdf(background.pdf)?
                .render_page(background.page, size.0, size.1);
            let mut backgrounds = self.backgrounds.borrow_mut();
            if backgrounds.len() >= CACHED_BACKGROUNDS {
                backgrounds.remove(0);
            }
            backgrounds.push((key, image.clone()));
            image
        })
    }

    /// Saves in the background after `SAVE_DELAY`, unless a save is
    /// already scheduled.
    fn schedule_save(&self) {
        if self.save_timer.borrow().is_some() {
            return;
        }
        let delay = if self.journal_failed.get() {
            SAVE_DELAY_WITHOUT_JOURNAL
        } else {
            SAVE_DELAY
        };
        let weak = self.weak_self.clone();
        let timer = glib::timeout_add_local_once(delay, move || {
            if let Some(notebook) = weak.upgrade() {
                // The timer has fired and is gone; forget its ID before
                // saving, so saving does not try to cancel it.
                notebook.save_timer.take();
                notebook.save_in_background();
            }
        });
        self.save_timer.replace(Some(timer));
    }

    /// The current state for saving, as the next generation. The journal
    /// so far ends here; the next change starts one for the new generation.
    fn snapshot(&self) -> Snapshot {
        self.write_journal();
        self.journal.replace(None);
        let version = self.save_version.get() + 1;
        self.save_version.set(version);
        Snapshot::new(
            &self.document.borrow(),
            self.draw_preview(0, FILE_PREVIEW_WIDTH),
            self.path.clone(),
            version,
            self.written.clone(),
        )
    }

    /// Writes unsaved changes on another thread, so writing on the pages
    /// goes on meanwhile. One save runs at a time; changes made during it
    /// are saved by the next one.
    fn save_in_background(&self) {
        if !self.unsaved.get() {
            return;
        }
        if self.saving_in_background.get() {
            self.schedule_save();
            return;
        }
        let snapshot = self.snapshot();
        self.unsaved.set(false);
        self.saving_in_background.set(true);
        let weak = self.weak_self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || snapshot.write())
                .await
                .unwrap_or_else(|_| Err(std::io::Error::other("the save thread panicked")));
            let Some(notebook) = weak.upgrade() else {
                return;
            };
            notebook.saving_in_background.set(false);
            if let Err(error) = result {
                notebook.save_failed(&error);
            }
        });
    }

    /// Saves the notebook now if it has unsaved changes, and waits until
    /// it is written. For leaving the notebook and closing the window.
    pub fn save_now(&self) {
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        // A save still running in the background may not finish before
        // the app quits, so its state is written again here. The versions
        // make sure the background save cannot overwrite it afterwards.
        if !self.unsaved.get() && !self.saving_in_background.get() {
            return;
        }
        self.unsaved.set(false);
        if let Err(error) = self.snapshot().write() {
            self.save_failed(&error);
        }
    }

    /// Shows `message` to the user for a moment.
    /// The page whose selection is the one that counts, if any.
    pub(crate) fn selection_canvas(&self) -> Option<Canvas> {
        self.selection_owner
            .borrow()
            .as_ref()
            .and_then(|weak| weak.upgrade())
    }

    pub fn toast(&self, message: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            toasts.add_toast(adw::Toast::new(message));
        }
    }

    /// Tells the user that saving failed, and keeps the changes marked as
    /// unsaved so the next change tries again.
    fn save_failed(&self, error: &std::io::Error) {
        glib::g_warning!("kritzel", "Could not save {}: {error}", self.path.display());
        self.unsaved.set(true);
        // Translators: {name} is the name of a notebook.
        let message = gettext("Could not save “{name}”").replace("{name}", &file_title(&self.path));
        self.toast(&message);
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

    /// Whether something on the layer with this index lies on the layer
    /// new ink goes on, while it is shown. Only such strokes and text boxes
    /// can be erased or selected, so the eraser and the lasso never touch
    /// other layers.
    pub fn on_current_layer(&self, document: &Document) -> impl Fn(usize) -> bool {
        let current = self.layer.get();
        let shown = document.layer_shown(current);
        move |layer| shown && layer == current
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

/// Saves `document` to `path`, with a preview of its first page for the
/// library, and waits until it is written. `pdfs` are the document's
/// attached PDFs, as read by the notebook, for a first page with a PDF
/// background.
pub fn save_with_preview(
    document: &Document,
    pdfs: &[Option<kritzel_pdf::PdfFile>],
    path: &std::path::Path,
) -> std::io::Result<()> {
    // A new file: its first generation.
    let preview = draw_page(document, pdfs, 0, FILE_PREVIEW_WIDTH);
    Snapshot::new(document, preview, path.to_path_buf(), 1, Written::default()).write()
}

/// The page at `index` drawn `width` pixels wide, including its PDF
/// background, for previews.
pub fn draw_page(
    document: &Document,
    pdfs: &[Option<kritzel_pdf::PdfFile>],
    index: usize,
    width: u32,
) -> Option<kritzel_render::Raster> {
    draw_page_on(document, index, width, |background, size| {
        let pdf = pdfs.get(background.pdf)?.as_ref()?;
        pdf.render_page(background.page, size.0, size.1)
    })
}

/// Like `draw_page`, with the PDF background from `background`, given the
/// page it shows and its size in pixels.
fn draw_page_on(
    document: &Document,
    index: usize,
    width: u32,
    background: impl FnOnce(Background, (u32, u32)) -> Option<kritzel_pdf::Image>,
) -> Option<kritzel_render::Raster> {
    let page = document.pages().get(index)?;
    let background = page
        .background
        .and_then(|shown| background(shown, (width, kritzel_render::height_for(page.size, width))));
    kritzel_render::Raster::for_page(
        page,
        document.layers(),
        width,
        background
            .as_ref()
            .map(|image| (image.pixels.as_slice(), image.width, image.height)),
    )
}

/// The layer new ink goes on after `changed`, if the layers changed: the
/// same one as `layer` before, which may have moved, or another one if it
/// was removed or hidden.
fn layer_after(document: &Document, layer: usize, changed: Changed) -> Option<usize> {
    let moved = match changed {
        Changed::LayerAdded(index) if index <= layer => layer + 1,
        Changed::LayerRemoved(index) if index < layer => layer - 1,
        Changed::LayersSwapped(lower) if layer == lower => lower + 1,
        Changed::LayersSwapped(lower) if layer == lower + 1 => lower,
        Changed::Layers
        | Changed::LayerAdded(_)
        | Changed::LayerRemoved(_)
        | Changed::LayersSwapped(_) => layer,
        Changed::Page(_) | Changed::PageAdded(_) | Changed::PageRemoved(_) => return None,
    };
    Some(fitting_layer(document, moved))
}

/// `layer` if it is a shown layer of `document`; else the topmost shown
/// layer, or, with every layer hidden, the topmost one.
pub fn fitting_layer(document: &Document, layer: usize) -> usize {
    let layers = document.layers();
    if layer < layers.len() && layers[layer].visible {
        return layer;
    }
    layers
        .iter()
        .rposition(|layer| layer.visible)
        .unwrap_or(layers.len() - 1)
}

/// The name of a notebook as shown to the user: its file name without the
/// extension.
pub fn file_title(path: &std::path::Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Reads the PDFs attached to `document`, saved at `path`. One that cannot
/// be read is `None`. Slow for large PDFs, so call it off the interface.
pub fn open_pdfs(document: &Document, path: &std::path::Path) -> Vec<Option<kritzel_pdf::PdfFile>> {
    document
        .pdfs()
        .iter()
        .map(|bytes| {
            kritzel_pdf::PdfFile::open(bytes)
                .inspect_err(|error| {
                    glib::g_warning!(
                        "kritzel",
                        "Could not read a PDF in {}: {error:?}",
                        path.display()
                    );
                })
                .ok()
        })
        .collect()
}

/// Builds the view for `document`, which is saved to `path` and is at
/// `generation` (see `kritzel_io::journal`). `recovered` says the document
/// holds changes from a journal that are not in the file yet. Problems with
/// saving are shown in `toasts`.
pub fn new(
    mut document: Document,
    pdfs: Vec<Option<kritzel_pdf::PdfFile>>,
    path: PathBuf,
    generation: u64,
    recovered: bool,
    toasts: &adw::ToastOverlay,
) -> adw::ToolbarView {
    document.record_steps();
    // New ink goes on the topmost shown layer.
    let layer = fitting_layer(&document, usize::MAX);
    let notebook = Rc::new_cyclic(|weak_self| Notebook {
        document: RefCell::new(document),
        tool: Cell::new(Tool::Pen),
        shape: Cell::new(kritzel_core::ShapeKind::Line),
        pen: Cell::new(Pen::from(crate::settings::get().pen)),
        highlighter: Cell::new(Pen::from(crate::settings::get().highlighter)),
        fountain: Cell::new(Pen::from(crate::settings::get().fountain)),
        layer: Cell::new(layer),
        text_size: Cell::new(kritzel_core::TextBox::DEFAULT_SIZE),
        zoom: Cell::new(1.0),
        zooming: Cell::new(false),
        zoom_settle: RefCell::default(),
        debug_overlay: debug::options().overlay.then(debug::new_overlay_label),
        latency: debug::options().latency.then(debug::LatencyMeter::new),
        undo_action: gio::SimpleAction::new("undo", None),
        redo_action: gio::SimpleAction::new("redo", None),
        delete_action: gio::SimpleAction::new("delete-selection", None),
        delete_page_action: gio::SimpleAction::new("delete-page", None),
        selection_owner: RefCell::default(),
        listeners: RefCell::default(),
        pdfs,
        backgrounds: RefCell::default(),
        path,
        unsaved: Cell::new(recovered),
        save_timer: RefCell::default(),
        save_version: Cell::new(generation),
        journal: RefCell::default(),
        journal_failed: Cell::new(false),
        written: Written::default(),
        saving_in_background: Cell::new(false),
        toasts: toasts.downgrade(),
        scrolled: glib::WeakRef::new(),
        show_page: RefCell::default(),
        weak_self: weak_self.clone(),
    });
    OPEN_NOTEBOOKS.with_borrow_mut(|open| {
        open.retain(|notebook| notebook.strong_count() > 0);
        open.push(Rc::downgrade(&notebook));
    });
    notebook.undo_action.set_enabled(false);
    notebook.redo_action.set_enabled(false);
    notebook.delete_action.set_enabled(false);
    notebook
        .delete_page_action
        .set_enabled(notebook.document.borrow().pages().len() > 1);

    let pages = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(PAGE_GAP)
        .margin_top(PAGE_GAP)
        // The end of the last page can be scrolled out from under the tools.
        .margin_bottom(PAGE_GAP + toolbar::BAR_ROOM)
        .margin_start(PAGE_GAP)
        .margin_end(PAGE_GAP)
        .build();
    for index in 0..notebook.document.borrow().pages().len() {
        pages.append(&Canvas::new(notebook.clone(), index));
    }

    // The menu behind the button saves pages as templates and adds pages
    // from them; `page_tools` fills it.
    let templates_menu = gio::Menu::new();
    let add_page = adw::SplitButton::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add Page"))
        .menu_model(&templates_menu)
        .build();
    add_page.connect_clicked({
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |_| {
            let index = notebook.document.borrow_mut().add_page();
            show_change(&notebook, &pages, Some(Changed::PageAdded(index)));
        }
    });

    // Shows the title of the navigation page, the notebook's name.
    let header_bar = adw::HeaderBar::new();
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
    let main_menu = gio::Menu::new();
    main_menu.append(
        Some(&gettext("Export as PDF…")),
        Some("notebook.export-pdf"),
    );
    main_menu.append(
        Some(&gettext("Export as Rnote File…")),
        Some("notebook.export-rnote"),
    );
    main_menu.append(
        Some(&gettext("Insert Image…")),
        Some("notebook.insert-image"),
    );
    main_menu.append(
        Some(&gettext("Bookmark Page")),
        Some("notebook.bookmark-page"),
    );
    main_menu.append(
        Some(&gettext("Tags of This Page…")),
        Some("notebook.page-tags"),
    );
    main_menu.append(
        Some(&gettext("Copy Link to This Page")),
        Some("notebook.copy-page-link"),
    );
    main_menu.append(
        Some(&gettext("Find Pages by Tag…")),
        Some("notebook.find-pages"),
    );
    main_menu.append(Some(&gettext("Delete Page")), Some("notebook.delete-page"));
    main_menu.append_section(None, &crate::app_menu_section());
    header_bar.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(gettext("Main Menu"))
            .menu_model(&main_menu)
            .primary(true)
            .build(),
    );
    header_bar.pack_end(&add_page);
    header_bar.pack_end(&layers::button(&notebook, {
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |changed| show_change(&notebook, &pages, Some(changed))
    }));

    // The header bar has the color of the desk, so the two look like one
    // surface without a bar on top.
    let view = adw::ToolbarView::builder()
        .css_classes(["notebook-desk"])
        .build();
    view.add_top_bar(&header_bar);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&pages)
        .css_classes(["notebook-desk"])
        .build();
    add_actions(&notebook, &pages, &scrolled, &view, &templates_menu);
    add_zoom_controllers(&notebook, &pages, &scrolled);
    notebook.scrolled.set(Some(&scrolled));
    notebook.apply_finger_setting();
    // Endless pages keep room to scroll on in every direction. Fitting
    // them may change their size, so it waits until GTK is done laying
    // out, as scrolling also happens while it lays out.
    let fit_endless_soon = {
        let pages = pages.downgrade();
        let notebook = Rc::downgrade(&notebook);
        let scrolled = scrolled.downgrade();
        move || {
            let (pages, notebook, scrolled) = (pages.clone(), notebook.clone(), scrolled.clone());
            glib::idle_add_local_once(move || {
                if let (Some(pages), Some(notebook), Some(scrolled)) =
                    (pages.upgrade(), notebook.upgrade(), scrolled.upgrade())
                {
                    endless::fit(&notebook, &pages, &scrolled);
                }
            });
        }
    };
    // Pages with a PDF background render it when they come into view.
    // Zoomed in, pages also scroll sideways.
    for adjustment in [scrolled.vadjustment(), scrolled.hadjustment()] {
        adjustment.connect_value_changed({
            let pages = pages.clone();
            let fit_endless_soon = fit_endless_soon.clone();
            move |_| {
                fit_endless_soon();
                update_pages_in_view(&pages);
            }
        });
        // The window got larger or smaller.
        adjustment.connect_page_size_notify({
            let fit_endless_soon = fit_endless_soon.clone();
            move |_| fit_endless_soon()
        });
    }
    // Content was written or erased.
    notebook.connect_changed(move |_| fit_endless_soon());
    let content = gtk::Overlay::builder().child(&scrolled).build();
    content.add_overlay(&toolbar::new(&notebook));
    content.add_overlay(&selection_bar(&notebook));
    if let Some(label) = &notebook.debug_overlay {
        content.add_overlay(label);
    }
    if let Some(latency) = &notebook.latency {
        content.add_overlay(latency.label());
        latency.attach(&content);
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
        // Above the tools, not over them.
        .margin_bottom(toolbar::BAR_ROOM + 12)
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

/// Connects the notebook's actions (undo, redo, delete, export) to the
/// document and the pages, and adds their keyboard shortcuts to `view`.
fn add_actions(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    view: &adw::ToolbarView,
    templates_menu: &gio::Menu,
) {
    notebook.delete_page_action.connect_activate({
        let notebook = notebook.clone();
        let pages = pages.clone();
        let scrolled = scrolled.clone();
        move |_, _| {
            let index = current_page(&pages, &scrolled);
            // The selection would point at strokes of another page after.
            notebook.clear_selection();
            if notebook.document.borrow_mut().remove_page(index) {
                show_change(&notebook, &pages, Some(Changed::PageRemoved(index)));
                offer_undo(&notebook, &gettext("Page deleted"));
            }
        }
    });
    let bookmark = gio::SimpleAction::new("bookmark-page", None);
    bookmark.connect_activate({
        let notebook = notebook.clone();
        let pages = pages.clone();
        let scrolled = scrolled.clone();
        move |_, _| {
            let index = current_page(&pages, &scrolled);
            let bookmarked = !notebook.document.borrow().pages()[index].bookmarked;
            notebook
                .document
                .borrow_mut()
                .set_bookmark(index, bookmarked);
            notebook.changed(Changed::Page(index));
            let number = (index + 1).to_string();
            let message = if bookmarked {
                // Translators: {number} is a page number.
                gettext("Page {number} bookmarked")
            } else {
                // Translators: {number} is a page number.
                gettext("Bookmark of page {number} removed")
            };
            offer_undo(&notebook, &message.replace("{number}", &number));
        }
    });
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
    actions.add_action(&notebook.delete_page_action);
    actions.add_action(&bookmark);
    crate::page_tools::install(notebook, pages, scrolled, &actions, templates_menu);
    {
        let (pages, scrolled) = (pages.downgrade(), scrolled.downgrade());
        *notebook.show_page.borrow_mut() = Some(Box::new(move |index| {
            if let (Some(pages), Some(scrolled)) = (pages.upgrade(), scrolled.upgrade()) {
                scroll_to_page(&pages, &scrolled, index);
            }
        }));
    }
    for (name, format) in [
        ("export-pdf", ExportFormat::Pdf),
        ("export-rnote", ExportFormat::Rnote),
    ] {
        let export = gio::SimpleAction::new(name, None);
        export.connect_activate({
            let notebook = notebook.clone();
            move |_, _| {
                let Some(toasts) = notebook.toasts.upgrade() else {
                    return;
                };
                // A copy of the pages as they are when the file is chosen,
                // without the undo history.
                let weak = Rc::downgrade(&notebook);
                ask_where_to_export(&toasts, &file_title(&notebook.path), format, move || {
                    let notebook = weak.upgrade()?;
                    Some(notebook.document.borrow().without_history())
                })
            }
        });
        actions.add_action(&export);
    }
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
    crate::images::install(notebook, pages, scrolled, &actions);
    crate::clipboard::install(notebook, pages, scrolled, view, &shortcuts);
    view.add_controller(shortcuts);
}

/// A file format a notebook can be exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Pdf,
    Rnote,
}

impl ExportFormat {
    fn dialog_title(self) -> String {
        match self {
            ExportFormat::Pdf => gettext("Export as PDF"),
            ExportFormat::Rnote => gettext("Export as Rnote File"),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            ExportFormat::Pdf => "pdf",
            ExportFormat::Rnote => "rnote",
        }
    }

    /// The file's content. Errors are details for the log.
    fn export(self, document: &Document) -> Result<Vec<u8>, String> {
        match self {
            ExportFormat::Pdf => kritzel_pdf::export(document).map_err(|error| error.0),
            ExportFormat::Rnote => Ok(kritzel_io::rnote::export(document)),
        }
    }
}

/// Asks where to save the notebook, then exports it there.
/// Asks where to save the notebook titled `title` as `format`, then
/// exports what `document` gives at that moment there. How it went is
/// shown in `toasts`.
pub fn ask_where_to_export(
    toasts: &adw::ToastOverlay,
    title: &str,
    format: ExportFormat,
    document: impl Fn() -> Option<Document> + 'static,
) {
    let window = toasts.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title(format.dialog_title())
        .initial_name(format!("{title}.{}", format.extension()))
        .modal(true)
        .build();
    let toasts = toasts.downgrade();
    dialog.save(window.as_ref(), None::<&gio::Cancellable>, move |result| {
        // Cancelling the dialog is an error too; there is nothing to do.
        let (Some(target), Some(toasts), Some(document)) = (
            result.ok().and_then(|file| file.path()),
            toasts.upgrade(),
            document(),
        ) else {
            return;
        };
        export_to(&document, &toasts, format, &target);
    });
}

/// Exports `document` to `target` and tells the user how it went.
fn export_to(
    document: &Document,
    toasts: &adw::ToastOverlay,
    format: ExportFormat,
    target: &std::path::Path,
) {
    let name = file_title(target);
    let result = format
        .export(document)
        .and_then(|bytes| std::fs::write(target, bytes).map_err(|error| error.to_string()));
    // Rnote files cannot hold PDF pages, see ADR 0011.
    let has_pdf_pages = document
        .pages()
        .iter()
        .any(|page| page.background.is_some());
    let message = match result {
        Ok(()) if format == ExportFormat::Rnote && has_pdf_pages => {
            // Translators: {name} is the name of the exported Rnote file.
            gettext("Exported “{name}” without the PDF pages underneath")
        }
        // Translators: {name} is the name of the exported file.
        Ok(()) => gettext("Exported “{name}”"),
        Err(error) => {
            glib::g_warning!("kritzel", "Could not export {}: {error}", target.display());
            // Translators: {name} is the name of the file to export to.
            gettext("Could not export “{name}”")
        }
    };
    toasts.add_toast(adw::Toast::new(&message.replace("{name}", &name)));
}

/// Updates the pages after undo or redo changed the document.
pub(crate) fn show_change(notebook: &Rc<Notebook>, pages: &gtk::Box, changed: Option<Changed>) {
    let Some(changed) = changed else {
        return;
    };
    match changed {
        Changed::Page(index) => {
            if let Some(canvas) = canvas_at(pages, index) {
                canvas.redraw();
            }
        }
        // Every canvas knows its page by index, and the pages after this
        // one moved, so their canvases are made anew.
        Changed::PageAdded(index) | Changed::PageRemoved(index) => {
            rebuild_pages_from(notebook, pages, index);
        }
        // Showing or hiding a layer changes every page.
        Changed::Layers
        | Changed::LayerAdded(_)
        | Changed::LayerRemoved(_)
        | Changed::LayersSwapped(_) => {
            let mut child = pages.first_child();
            while let Some(widget) = child {
                if let Some(canvas) = widget.downcast_ref::<Canvas>() {
                    canvas.redraw();
                }
                child = widget.next_sibling();
            }
        }
    }
    notebook.changed(changed);
}

/// Replaces the canvases from page `index` on with new ones for the pages
/// the document has now.
fn rebuild_pages_from(notebook: &Rc<Notebook>, pages: &gtk::Box, index: usize) {
    while let Some(canvas) = canvas_at(pages, index) {
        pages.remove(&canvas);
    }
    for index in index..notebook.document.borrow().pages().len() {
        pages.append(&Canvas::new(notebook.clone(), index));
    }
}

/// The page whose middle is closest to the middle of the visible area.
pub(crate) fn current_page(pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) -> usize {
    let middle = scrolled.height() as f32 / 2.0;
    let mut closest = (0, f32::MAX);
    let mut index = 0;
    let mut child = pages.first_child();
    while let Some(widget) = child {
        if let Some(bounds) = widget.compute_bounds(scrolled) {
            let distance = (bounds.y() + bounds.height() / 2.0 - middle).abs();
            if distance < closest.1 {
                closest = (index, distance);
            }
        }
        index += 1;
        child = widget.next_sibling();
    }
    closest.0
}

/// Lets every page draw what came into view after scrolling: its part of
/// the page, and its PDF background.
fn update_pages_in_view(pages: &gtk::Box) {
    let mut child = pages.first_child();
    while let Some(widget) = child {
        if let Some(canvas) = widget.downcast_ref::<Canvas>() {
            canvas.update_area();
            canvas.refresh_background();
        }
        child = widget.next_sibling();
    }
}

/// Shows `message` with an Undo button, for changes that are easy to make
/// by accident.
pub(crate) fn offer_undo(notebook: &Notebook, message: &str) {
    let Some(toasts) = notebook.toasts.upgrade() else {
        return;
    };
    let toast = adw::Toast::builder()
        .title(message)
        .button_label(gettext("Undo"))
        .build();
    // The toasts sit outside the notebook view, so the `notebook.undo`
    // action name would not reach it; the action is activated directly.
    let undo = notebook.undo_action.clone();
    toast.connect_button_clicked(move |_| undo.activate(None));
    toasts.add_toast(toast);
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
    // A pinch scales relative to the zoom at its start. The fingers also
    // move while pinching: the content follows their center.
    let zoom_at_start = Rc::new(Cell::new(1.0));
    let last_center = Rc::new(Cell::new((0.0, 0.0)));
    let pinch = gtk::GestureZoom::new();
    // Capture phase, so the pinch sees the fingers before the page below
    // them does. One finger never makes a pinch and is handed on.
    pinch.set_propagation_phase(gtk::PropagationPhase::Capture);
    pinch.connect_begin({
        let notebook = notebook.clone();
        let zoom_at_start = zoom_at_start.clone();
        let last_center = last_center.clone();
        move |gesture, _| {
            zoom_at_start.set(notebook.zoom.get());
            last_center.set(gesture.bounding_box_center().unwrap_or_default());
            // Two fingers zoom, so they must not scroll at the same time.
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    // Also called when the fingers only move, without changing the scale.
    pinch.connect_update({
        let notebook = notebook.clone();
        let pages = pages.clone();
        let scrolled = scrolled.clone();
        let last_center = last_center.clone();
        move |gesture, _| {
            let center = gesture.bounding_box_center().unwrap_or_default();
            zoom_to(
                &notebook,
                &pages,
                &scrolled,
                zoom_at_start.get() * gesture.scale_delta(),
                (last_center.get(), center),
            );
            last_center.set(center);
        }
    });
    scrolled.add_controller(pinch);

    // A touchpad pinch tells how far the fingers moved as well, which the
    // zoom gesture does not use: the content follows them.
    let touchpad = gtk::EventControllerLegacy::new();
    // The same phase as the pinch, which keeps the events from later phases.
    touchpad.set_propagation_phase(gtk::PropagationPhase::Capture);
    touchpad.connect_event({
        let scrolled = scrolled.clone();
        move |_, event| {
            let Some(pinch) = event.downcast_ref::<gtk::gdk::TouchpadEvent>() else {
                return glib::Propagation::Proceed;
            };
            if event.event_type() == gtk::gdk::EventType::TouchpadPinch
                && pinch.gesture_phase() == gtk::gdk::TouchpadGesturePhase::Update
            {
                let (dx, dy) = pinch.deltas();
                scroll_by(&scrolled, -dx, -dy);
            }
            glib::Propagation::Proceed
        }
    });
    scrolled.add_controller(touchpad);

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
            let pointer = pointer.get();
            zoom_to(&notebook, &pages, &scrolled, zoom, (pointer, pointer));
            glib::Propagation::Stop
        }
    });
    scrolled.add_controller(wheel);
}

/// Scrolls the pages by `dx` and `dy` logical pixels.
fn scroll_by(scrolled: &gtk::ScrolledWindow, dx: f64, dy: f64) {
    let (hadjustment, vadjustment) = (scrolled.hadjustment(), scrolled.vadjustment());
    hadjustment.set_value(hadjustment.value() + dx);
    vadjustment.set_value(vadjustment.value() + dy);
}

/// Sets the zoom and scrolls so that the content under `anchor.0` moves to
/// `anchor.1` (both in coordinates of the scrolled window). They are the
/// same unless the fingers of a pinch moved.
fn zoom_to(
    notebook: &Rc<Notebook>,
    pages: &gtk::Box,
    scrolled: &gtk::ScrolledWindow,
    zoom: f64,
    (from, to): ((f64, f64), (f64, f64)),
) {
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    let ratio = zoom / notebook.zoom.get();
    if ratio == 1.0 {
        scroll_by(scrolled, from.0 - to.0, from.1 - to.1);
        return;
    }
    notebook.zoom.set(zoom);
    notebook.zooming.set(true);

    let mut page = pages.first_child();
    while let Some(widget) = page {
        widget.queue_resize();
        page = widget.next_sibling();
    }
    // Drawing every page anew for every step of a pinch or the wheel is
    // slow; until the zoom rests the pages stretch what they have.
    if let Some(timer) = notebook.zoom_settle.borrow_mut().take() {
        timer.remove();
    }
    let settled = glib::timeout_add_local_once(ZOOM_SETTLE, {
        let (notebook, pages) = (Rc::downgrade(notebook), pages.clone());
        move || {
            let Some(notebook) = notebook.upgrade() else {
                return;
            };
            notebook.zoom_settle.take();
            notebook.zooming.set(false);
            let mut page = pages.first_child();
            while let Some(widget) = page {
                if let Some(canvas) = widget.downcast_ref::<Canvas>() {
                    canvas.settle_zoom();
                }
                page = widget.next_sibling();
            }
        }
    });
    *notebook.zoom_settle.borrow_mut() = Some(settled);

    // The new scroll range is only known after the pages are laid out again,
    // which happens before idle callbacks run. The gaps between the pages do
    // not scale, so the anchor drifts slightly; good enough for now.
    let hadjustment = scrolled.hadjustment();
    let vadjustment = scrolled.vadjustment();
    let x = (hadjustment.value() + from.0) * ratio - to.0;
    let y = (vadjustment.value() + from.1) * ratio - to.1;
    glib::idle_add_local_once(move || {
        hadjustment.set_value(x);
        vadjustment.set_value(y);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::{Layer, PageSize};

    #[test]
    fn new_ink_goes_on_a_shown_layer() {
        let mut document = Document::new(PageSize {
            width: 100.0,
            height: 100.0,
        });
        document.add_layer().unwrap();
        document.add_layer().unwrap();
        let hidden = Layer {
            visible: false,
            ..Layer::default()
        };
        document.set_layer(2, hidden.clone());

        assert_eq!(fitting_layer(&document, 1), 1);
        // Hidden or gone: the topmost shown layer instead.
        assert_eq!(fitting_layer(&document, 2), 1);
        assert_eq!(fitting_layer(&document, 7), 1);
        // With every layer hidden, the topmost.
        document.set_layer(0, hidden.clone());
        document.set_layer(1, hidden);
        assert_eq!(fitting_layer(&document, 0), 2);
    }

    #[test]
    fn new_ink_stays_on_its_layer_when_layers_below_come_and_go() {
        let mut document = Document::new(PageSize {
            width: 100.0,
            height: 100.0,
        });
        document.add_layer().unwrap();
        document.add_layer().unwrap();
        // Ink goes on layer 2. Removing layer 0 moves it to 1, and undo
        // moves it back.
        assert!(document.remove_layer(0));
        assert_eq!(layer_after(&document, 2, Changed::LayerRemoved(0)), Some(1));
        assert_eq!(document.undo(), Some(Changed::LayerAdded(0)));
        assert_eq!(layer_after(&document, 1, Changed::LayerAdded(0)), Some(2));
        // Undoing the layer the ink goes on picks the topmost one left.
        document.add_layer().unwrap();
        assert_eq!(document.undo(), Some(Changed::LayerRemoved(3)));
        assert_eq!(layer_after(&document, 3, Changed::LayerRemoved(3)), Some(2));
        // Swapped, it moves along.
        assert_eq!(
            layer_after(&document, 1, Changed::LayersSwapped(1)),
            Some(2)
        );
        assert_eq!(
            layer_after(&document, 2, Changed::LayersSwapped(1)),
            Some(1)
        );
        assert_eq!(layer_after(&document, 2, Changed::Page(0)), None);
    }
}
