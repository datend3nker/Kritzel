//! Documents and their pages.
//!
//! Positions and sizes on a page are in points (1/72 inch), the unit PDF
//! uses, so imported PDF pages and exported files line up without
//! conversion. The origin is the top left corner of the page.

use std::sync::Arc;

use crate::{Paper, Stroke};

/// Width and height of a page, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl PageSize {
    /// ISO A4, 210 × 297 mm.
    pub const A4: PageSize = PageSize {
        width: 595.28,
        height: 841.89,
    };

    /// US Letter, 8.5 × 11 inch.
    pub const LETTER: PageSize = PageSize {
        width: 612.0,
        height: 792.0,
    };

    /// Longest side a page may have: the largest a PDF page may be (about
    /// 5 m). Endless pages stop growing there.
    pub const MAX_SIDE: f32 = 14_400.0;
}

/// The height of one A4-shaped page as wide as `width`: what an endless
/// page starts with twice and keeps free below its lowest ink, so there is
/// always a screen of room to keep writing.
fn endless_step(width: f32) -> f32 {
    width * std::f32::consts::SQRT_2
}

/// A page of a PDF file attached to the document, shown under everything on
/// a page, for example lecture slides to write on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Background {
    /// Index into `Document::pdfs`.
    pub pdf: usize,
    /// Index of the page in that PDF file, starting at 0.
    pub page: usize,
}

/// A box of typed text on a page. The text is Markdown; how it looks is
/// up to the `text` crate.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    /// Top left corner, in points on the page.
    pub x: f32,
    pub y: f32,
    /// Width in points; the text wraps to it. The height follows from the
    /// text.
    pub width: f32,
    pub markdown: String,
    /// Index of the layer the text box is on, see `Document::layers`.
    pub layer: usize,
}

/// A layer of a document: a sheet across all pages that strokes and text
/// boxes lie on. Later layers lie on top; hidden ones are not drawn and
/// cannot be erased or selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The name the user gave it; without one, the app numbers layers.
    pub name: Option<String>,
    pub visible: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            name: None,
            visible: true,
        }
    }
}

/// One page of a document with everything written on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub size: PageSize,
    pub paper: Paper,
    pub background: Option<Background>,
    /// Text boxes, drawn above the strokes.
    pub texts: Vec<TextBox>,
    /// Strokes in the order they were drawn; later ones are on top.
    pub strokes: Vec<Stroke>,
    /// An endless page grows downwards while it is written on, like a
    /// roll of paper, see `endless_step`. It never shrinks.
    pub endless: bool,
    /// Bookmarked pages are listed for quick access.
    pub bookmarked: bool,
}

impl Page {
    /// Creates an empty page of blank paper.
    pub fn new(size: PageSize) -> Self {
        Self {
            size,
            paper: Paper::Blank,
            background: None,
            texts: Vec::new(),
            strokes: Vec::new(),
            endless: false,
            bookmarked: false,
        }
    }

    /// Makes an endless page tall enough to keep one `endless_step` free
    /// below its content. Grows by one and a half steps at once, so it does
    /// not change with every stroke.
    fn grow(&mut self) {
        if !self.endless {
            return;
        }
        let strokes = self.strokes.iter().flat_map(|stroke| {
            stroke
                .points
                .iter()
                .map(move |point| point.y + stroke.width / 2.0)
        });
        // Text grows downwards from its top; its height is up to the
        // layout, so its top is what counts here.
        let texts = self.texts.iter().map(|text| text.y);
        let lowest = strokes.chain(texts).fold(0.0, f32::max);
        let step = endless_step(self.size.width);
        if lowest + step > self.size.height {
            self.size.height = (lowest + 1.5 * step).min(PageSize::MAX_SIDE);
        }
    }
}

/// A notebook: a list of pages, and the history of changes to undo and redo.
///
/// A document always has at least one page, so there is always somewhere to
/// write. Every change goes through a method of `Document`, so it is
/// recorded and can be undone.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pages: Vec<Page>,
    /// PDF files attached to the document, unchanged, as backgrounds of
    /// pages. Kept inside the notebook so it stays complete when the
    /// original file is gone.
    pdfs: Vec<Arc<[u8]>>,
    /// The layers, from bottom to top; always at least one.
    layers: Vec<Layer>,
    /// Changes that can be undone, the most recent last.
    undo: Vec<Change>,
    /// Undone changes that can be redone, the most recently undone last.
    /// Cleared by every new change.
    redo: Vec<Change>,
    /// Steps not yet taken by `take_steps`, oldest first, while the caller
    /// asked for them with `record_steps`.
    steps: Option<Vec<Step>>,
}

/// One step in the history of a document: a change, an undo or a redo.
/// Written to a journal, the steps since the last save rebuild the
/// document and its undo history after a crash (ADR 0012).
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Change(Change),
    Undo,
    Redo,
}

/// A step from a journal that does not fit the document it is replayed on,
/// for example a stroke on a page that does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDoesNotFit;

/// One change to a document, with everything needed to apply and revert it.
/// Public so it can be written to a journal, see `Step`; changes are made
/// with the methods of `Document`.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// An empty page was added at the end.
    AddPage {
        size: PageSize,
        paper: Paper,
        endless: bool,
    },
    /// The page at `index` was removed, with everything on it.
    RemovePage { index: usize, page: Page },
    /// A stroke was added on top of `page`.
    AddStroke { page: usize, stroke: Stroke },
    /// Strokes were removed from `page`. Each comes with the index it had,
    /// in ascending order, so they can be put back in their place.
    RemoveStrokes {
        page: usize,
        removed: Vec<(usize, Stroke)>,
    },
    /// The strokes at `indices` on `page` were moved by (`dx`, `dy`).
    MoveStrokes {
        page: usize,
        indices: Vec<usize>,
        dx: f32,
        dy: f32,
    },
    /// A text box was added at the end of `page`'s text boxes.
    AddText { page: usize, text: TextBox },
    /// The text box at `index` on `page` changed from `before` to `after`:
    /// its text, place or width.
    EditText {
        page: usize,
        index: usize,
        before: TextBox,
        after: TextBox,
    },
    /// The text box at `index` on `page` was removed.
    RemoveText {
        page: usize,
        index: usize,
        text: TextBox,
    },
    /// The page at `page` was bookmarked, or its bookmark removed.
    SetBookmark { page: usize, bookmarked: bool },
    /// A layer was added on top.
    AddLayer { layer: Layer },
    /// The empty layer at `index` was removed; layers above moved down.
    RemoveLayer { index: usize, layer: Layer },
    /// The layer at `index` changed from `before` to `after`: its name or
    /// whether it is shown.
    SetLayer {
        index: usize,
        before: Layer,
        after: Layer,
    },
    /// The layer at `lower` and the one above it swapped places, with what
    /// lies on them. Its own undo.
    SwapLayers { lower: usize },
}

/// What undo or redo changed, so a view knows what to update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// A page was inserted at this index; later pages moved one up.
    PageAdded(usize),
    /// The page at this index was removed; later pages moved one down.
    PageRemoved(usize),
    /// Strokes or text on the page at this index changed. An endless page
    /// may have grown.
    Page(usize),
    /// A layer was inserted at this index; layers above moved one up.
    /// Every page may look different.
    LayerAdded(usize),
    /// The layer at this index was removed; layers above moved one down.
    /// Every page may look different.
    LayerRemoved(usize),
    /// The layer at this index and the one above it swapped places.
    /// Every page may look different.
    LayersSwapped(usize),
    /// A layer was renamed, shown or hidden. Every page may look different.
    Layers,
}

impl Document {
    /// Creates a document with one empty page of blank paper.
    pub fn new(page_size: PageSize) -> Self {
        Self::with_paper(page_size, Paper::Blank)
    }

    /// Creates a document with one empty page of the given size and paper.
    pub fn with_paper(page_size: PageSize, paper: Paper) -> Self {
        Self::with_page(page_size, paper, false)
    }

    /// Creates a document with one empty page, endless or not. An endless
    /// page is as wide as `page_size`, starts two such pages tall and grows.
    pub fn with_page(page_size: PageSize, paper: Paper, endless: bool) -> Self {
        let mut page_size = page_size;
        if endless {
            page_size.height = 2.0 * endless_step(page_size.width);
        }
        let mut page = Page::new(page_size);
        page.paper = paper;
        page.endless = endless;
        Self {
            pages: vec![page],
            pdfs: Vec::new(),
            layers: vec![Layer::default()],
            undo: Vec::new(),
            redo: Vec::new(),
            steps: None,
        }
    }

    /// Creates a document from existing pages, for example loaded from a
    /// file, with an empty history. Returns `None` without pages, since a
    /// document always has one.
    pub fn from_pages(pages: Vec<Page>) -> Option<Self> {
        Self::from_parts(pages, Vec::new())
    }

    /// Creates a document from pages and the PDF files their backgrounds
    /// come from, with an empty history. Returns `None` without pages, or if
    /// a background refers to a PDF that is not there.
    pub fn from_parts(pages: Vec<Page>, pdfs: Vec<Arc<[u8]>>) -> Option<Self> {
        let backgrounds_exist = pages
            .iter()
            .filter_map(|page| page.background)
            .all(|background| background.pdf < pdfs.len());
        if pages.is_empty() || !backgrounds_exist {
            return None;
        }
        // Enough layers for what lies on the pages.
        let layer_count = pages
            .iter()
            .flat_map(|page| {
                let strokes = page.strokes.iter().map(|stroke| stroke.layer);
                strokes.chain(page.texts.iter().map(|text| text.layer))
            })
            .max()
            .map_or(1, |highest| highest + 1);
        Some(Self {
            pages,
            pdfs,
            layers: vec![Layer::default(); layer_count],
            undo: Vec::new(),
            redo: Vec::new(),
            steps: None,
        })
    }

    /// The document with `layers`, for example loaded from a file. `None`
    /// if they are fewer than the layers its strokes and text boxes are
    /// on, or none at all.
    pub fn with_layers(mut self, layers: Vec<Layer>) -> Option<Self> {
        if layers.len() < self.layers.len() {
            return None;
        }
        self.layers = layers;
        Some(self)
    }

    /// The layers, from bottom to top.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Whether what lies on the layer at `index` is drawn.
    pub fn layer_shown(&self, index: usize) -> bool {
        shown(&self.layers, index)
    }

    /// Adds an empty, visible layer on top and returns its index.
    pub fn add_layer(&mut self) -> usize {
        self.record(Change::AddLayer {
            layer: Layer::default(),
        });
        self.layers.len() - 1
    }

    /// Whether nothing lies on the layer at `index`, on any page.
    pub fn layer_is_empty(&self, index: usize) -> bool {
        self.pages.iter().all(|page| {
            page.strokes.iter().all(|stroke| stroke.layer != index)
                && page.texts.iter().all(|text| text.layer != index)
        })
    }

    /// Removes the layer at `index`. Returns `false`, and changes nothing,
    /// if something lies on it or it is the only one.
    ///
    /// Panics if there is no such layer.
    pub fn remove_layer(&mut self, index: usize) -> bool {
        let layer = self.layers[index].clone();
        if self.layers.len() == 1 || !self.layer_is_empty(index) {
            return false;
        }
        self.record(Change::RemoveLayer { index, layer });
        true
    }

    /// Replaces the layer at `index` with `layer`: renames it, or shows or
    /// hides it. Does nothing if they are the same.
    ///
    /// Panics if there is no such layer.
    pub fn set_layer(&mut self, index: usize, layer: Layer) {
        let before = self.layers[index].clone();
        if before != layer {
            self.record(Change::SetLayer {
                index,
                before,
                after: layer,
            });
        }
    }

    /// Swaps the layer at `lower` with the one above it, with what lies on
    /// them, so it moves up one place and the other one down.
    ///
    /// Panics if there is no layer above `lower`.
    pub fn swap_layers(&mut self, lower: usize) {
        assert!(lower + 1 < self.layers.len(), "no layer above {lower}");
        self.record(Change::SwapLayers { lower });
    }

    /// Swaps the layer at `lower` and the one above, and moves what lies on
    /// each to the other's new place.
    fn swap_layer_contents(&mut self, lower: usize) -> Changed {
        let upper = lower + 1;
        self.layers.swap(lower, upper);
        for page in &mut self.pages {
            let strokes = page.strokes.iter_mut().map(|stroke| &mut stroke.layer);
            for layer in strokes.chain(page.texts.iter_mut().map(|text| &mut text.layer)) {
                if *layer == lower {
                    *layer = upper;
                } else if *layer == upper {
                    *layer = lower;
                }
            }
        }
        Changed::LayersSwapped(lower)
    }

    /// Moves every layer number from `from` on by `by`, after a layer was
    /// added or removed below them.
    fn renumber_layers(&mut self, from: usize, by: isize) {
        for page in &mut self.pages {
            let strokes = page.strokes.iter_mut().map(|stroke| &mut stroke.layer);
            for layer in strokes.chain(page.texts.iter_mut().map(|text| &mut text.layer)) {
                if *layer >= from {
                    *layer = layer.saturating_add_signed(by);
                }
            }
        }
    }

    /// The attached PDF files, see `Background`.
    pub fn pdfs(&self) -> &[Arc<[u8]>] {
        &self.pdfs
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// Adds an empty page at the end, with the size and paper of the last
    /// page, and returns its index. After an endless page, the new one is
    /// endless too and starts two A4 pages of its width tall.
    pub fn add_page(&mut self) -> usize {
        let last = self.pages.last().expect("a document has a page");
        let (mut size, paper, endless) = (last.size, last.paper, last.endless);
        if endless {
            size.height = 2.0 * endless_step(size.width);
        }
        self.record(Change::AddPage {
            size,
            paper,
            endless,
        });
        self.pages.len() - 1
    }

    /// Removes the page at `index` with everything on it. Returns `false`,
    /// and changes nothing, for the last remaining page: a document always
    /// has one.
    ///
    /// Attached PDF files stay, even if no page shows them any more, so
    /// undo can bring the page back.
    ///
    /// Panics if there is no such page.
    pub fn remove_page(&mut self, index: usize) -> bool {
        assert!(index < self.pages.len(), "no page {index}");
        if self.pages.len() == 1 {
            return false;
        }
        let page = self.pages[index].clone();
        self.record(Change::RemovePage { index, page });
        true
    }

    /// Adds `stroke` on top of the page at `page`.
    ///
    /// Panics if there is no such page.
    pub fn add_stroke(&mut self, page: usize, stroke: Stroke) {
        assert!(page < self.pages.len(), "no page {page}");
        self.record(Change::AddStroke { page, stroke });
    }

    /// Removes the strokes at `indices` from the page at `page`, as one
    /// change. Indices may come in any order; duplicates count once. Does
    /// nothing if `indices` is empty.
    ///
    /// Panics if there is no such page or stroke.
    pub fn remove_strokes(&mut self, page: usize, indices: &[usize]) {
        let mut indices = indices.to_vec();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return;
        }
        let strokes = &self.pages[page].strokes;
        let removed = indices
            .into_iter()
            .map(|index| (index, strokes[index].clone()))
            .collect();
        self.record(Change::RemoveStrokes { page, removed });
    }

    /// Moves the strokes at `indices` on the page at `page` by (`dx`, `dy`)
    /// points, as one change. Duplicates count once. Does nothing if
    /// `indices` is empty or the distance is zero.
    ///
    /// Panics if there is no such page or stroke.
    pub fn move_strokes(&mut self, page: usize, indices: &[usize], dx: f32, dy: f32) {
        let mut indices = indices.to_vec();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() || (dx == 0.0 && dy == 0.0) {
            return;
        }
        assert!(
            indices
                .iter()
                .all(|&index| index < self.pages[page].strokes.len()),
            "no such stroke on page {page}"
        );
        self.record(Change::MoveStrokes {
            page,
            indices,
            dx,
            dy,
        });
    }

    /// Adds `text` to the page at `page` and returns its index.
    ///
    /// Panics if there is no such page.
    pub fn add_text(&mut self, page: usize, text: TextBox) -> usize {
        assert!(page < self.pages.len(), "no page {page}");
        self.record(Change::AddText { page, text });
        self.pages[page].texts.len() - 1
    }

    /// Replaces the text box at `index` on the page at `page` with `text`,
    /// as one change. Does nothing if they are the same.
    ///
    /// Panics if there is no such page or text box.
    pub fn set_text(&mut self, page: usize, index: usize, text: TextBox) {
        let before = self.pages[page].texts[index].clone();
        if before != text {
            self.record(Change::EditText {
                page,
                index,
                before,
                after: text,
            });
        }
    }

    /// Grows the endless page at `page` so that a page step of room lies
    /// below `y` points from its top, for scrolling down past its end.
    /// Only room, like the growing while writing: nothing to undo. Returns
    /// whether the page grew; other pages never do.
    ///
    /// Panics if there is no such page.
    pub fn make_room(&mut self, page: usize, y: f32) -> bool {
        let page = &mut self.pages[page];
        let wanted = (y + endless_step(page.size.width)).min(PageSize::MAX_SIDE);
        if !page.endless || wanted <= page.size.height {
            return false;
        }
        page.size.height = wanted;
        true
    }

    /// Bookmarks the page at `page`, or removes its bookmark. Does nothing
    /// if it already is as asked.
    ///
    /// Panics if there is no such page.
    pub fn set_bookmark(&mut self, page: usize, bookmarked: bool) {
        if self.pages[page].bookmarked != bookmarked {
            self.record(Change::SetBookmark { page, bookmarked });
        }
    }

    /// Removes the text box at `index` from the page at `page`.
    ///
    /// Panics if there is no such page or text box.
    pub fn remove_text(&mut self, page: usize, index: usize) {
        let text = self.pages[page].texts[index].clone();
        self.record(Change::RemoveText { page, index, text });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Reverts the most recent change. Returns what changed, or `None` if
    /// there is nothing to undo.
    pub fn undo(&mut self) -> Option<Changed> {
        let change = self.undo.pop()?;
        let changed = self.revert(&change);
        self.redo.push(change);
        self.note(Step::Undo);
        Some(changed)
    }

    /// Applies the most recently undone change again. Returns what changed,
    /// or `None` if there is nothing to redo.
    pub fn redo(&mut self) -> Option<Changed> {
        let change = self.redo.pop()?;
        let changed = self.apply(&change);
        self.undo.push(change);
        self.note(Step::Redo);
        Some(changed)
    }

    /// From now on, keeps every step for `take_steps`.
    pub fn record_steps(&mut self) {
        self.steps.get_or_insert_with(Vec::new);
    }

    /// The steps since the last call, oldest first. Empty unless
    /// `record_steps` was called.
    pub fn take_steps(&mut self) -> Vec<Step> {
        self.steps.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Applies a step read from a journal, as it happened the first time.
    /// The step is untrusted: one that does not fit, such as a stroke on a
    /// missing page, changes nothing and gives an error.
    pub fn replay(&mut self, step: Step) -> Result<Changed, StepDoesNotFit> {
        match step {
            Step::Change(change) if self.fits(&change) => {
                let changed = self.apply(&change);
                self.undo.push(change.clone());
                self.redo.clear();
                self.note(Step::Change(change));
                Ok(changed)
            }
            Step::Change(_) => Err(StepDoesNotFit),
            Step::Undo => self.undo().ok_or(StepDoesNotFit),
            Step::Redo => self.redo().ok_or(StepDoesNotFit),
        }
    }

    /// Whether `change` can be applied to the document as it is: its pages,
    /// strokes and text boxes exist, its numbers are usable.
    fn fits(&self, change: &Change) -> bool {
        let page_count = self.pages.len();
        let page = |index: usize| self.pages.get(index);
        let stroke_count = |index: usize| page(index).map_or(0, |page| page.strokes.len());
        let text_count = |index: usize| page(index).map_or(0, |page| page.texts.len());
        let valid_size = |size: &PageSize| {
            [size.width, size.height]
                .iter()
                .all(|side| side.is_finite() && *side > 0.0 && *side <= PageSize::MAX_SIDE)
        };
        match change {
            Change::AddPage { size, .. } => valid_size(size),
            Change::RemovePage { index, page } => {
                *index < page_count
                    && page_count > 1
                    && valid_size(&page.size)
                    && page
                        .background
                        .is_none_or(|background| background.pdf < self.pdfs.len())
                    && page
                        .strokes
                        .iter()
                        .all(|stroke| stroke.layer < self.layers.len())
                    && page.texts.iter().all(|text| text.layer < self.layers.len())
            }
            Change::AddStroke {
                page: index,
                stroke,
            } => *index < page_count && stroke.layer < self.layers.len(),
            Change::AddText { page: index, text } => {
                *index < page_count && text.layer < self.layers.len()
            }
            Change::SetBookmark { page: index, .. } => *index < page_count,
            Change::AddLayer { .. } => true,
            Change::RemoveLayer { index, .. } => {
                self.layers.len() > 1 && *index < self.layers.len() && self.layer_is_empty(*index)
            }
            Change::SetLayer { index, .. } => *index < self.layers.len(),
            Change::SwapLayers { lower } => lower + 1 < self.layers.len(),
            Change::RemoveStrokes { page, removed } => {
                // Removed back to front, each index in the document before.
                *page < page_count
                    && !removed.is_empty()
                    && ascending_below(removed.iter().map(|(index, _)| *index), stroke_count(*page))
            }
            Change::MoveStrokes {
                page,
                indices,
                dx,
                dy,
            } => {
                *page < page_count
                    && dx.is_finite()
                    && dy.is_finite()
                    && ascending_below(indices.iter().copied(), stroke_count(*page))
            }
            Change::EditText { page, index, .. } | Change::RemoveText { page, index, .. } => {
                *index < text_count(*page)
            }
        }
    }

    /// Keeps `step` for `take_steps`, if asked to.
    fn note(&mut self, step: Step) {
        if let Some(steps) = &mut self.steps {
            steps.push(step);
        }
    }

    /// Applies a new change and makes it undoable. Anything undone before
    /// can no longer be redone.
    fn record(&mut self, change: Change) {
        self.apply(&change);
        if self.steps.is_some() {
            self.note(Step::Change(change.clone()));
        }
        self.undo.push(change);
        self.redo.clear();
    }

    /// Applies `change`, then lets an endless page grow to fit. Undo does
    /// not shrink it again, so the page does not jump while writing.
    fn apply(&mut self, change: &Change) -> Changed {
        let changed = self.apply_change(change);
        if let Changed::Page(index) = changed {
            self.pages[index].grow();
        }
        changed
    }

    fn apply_change(&mut self, change: &Change) -> Changed {
        match change {
            Change::AddPage {
                size,
                paper,
                endless,
            } => {
                let mut page = Page::new(*size);
                page.paper = *paper;
                page.endless = *endless;
                self.pages.push(page);
                Changed::PageAdded(self.pages.len() - 1)
            }
            Change::RemovePage { index, .. } => {
                self.pages.remove(*index);
                Changed::PageRemoved(*index)
            }
            Change::AddStroke { page, stroke } => {
                self.pages[*page].strokes.push(stroke.clone());
                Changed::Page(*page)
            }
            Change::RemoveStrokes { page, removed } => {
                // From the back, so the remaining indices stay valid.
                let strokes = &mut self.pages[*page].strokes;
                for (index, _) in removed.iter().rev() {
                    strokes.remove(*index);
                }
                Changed::Page(*page)
            }
            Change::MoveStrokes {
                page,
                indices,
                dx,
                dy,
            } => {
                self.shift(*page, indices, *dx, *dy);
                Changed::Page(*page)
            }
            Change::AddText { page, text } => {
                self.pages[*page].texts.push(text.clone());
                Changed::Page(*page)
            }
            Change::EditText {
                page, index, after, ..
            } => {
                self.pages[*page].texts[*index] = after.clone();
                Changed::Page(*page)
            }
            Change::RemoveText { page, index, .. } => {
                self.pages[*page].texts.remove(*index);
                Changed::Page(*page)
            }
            Change::SetBookmark { page, bookmarked } => {
                self.pages[*page].bookmarked = *bookmarked;
                Changed::Page(*page)
            }
            Change::AddLayer { layer } => {
                self.layers.push(layer.clone());
                Changed::LayerAdded(self.layers.len() - 1)
            }
            Change::RemoveLayer { index, .. } => {
                self.layers.remove(*index);
                self.renumber_layers(*index + 1, -1);
                Changed::LayerRemoved(*index)
            }
            Change::SetLayer { index, after, .. } => {
                self.layers[*index] = after.clone();
                Changed::Layers
            }
            Change::SwapLayers { lower } => self.swap_layer_contents(*lower),
        }
    }

    /// Undoes `change`. The document must be in the state right after it.
    fn revert(&mut self, change: &Change) -> Changed {
        match change {
            Change::AddPage { .. } => {
                self.pages.pop();
                Changed::PageRemoved(self.pages.len())
            }
            Change::RemovePage { index, page } => {
                self.pages.insert(*index, page.clone());
                Changed::PageAdded(*index)
            }
            Change::AddStroke { page, .. } => {
                self.pages[*page].strokes.pop();
                Changed::Page(*page)
            }
            Change::RemoveStrokes { page, removed } => {
                // From the front, so each stroke lands at its old index.
                let strokes = &mut self.pages[*page].strokes;
                for (index, stroke) in removed {
                    strokes.insert(*index, stroke.clone());
                }
                Changed::Page(*page)
            }
            Change::MoveStrokes {
                page,
                indices,
                dx,
                dy,
            } => {
                self.shift(*page, indices, -dx, -dy);
                Changed::Page(*page)
            }
            Change::AddText { page, .. } => {
                self.pages[*page].texts.pop();
                Changed::Page(*page)
            }
            Change::EditText {
                page,
                index,
                before,
                ..
            } => {
                self.pages[*page].texts[*index] = before.clone();
                Changed::Page(*page)
            }
            Change::RemoveText { page, index, text } => {
                self.pages[*page].texts.insert(*index, text.clone());
                Changed::Page(*page)
            }
            Change::SetBookmark { page, bookmarked } => {
                self.pages[*page].bookmarked = !bookmarked;
                Changed::Page(*page)
            }
            Change::AddLayer { .. } => {
                self.layers.pop();
                Changed::LayerRemoved(self.layers.len())
            }
            Change::RemoveLayer { index, layer } => {
                self.renumber_layers(*index, 1);
                self.layers.insert(*index, layer.clone());
                Changed::LayerAdded(*index)
            }
            Change::SetLayer { index, before, .. } => {
                self.layers[*index] = before.clone();
                Changed::Layers
            }
            Change::SwapLayers { lower } => self.swap_layer_contents(*lower),
        }
    }

    /// Moves every point of the strokes at `indices` by (`dx`, `dy`).
    fn shift(&mut self, page: usize, indices: &[usize], dx: f32, dy: f32) {
        let strokes = &mut self.pages[page].strokes;
        for &index in indices {
            for point in &mut strokes[index].points {
                point.x += dx;
                point.y += dy;
            }
        }
    }
}

/// Whether what lies on the layer at `index` of `layers` is drawn. Unknown
/// layers count as shown, so nothing vanishes by accident.
pub fn shown(layers: &[Layer], index: usize) -> bool {
    layers.get(index).is_none_or(|layer| layer.visible)
}

/// Whether `indices` go strictly up and all stay below `limit`.
fn ascending_below(indices: impl IntoIterator<Item = usize>, limit: usize) -> bool {
    let mut previous = None;
    indices.into_iter().all(|index| {
        let fits = index < limit && previous.is_none_or(|previous| previous < index);
        previous = Some(index);
        fits
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, StrokePoint};

    #[test]
    fn replaying_steps_rebuilds_document_and_history() {
        let mut original = Document::new(PageSize::A4);
        original.record_steps();
        original.add_stroke(0, stroke_down_to(100.0));
        original.add_page();
        original.add_stroke(1, stroke_down_to(200.0));
        original.remove_strokes(0, &[0]);
        original.undo();
        original.move_strokes(1, &[0], 5.0, 5.0);
        original.undo();
        original.redo();

        let mut copy = Document::new(PageSize::A4);
        for step in original.take_steps() {
            copy.replay(step).unwrap();
        }
        assert_eq!(copy.pages(), original.pages());
        // The history came along: undo works the same on both.
        assert_eq!(copy.undo(), original.undo());
        assert_eq!(copy.pages(), original.pages());
        assert_eq!(original.take_steps(), vec![Step::Undo]);
    }

    #[test]
    fn steps_that_do_not_fit_change_nothing() {
        let mut document = Document::new(PageSize::A4);
        let stroke = stroke_down_to(100.0);
        let bad = [
            Step::Change(Change::AddStroke {
                page: 3,
                stroke: stroke.clone(),
            }),
            Step::Change(Change::RemoveStrokes {
                page: 0,
                removed: vec![(0, stroke)],
            }),
            Step::Change(Change::MoveStrokes {
                page: 0,
                indices: vec![0],
                dx: 1.0,
                dy: 1.0,
            }),
            Step::Change(Change::AddPage {
                size: PageSize {
                    width: f32::NAN,
                    height: 10.0,
                },
                paper: Paper::Blank,
                endless: false,
            }),
            Step::Undo,
            Step::Redo,
        ];
        for step in bad {
            assert_eq!(document.replay(step), Err(StepDoesNotFit));
        }
        assert_eq!(document, Document::new(PageSize::A4));
    }

    #[test]
    fn bookmarks_can_be_undone() {
        let mut document = Document::new(PageSize::A4);
        document.set_bookmark(0, true);
        assert!(document.pages()[0].bookmarked);
        document.set_bookmark(0, true);
        document.undo();
        assert!(!document.pages()[0].bookmarked);
        assert!(!document.can_undo());
    }

    #[test]
    fn layers_can_be_added_changed_and_removed() {
        let mut document = Document::new(PageSize::A4);
        let top = document.add_layer();
        assert_eq!(top, 1);
        let mut stroke = stroke_down_to(100.0);
        stroke.layer = 1;
        document.add_stroke(0, stroke);
        // Not empty, so it stays.
        assert!(!document.remove_layer(1));
        document.set_layer(
            1,
            Layer {
                name: Some("Ink".to_owned()),
                visible: false,
            },
        );
        assert!(!document.layers()[1].visible);
        assert!(!document.layer_shown(1));
        document.undo();
        assert!(document.layers()[1].visible);
        // A layer that does not exist hides nothing.
        assert!(document.layer_shown(7));

        // Removing an empty layer below moves the ink down with its layer.
        let mut document = Document::new(PageSize::A4);
        document.add_layer();
        let mut stroke = stroke_down_to(100.0);
        stroke.layer = 1;
        document.add_stroke(0, stroke);
        assert!(document.remove_layer(0));
        assert_eq!(document.pages()[0].strokes[0].layer, 0);
        assert_eq!(document.undo(), Some(Changed::LayerAdded(0)));
        assert_eq!(document.pages()[0].strokes[0].layer, 1);
        assert_eq!(document.layers().len(), 2);
        assert_eq!(document.redo(), Some(Changed::LayerRemoved(0)));
    }

    #[test]
    fn swapping_layers_takes_along_what_lies_on_them() {
        let mut document = Document::new(PageSize::A4);
        document.add_layer();
        document.set_layer(
            1,
            Layer {
                name: Some("Top".to_owned()),
                visible: true,
            },
        );
        document.add_stroke(0, stroke_down_to(100.0));

        document.swap_layers(0);
        assert_eq!(document.layers()[0].name.as_deref(), Some("Top"));
        assert_eq!(document.pages()[0].strokes[0].layer, 1);
        assert_eq!(document.undo(), Some(Changed::LayersSwapped(0)));
        assert_eq!(document.layers()[1].name.as_deref(), Some("Top"));
        assert_eq!(document.pages()[0].strokes[0].layer, 0);
    }

    #[test]
    fn undo_and_redo_a_layer() {
        let mut document = Document::new(PageSize::A4);
        document.add_layer();
        assert_eq!(document.undo(), Some(Changed::LayerRemoved(1)));
        assert_eq!(document.redo(), Some(Changed::LayerAdded(1)));
    }

    #[test]
    fn loaded_documents_get_enough_layers() {
        let mut page = Page::new(PageSize::A4);
        let mut stroke = stroke_down_to(10.0);
        stroke.layer = 2;
        page.strokes.push(stroke);
        let document = Document::from_pages(vec![page]).unwrap();
        assert_eq!(document.layers().len(), 3);
        assert!(
            document
                .clone()
                .with_layers(vec![Layer::default()])
                .is_none()
        );
        assert!(document.with_layers(vec![Layer::default(); 4]).is_some());
    }

    #[test]
    fn steps_are_only_kept_when_asked_for() {
        let mut document = Document::new(PageSize::A4);
        document.add_page();
        assert!(document.take_steps().is_empty());
    }

    /// A stroke from (10, 10) down to (10, `y`).
    fn stroke_down_to(y: f32) -> Stroke {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for y in [10.0, y] {
            stroke.push(StrokePoint {
                x: 10.0,
                y,
                pressure: 1.0,
                time_ms: 0,
                tilt: None,
            });
        }
        stroke
    }

    #[test]
    fn endless_page_grows_when_written_near_its_end() {
        let mut document = Document::with_page(PageSize::A4, Paper::Lined, true);
        let step = endless_step(PageSize::A4.width);
        // Starts two pages tall, so it does not look like one A4 page.
        assert_eq!(document.pages()[0].size.height, 2.0 * step);
        document.add_stroke(0, stroke_down_to(100.0));
        assert_eq!(document.pages()[0].size.height, 2.0 * step);

        // Writing on the second page leaves less than a page free below.
        document.add_stroke(0, stroke_down_to(1_000.0));
        let height = document.pages()[0].size.height;
        assert_eq!(height, 1_001.0 + 1.5 * step);

        // Undo keeps the height, so the page does not jump.
        document.undo();
        assert_eq!(document.pages()[0].size.height, height);
    }

    #[test]
    fn endless_page_stops_at_the_largest_size() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        document.add_stroke(0, stroke_down_to(20_000.0));
        assert_eq!(document.pages()[0].size.height, PageSize::MAX_SIDE);
    }

    #[test]
    fn endless_page_makes_room_for_scrolling() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        let start = document.pages()[0].size.height;
        assert!(!document.make_room(0, 10.0));
        assert!(document.make_room(0, start));
        assert_eq!(
            document.pages()[0].size.height,
            start + endless_step(PageSize::A4.width)
        );
        assert!(!document.can_undo());

        let mut normal = Document::new(PageSize::A4);
        assert!(!normal.make_room(0, 10_000.0));
    }

    #[test]
    fn normal_pages_do_not_grow() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke_down_to(2_000.0));
        assert_eq!(document.pages()[0].size, PageSize::A4);
    }

    #[test]
    fn page_after_an_endless_page_is_endless() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        document.add_stroke(0, stroke_down_to(2_000.0));
        let index = document.add_page();
        let page = &document.pages()[index];
        assert!(page.endless);
        assert_eq!(page.size.width, PageSize::A4.width);
        assert!((page.size.height - 2.0 * PageSize::A4.height).abs() < 1.0);
    }

    fn stroke(width: f32) -> Stroke {
        Stroke::new(width, Color::BLACK)
    }

    fn widths(document: &Document, page: usize) -> Vec<f32> {
        document.pages()[page]
            .strokes
            .iter()
            .map(|stroke| stroke.width)
            .collect()
    }

    #[test]
    fn new_document_has_one_empty_page() {
        let document = Document::new(PageSize::A4);
        assert_eq!(document.pages().len(), 1);
        assert!(document.pages()[0].strokes.is_empty());
        assert!(!document.can_undo());
        assert!(!document.can_redo());
    }

    #[test]
    fn added_page_comes_last_with_the_same_size_and_paper() {
        let mut document = Document::with_paper(PageSize::LETTER, Paper::Dotted);
        let index = document.add_page();
        assert_eq!(index, 1);
        assert_eq!(document.pages()[1].size, PageSize::LETTER);
        assert_eq!(document.pages()[1].paper, Paper::Dotted);
    }

    #[test]
    fn strokes_are_kept_on_their_page() {
        let mut document = Document::new(PageSize::A4);
        document.add_page();
        document.add_stroke(1, stroke(2.0));
        assert!(document.pages()[0].strokes.is_empty());
        assert_eq!(widths(&document, 1), [2.0]);
    }

    #[test]
    fn undo_and_redo_a_stroke() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));

        assert_eq!(document.undo(), Some(Changed::Page(0)));
        assert!(document.pages()[0].strokes.is_empty());
        assert!(document.can_redo());

        assert_eq!(document.redo(), Some(Changed::Page(0)));
        assert_eq!(widths(&document, 0), [1.0]);
    }

    #[test]
    fn undo_and_redo_a_page() {
        let mut document = Document::new(PageSize::A4);
        document.add_page();
        assert_eq!(document.undo(), Some(Changed::PageRemoved(1)));
        assert_eq!(document.pages().len(), 1);
        assert_eq!(document.redo(), Some(Changed::PageAdded(1)));
        assert_eq!(document.pages().len(), 2);
    }

    #[test]
    fn removed_page_comes_back_in_its_place() {
        let mut document = Document::new(PageSize::A4);
        document.add_page();
        document.add_page();
        document.add_stroke(1, stroke(7.0));

        assert!(document.remove_page(1));
        assert_eq!(document.pages().len(), 2);
        assert!(document.pages()[1].strokes.is_empty());

        assert_eq!(document.undo(), Some(Changed::PageAdded(1)));
        assert_eq!(widths(&document, 1), [7.0]);
        assert_eq!(document.redo(), Some(Changed::PageRemoved(1)));
        assert_eq!(document.pages().len(), 2);
    }

    #[test]
    fn last_page_cannot_be_removed() {
        let mut document = Document::new(PageSize::A4);
        assert!(!document.remove_page(0));
        assert_eq!(document.pages().len(), 1);
        assert!(!document.can_undo());
    }

    #[test]
    fn removed_strokes_come_back_in_their_place() {
        let mut document = Document::new(PageSize::A4);
        for width in [1.0, 2.0, 3.0, 4.0] {
            document.add_stroke(0, stroke(width));
        }
        document.remove_strokes(0, &[3, 1, 1]);
        assert_eq!(widths(&document, 0), [1.0, 3.0]);

        document.undo();
        assert_eq!(widths(&document, 0), [1.0, 2.0, 3.0, 4.0]);
        document.redo();
        assert_eq!(widths(&document, 0), [1.0, 3.0]);
    }

    #[test]
    fn removing_nothing_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.remove_strokes(0, &[]);
        assert!(!document.can_undo());
    }

    #[test]
    fn a_new_change_clears_redo() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));
        document.undo();
        document.add_stroke(0, stroke(2.0));
        assert!(!document.can_redo());
        assert_eq!(document.redo(), None);
    }

    #[test]
    fn nothing_to_undo_gives_none() {
        let mut document = Document::new(PageSize::A4);
        assert_eq!(document.undo(), None);
    }

    #[test]
    fn move_strokes_and_undo() {
        let mut document = Document::new(PageSize::A4);
        let mut moved = stroke(1.0);
        moved.push(crate::StrokePoint {
            x: 1.0,
            y: 2.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: None,
        });
        document.add_stroke(0, moved);
        document.move_strokes(0, &[0], 10.0, 20.0);
        let point = document.pages()[0].strokes[0].points[0];
        assert_eq!((point.x, point.y), (11.0, 22.0));

        document.undo();
        let point = document.pages()[0].strokes[0].points[0];
        assert_eq!((point.x, point.y), (1.0, 2.0));
    }

    #[test]
    fn moving_by_nothing_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));
        document.move_strokes(0, &[0], 0.0, 0.0);
        document.undo();
        assert!(!document.can_undo());
    }

    #[test]
    fn document_needs_a_page() {
        assert!(Document::from_pages(Vec::new()).is_none());
        let document = Document::from_pages(vec![Page::new(PageSize::A4)]).unwrap();
        assert_eq!(document.pages().len(), 1);
        assert!(!document.can_undo());
    }

    #[test]
    fn backgrounds_must_refer_to_an_attached_pdf() {
        let mut page = Page::new(PageSize::A4);
        page.background = Some(Background { pdf: 0, page: 3 });
        assert!(Document::from_parts(vec![page.clone()], Vec::new()).is_none());

        let pdf: Arc<[u8]> = Arc::from(&b"%PDF"[..]);
        let document = Document::from_parts(vec![page], vec![pdf]).unwrap();
        assert_eq!(document.pdfs().len(), 1);
    }

    #[test]
    fn added_pages_have_no_background() {
        let mut page = Page::new(PageSize::A4);
        page.background = Some(Background { pdf: 0, page: 0 });
        let pdf: Arc<[u8]> = Arc::from(&b"%PDF"[..]);
        let mut document = Document::from_parts(vec![page], vec![pdf]).unwrap();
        let added = document.add_page();
        assert_eq!(document.pages()[added].background, None);
    }

    fn text_box(markdown: &str) -> TextBox {
        TextBox {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            markdown: markdown.to_owned(),
            layer: 0,
        }
    }

    #[test]
    fn text_boxes_can_be_added_edited_and_removed_with_undo() {
        let mut document = Document::new(PageSize::A4);
        let index = document.add_text(0, text_box("# Title"));
        document.set_text(0, index, text_box("# Better title"));
        assert_eq!(document.pages()[0].texts[0].markdown, "# Better title");

        document.undo();
        assert_eq!(document.pages()[0].texts[0].markdown, "# Title");
        document.redo();
        document.remove_text(0, index);
        assert!(document.pages()[0].texts.is_empty());

        document.undo();
        assert_eq!(document.pages()[0].texts[0].markdown, "# Better title");
        document.undo();
        document.undo();
        assert!(document.pages()[0].texts.is_empty());
    }

    #[test]
    fn setting_the_same_text_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.add_text(0, text_box("same"));
        document.set_text(0, 0, text_box("same"));
        document.undo();
        assert!(!document.can_undo());
    }
}
