//! Documents and their pages.
//!
//! Positions and sizes on a page are in points (1/72 inch), the unit PDF
//! uses, so imported PDF pages and exported files line up without
//! conversion. The origin is the top left corner of the page.

use std::sync::Arc;

use crate::{Paper, Stroke, Transform};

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

    /// Whether a page may have this size: both sides positive and at most
    /// `MAX_SIDE`. Documents and files hold no other sizes.
    pub fn is_valid(&self) -> bool {
        [self.width, self.height]
            .iter()
            .all(|side| side.is_finite() && *side > 0.0 && *side <= Self::MAX_SIDE)
    }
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
    /// Size of normal text in points; headings, code and formulas grow
    /// with it.
    pub size: f32,
    pub markdown: String,
    /// Index of the layer the text box is on, see `Document::layers`.
    pub layer: usize,
}

impl TextBox {
    /// The size of normal text in a new text box, in points.
    pub const DEFAULT_SIZE: f32 = 12.0;

    /// Smallest and largest text a text box may have, in points.
    pub const SIZES: std::ops::RangeInclusive<f32> = 4.0..=144.0;

    /// Longest Markdown a text box may hold, in bytes. Files with longer
    /// text are not loaded, so the app keeps text within it.
    pub const MAX_LENGTH: usize = 1024 * 1024;
}

/// A picture on a page, stored as PNG inside the notebook. The app turns
/// pictures of any other format into PNG before they get here.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageBox {
    /// Top left corner, in points on the page.
    pub x: f32,
    pub y: f32,
    /// Size in points. Resizing keeps the picture's proportions, which is up
    /// to the app.
    pub width: f32,
    pub height: f32,
    /// How far the picture is turned about its middle, in radians;
    /// positive turns clockwise on the page.
    pub angle: f32,
    /// How much the picture is sheared sideways before it is turned: a
    /// point moves right by `skew` points per point it lies below the
    /// middle. 0 for none.
    pub skew: f32,
    /// The PNG file. Shared, since undo keeps copies of the box.
    pub png: std::sync::Arc<[u8]>,
}

impl ImageBox {
    /// Largest PNG a notebook takes, in bytes. Files with larger pictures
    /// are not loaded, so the app keeps pictures within it.
    pub const MAX_BYTES: usize = 32 * 1024 * 1024;

    /// The middle of the picture, which it turns about.
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// The corners as they lie on the page, turned: top left, top right,
    /// bottom right, bottom left.
    pub fn corners(&self) -> [(f32, f32); 4] {
        let (cx, cy) = self.center();
        let (half_w, half_h) = (self.width / 2.0, self.height / 2.0);
        let (sin, cos) = self.angle.sin_cos();
        [
            (-half_w, -half_h),
            (half_w, -half_h),
            (half_w, half_h),
            (-half_w, half_h),
        ]
        .map(|(dx, dy)| (dx + self.skew * dy, dy))
        .map(|(dx, dy)| (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos))
    }

    /// The largest shear a picture may have, in either direction.
    pub const MAX_SKEW: f32 = 4.0;

    /// Whether the place, size, angle and shear are finite and the size
    /// positive.
    pub fn is_valid(&self) -> bool {
        [
            self.x,
            self.y,
            self.width,
            self.height,
            self.angle,
            self.skew,
        ]
        .iter()
        .all(|value| value.is_finite())
            && self.skew.abs() <= Self::MAX_SKEW
            && self.width > 0.0
            && self.height > 0.0
            && !self.png.is_empty()
            && self.png.len() <= Self::MAX_BYTES
    }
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

impl Layer {
    /// Longest name a layer may have, in bytes. Files with longer names
    /// are not loaded, so the app keeps names within it.
    pub const MAX_NAME_LENGTH: usize = 1024;

    fn is_valid(&self) -> bool {
        self.name
            .as_ref()
            .is_none_or(|name| name.len() <= Self::MAX_NAME_LENGTH)
    }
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
    /// The point of the page at its top left corner, in points. (0, 0),
    /// except on an endless page that grew to the left or upwards.
    pub origin: (f32, f32),
    pub size: PageSize,
    pub paper: Paper,
    pub background: Option<Background>,
    /// Pictures, drawn below the strokes and text.
    pub images: Vec<ImageBox>,
    /// Text boxes, drawn above the strokes.
    pub texts: Vec<TextBox>,
    /// Strokes in the order they were drawn; later ones are on top.
    pub strokes: Vec<Stroke>,
    /// An endless page reaches in every direction, like a whiteboard.
    /// Its content may lie at negative coordinates; its origin and size
    /// are the part the view lays out, see `Document::set_extent`.
    pub endless: bool,
    /// Bookmarked pages are listed for quick access.
    pub bookmarked: bool,
    /// Tags to find the page by, see [`clean_tags`].
    pub tags: Vec<String>,
    /// Names the page for links, and stays when the page is moved or its
    /// notebook renamed. Random, so it is also unique across notebooks;
    /// see [`new_page_id`].
    pub id: u64,
}

/// A new random page id, never 0. Not secret, only unlikely to repeat: it
/// mixes the random keys of the standard library's hasher, the time and a
/// counter.
pub fn new_page_id() -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    hasher.write_u128(nanos);
    hasher.finish().max(1)
}

/// Most tags a page may have, and the longest tag in characters.
pub const MAX_TAGS: usize = 16;
pub const MAX_TAG_LENGTH: usize = 40;

/// `tags` as a page keeps them: without a leading `#`, spaces inside turned
/// into `-`, empty ones and repeats (ignoring case) dropped, too long ones
/// shortened and no more than [`MAX_TAGS`].
pub fn clean_tags<S: AsRef<str>>(tags: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut cleaned: Vec<String> = Vec::new();
    for tag in tags {
        let words: Vec<&str> = tag
            .as_ref()
            .trim()
            .trim_start_matches('#')
            .split_whitespace()
            .collect();
        let tag: String = words.join("-").chars().take(MAX_TAG_LENGTH).collect();
        let repeated = cleaned
            .iter()
            .any(|kept| kept.to_lowercase() == tag.to_lowercase());
        if !tag.is_empty() && !repeated && cleaned.len() < MAX_TAGS {
            cleaned.push(tag);
        }
    }
    cleaned
}

impl Page {
    /// Creates an empty page of blank paper.
    pub fn new(size: PageSize) -> Self {
        Self {
            tags: Vec::new(),
            id: new_page_id(),
            origin: (0.0, 0.0),
            size,
            paper: Paper::Blank,
            background: None,
            images: Vec::new(),
            texts: Vec::new(),
            strokes: Vec::new(),
            endless: false,
            bookmarked: false,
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
        /// The new page's id, see `Page::id`. Part of the change, so
        /// undoing and redoing give the page the same id.
        id: u64,
    },
    /// A page was inserted at `index`, with everything on it: from a
    /// template, for example.
    InsertPage { index: usize, page: Page },
    /// The page at `index` was removed, with everything on it.
    RemovePage { index: usize, page: Page },
    /// A stroke was added on top of `page`.
    AddStroke { page: usize, stroke: Stroke },
    /// The stroke at `index` on `page` changed from `before` to `after`:
    /// the points and shape of a shape that was adjusted.
    EditStroke {
        page: usize,
        index: usize,
        before: Stroke,
        after: Stroke,
    },
    /// The strokes, pictures and text boxes at these indices on `page` were
    /// moved by (`dx`, `dy`). Indices are ascending.
    MoveItems {
        page: usize,
        strokes: Vec<usize>,
        images: Vec<usize>,
        texts: Vec<usize>,
        dx: f32,
        dy: f32,
    },
    /// The strokes and text boxes at these indices on `page` were scaled
    /// and moved by `transform`. Each comes as it was before, so undo puts
    /// it back exactly and redo scales it anew. Indices are ascending. A
    /// move alone is a `MoveItems`, which is much smaller.
    ScaleItems {
        page: usize,
        strokes: Vec<(usize, Stroke)>,
        images: Vec<(usize, ImageBox)>,
        texts: Vec<(usize, TextBox)>,
        transform: Transform,
    },
    /// Strokes, pictures and text boxes were removed from `page` together. Each comes
    /// with the index it had, in ascending order, so they can be put back
    /// in their place.
    RemoveItems {
        page: usize,
        strokes: Vec<(usize, Stroke)>,
        images: Vec<(usize, ImageBox)>,
        texts: Vec<(usize, TextBox)>,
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
    /// The tags of `page` changed from `before` to `after`.
    SetTags {
        page: usize,
        before: Vec<String>,
        after: Vec<String>,
    },
    /// A picture was added at the end of `page`'s pictures.
    AddImage { page: usize, image: ImageBox },
    /// The picture at `index` on `page` changed from `before` to `after`:
    /// its place or size.
    EditImage {
        page: usize,
        index: usize,
        before: ImageBox,
        after: ImageBox,
    },
    /// The picture at `index` on `page` was removed.
    RemoveImage {
        page: usize,
        index: usize,
        image: ImageBox,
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
    /// Strokes or text on the page at this index changed.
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
    /// page starts as large as `page_size`; the view lets it grow.
    pub fn with_page(page_size: PageSize, paper: Paper, endless: bool) -> Self {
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
    /// come from, with an empty history. Returns `None` without pages, if
    /// a page has a size that is not valid, or if a background refers to a
    /// PDF that is not there.
    pub fn from_parts(pages: Vec<Page>, pdfs: Vec<Arc<[u8]>>) -> Option<Self> {
        let backgrounds_exist = pages
            .iter()
            .filter_map(|page| page.background)
            .all(|background| background.pdf < pdfs.len());
        let sizes_valid = pages.iter().all(|page| page.size.is_valid());
        if pages.is_empty() || !backgrounds_exist || !sizes_valid {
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

    /// A copy of the pages, attached PDFs and layers, without the undo
    /// history: what saving and exporting need.
    pub fn without_history(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            pdfs: self.pdfs.clone(),
            layers: self.layers.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            steps: None,
        }
    }

    /// The layers, from bottom to top.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Whether what lies on the layer at `index` is drawn.
    pub fn layer_shown(&self, index: usize) -> bool {
        shown(&self.layers, index)
    }

    /// Most layers a document may have. Files with more are not loaded.
    pub const MAX_LAYERS: usize = 1024;

    /// Adds an empty, visible layer on top and returns its index, or
    /// `None` if there are `MAX_LAYERS` already.
    pub fn add_layer(&mut self) -> Option<usize> {
        if self.layers.len() >= Self::MAX_LAYERS {
            return None;
        }
        self.record(Change::AddLayer {
            layer: Layer::default(),
        });
        Some(self.layers.len() - 1)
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
    /// Panics if there is no such layer, or the name is longer than
    /// `Layer::MAX_NAME_LENGTH`.
    pub fn set_layer(&mut self, index: usize, layer: Layer) {
        assert!(layer.is_valid(), "layer name too long");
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
    /// endless too.
    pub fn add_page(&mut self) -> usize {
        let last = self.pages.last().expect("a document has a page");
        let (size, paper, endless) = (last.size, last.paper, last.endless);
        self.record(Change::AddPage {
            size,
            paper,
            endless,
            id: new_page_id(),
        });
        self.pages.len() - 1
    }

    /// Inserts a copy of `template` as a page at `index` (at the end if
    /// that is past it) and returns its index. The copy gets an id of its
    /// own and no bookmark; everything else stays, so a template can hold
    /// paper, text and pictures.
    pub fn insert_page_from(&mut self, index: usize, template: &Page) -> usize {
        let index = index.min(self.pages.len());
        let page = Page {
            id: new_page_id(),
            bookmarked: false,
            ..template.clone()
        };
        self.record(Change::InsertPage { index, page });
        index
    }

    /// Replaces the tags of the page at `page` by `tags`, cleaned as
    /// [`clean_tags`] says, as one change. Does nothing if they are the
    /// same.
    ///
    /// Panics if there is no such page.
    pub fn set_tags<S: AsRef<str>>(&mut self, page: usize, tags: impl IntoIterator<Item = S>) {
        let after = clean_tags(tags);
        let before = self.pages[page].tags.clone();
        if before != after {
            self.record(Change::SetTags {
                page,
                before,
                after,
            });
        }
    }

    /// The index of the page with `id`, if this document has it.
    pub fn page_by_id(&self, id: u64) -> Option<usize> {
        self.pages.iter().position(|page| page.id == id)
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

    /// Replaces the stroke at `index` on the page at `page` with `stroke`,
    /// as one change. Does nothing if they are the same.
    ///
    /// Panics if there is no such page or stroke.
    pub fn set_stroke(&mut self, page: usize, index: usize, stroke: Stroke) {
        let before = self.pages[page].strokes[index].clone();
        if before != stroke {
            self.record(Change::EditStroke {
                page,
                index,
                before,
                after: stroke,
            });
        }
    }

    /// Moves the strokes, pictures and text boxes at these indices on the page at
    /// `page` by (`dx`, `dy`) points, as one change. Indices may come in any
    /// order; duplicates count once. Does nothing if both are empty or the
    /// distance is zero.
    ///
    /// Panics if there is no such page, stroke or text box.
    pub fn move_items(
        &mut self,
        page: usize,
        strokes: &[usize],
        images: &[usize],
        texts: &[usize],
        dx: f32,
        dy: f32,
    ) {
        fn checked(indices: &[usize], count: usize) -> Vec<usize> {
            let mut indices = indices.to_vec();
            indices.sort_unstable();
            indices.dedup();
            assert!(indices.iter().all(|&index| index < count), "no such item");
            indices
        }
        let strokes = checked(strokes, self.pages[page].strokes.len());
        let images = checked(images, self.pages[page].images.len());
        let texts = checked(texts, self.pages[page].texts.len());
        if (strokes.is_empty() && images.is_empty() && texts.is_empty()) || (dx == 0.0 && dy == 0.0)
        {
            return;
        }
        self.record(Change::MoveItems {
            page,
            strokes,
            images,
            texts,
            dx,
            dy,
        });
    }

    /// Scales and moves the strokes, pictures and text boxes at these indices on the
    /// page at `page` by `transform`, as one change: a selection that was
    /// resized. Indices may come in any order; duplicates count once. Does
    /// nothing if both are empty or `transform` changes nothing. A move
    /// alone is cheaper as `move_items`.
    ///
    /// Panics if there is no such page, stroke or text box, or `transform`
    /// is not valid.
    pub fn scale_items(
        &mut self,
        page: usize,
        strokes: &[usize],
        images: &[usize],
        texts: &[usize],
        transform: Transform,
    ) {
        assert!(
            transform.is_valid(),
            "{transform:?} is not a valid transform"
        );
        let strokes = taken(&self.pages[page].strokes, strokes);
        let images = taken(&self.pages[page].images, images);
        let texts = taken(&self.pages[page].texts, texts);
        if (strokes.is_empty() && images.is_empty() && texts.is_empty())
            || (transform.scale == 1.0 && transform.offset == (0.0, 0.0))
        {
            return;
        }
        self.record(Change::ScaleItems {
            page,
            strokes,
            images,
            texts,
            transform,
        });
    }

    /// Removes the strokes, pictures and text boxes at these indices from the page at
    /// `page`, as one change. Indices may come in any order; duplicates
    /// count once. Does nothing if both are empty.
    ///
    /// Panics if there is no such page, stroke or text box.
    pub fn remove_items(
        &mut self,
        page: usize,
        strokes: &[usize],
        images: &[usize],
        texts: &[usize],
    ) {
        let strokes = taken(&self.pages[page].strokes, strokes);
        let images = taken(&self.pages[page].images, images);
        let texts = taken(&self.pages[page].texts, texts);
        if strokes.is_empty() && images.is_empty() && texts.is_empty() {
            return;
        }
        self.record(Change::RemoveItems {
            page,
            strokes,
            images,
            texts,
        });
    }

    /// Adds `text` to the page at `page` and returns its index.
    ///
    /// Panics if there is no such page, or the text is longer than
    /// `TextBox::MAX_LENGTH`.
    pub fn add_text(&mut self, page: usize, text: TextBox) -> usize {
        assert!(page < self.pages.len(), "no page {page}");
        assert!(text.markdown.len() <= TextBox::MAX_LENGTH, "text too long");
        self.record(Change::AddText { page, text });
        self.pages[page].texts.len() - 1
    }

    /// Replaces the text box at `index` on the page at `page` with `text`,
    /// as one change. Does nothing if they are the same.
    ///
    /// Panics if there is no such page or text box, or the text is longer
    /// than `TextBox::MAX_LENGTH`.
    pub fn set_text(&mut self, page: usize, index: usize, text: TextBox) {
        assert!(text.markdown.len() <= TextBox::MAX_LENGTH, "text too long");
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

    /// Adds `image` to the page at `page` and returns its index.
    ///
    /// Panics if there is no such page or the image is not valid, see
    /// [`ImageBox::is_valid`].
    pub fn add_image(&mut self, page: usize, image: ImageBox) -> usize {
        assert!(page < self.pages.len(), "no page {page}");
        assert!(image.is_valid(), "invalid image");
        self.record(Change::AddImage { page, image });
        self.pages[page].images.len() - 1
    }

    /// Replaces the picture at `index` on the page at `page` with `image`,
    /// as one change. Does nothing if they are the same.
    ///
    /// Panics if there is no such page or picture, or the image is not
    /// valid.
    pub fn set_image(&mut self, page: usize, index: usize, image: ImageBox) {
        assert!(image.is_valid(), "invalid image");
        let before = self.pages[page].images[index].clone();
        if before != image {
            self.record(Change::EditImage {
                page,
                index,
                before,
                after: image,
            });
        }
    }

    /// Removes the picture at `index` from the page at `page`.
    ///
    /// Panics if there is no such page or picture.
    pub fn remove_image(&mut self, page: usize, index: usize) {
        let image = self.pages[page].images[index].clone();
        self.record(Change::RemoveImage { page, index, image });
    }

    /// Sets the part of the endless page at `page` the view lays out: its
    /// top left corner `origin` and its `size`, in points. Only room, not
    /// content: nothing to undo. Returns whether the page changed; pages
    /// that are not endless, and invalid extents, are left as they are.
    ///
    /// Panics if there is no such page.
    pub fn set_extent(&mut self, page: usize, origin: (f32, f32), size: PageSize) -> bool {
        let page = &mut self.pages[page];
        let valid = origin.0.is_finite() && origin.1.is_finite() && size.is_valid();
        if !page.endless || !valid || (page.origin, page.size) == (origin, size) {
            return false;
        }
        page.origin = origin;
        page.size = size;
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
        let image_count = |index: usize| page(index).map_or(0, |page| page.images.len());
        match change {
            Change::AddPage { size, .. } => size.is_valid(),
            Change::SetTags {
                page: index,
                before,
                after,
            } => {
                *index < page_count
                    && *before == self.pages[*index].tags
                    && *after == clean_tags(after)
            }
            Change::InsertPage { index, page } => {
                *index <= page_count
                    && page.size.is_valid()
                    && page.origin.0.is_finite()
                    && page.origin.1.is_finite()
                    && page
                        .background
                        .is_none_or(|background| background.pdf < self.pdfs.len())
                    && page
                        .strokes
                        .iter()
                        .all(|stroke| stroke.layer < self.layers.len())
                    && page.texts.iter().all(|text| text.layer < self.layers.len())
                    && page.images.iter().all(ImageBox::is_valid)
                    && page.tags == clean_tags(&page.tags)
            }
            Change::RemovePage { index, page } => {
                *index < page_count
                    && page_count > 1
                    && page.size.is_valid()
                    && page.origin.0.is_finite()
                    && page.origin.1.is_finite()
                    && page
                        .background
                        .is_none_or(|background| background.pdf < self.pdfs.len())
                    && page
                        .strokes
                        .iter()
                        .all(|stroke| stroke.layer < self.layers.len())
                    && page.texts.iter().all(|text| text.layer < self.layers.len())
                    && page.images.iter().all(ImageBox::is_valid)
            }
            Change::AddStroke {
                page: index,
                stroke,
            } => *index < page_count && stroke.layer < self.layers.len(),
            Change::AddText { page: index, text } => {
                *index < page_count && text.layer < self.layers.len()
            }
            Change::AddImage { page: index, image } => *index < page_count && image.is_valid(),
            Change::EditImage {
                page, index, after, ..
            } => *index < image_count(*page) && after.is_valid(),
            Change::RemoveImage { page, index, .. } => *index < image_count(*page),
            Change::SetBookmark { page: index, .. } => *index < page_count,
            Change::AddLayer { layer } => self.layers.len() < Self::MAX_LAYERS && layer.is_valid(),
            Change::RemoveLayer { index, .. } => {
                self.layers.len() > 1 && *index < self.layers.len() && self.layer_is_empty(*index)
            }
            Change::SetLayer { index, after, .. } => *index < self.layers.len() && after.is_valid(),
            Change::SwapLayers { lower } => lower + 1 < self.layers.len(),
            Change::MoveItems {
                page,
                strokes,
                images,
                texts,
                dx,
                dy,
            } => {
                *page < page_count
                    && !(strokes.is_empty() && images.is_empty() && texts.is_empty())
                    && dx.is_finite()
                    && dy.is_finite()
                    && (*dx != 0.0 || *dy != 0.0)
                    && ascending_below(strokes.iter().copied(), stroke_count(*page))
                    && ascending_below(images.iter().copied(), image_count(*page))
                    && ascending_below(texts.iter().copied(), text_count(*page))
                    && {
                        // Far enough, a move would leave numbers that are
                        // not finite, which the file could not hold.
                        let moved = Transform::moving((*dx, *dy));
                        let content = &self.pages[*page];
                        strokes
                            .iter()
                            .all(|&index| is_finite_stroke(&moved.stroke(&content.strokes[index])))
                            && images
                                .iter()
                                .all(|&index| is_finite_image(&moved.image(&content.images[index])))
                            && texts
                                .iter()
                                .all(|&index| is_finite_text(&moved.text(&content.texts[index])))
                    }
            }
            Change::EditStroke {
                page,
                index,
                before,
                after,
            } => {
                *index < stroke_count(*page)
                    && before.layer < self.layers.len()
                    && after.layer < self.layers.len()
                    && is_finite_stroke(after)
            }
            Change::EditText { page, index, .. } | Change::RemoveText { page, index, .. } => {
                *index < text_count(*page)
            }
            Change::ScaleItems {
                page,
                strokes,
                images,
                texts,
                transform,
            } => {
                let layers = self.layers.len();
                *page < page_count
                    && transform.is_valid()
                    && !(strokes.is_empty() && images.is_empty() && texts.is_empty())
                    && ascending_below(strokes.iter().map(|item| item.0), stroke_count(*page))
                    && ascending_below(images.iter().map(|item| item.0), image_count(*page))
                    && ascending_below(texts.iter().map(|item| item.0), text_count(*page))
                    && images
                        .iter()
                        .all(|(_, image)| is_finite_image(&transform.image(image)))
                    && strokes.iter().all(|(_, stroke)| {
                        stroke.layer < layers && is_finite_stroke(&transform.stroke(stroke))
                    })
                    && texts.iter().all(|(_, text)| {
                        text.layer < layers && is_finite_text(&transform.text(text))
                    })
            }
            Change::RemoveItems {
                page,
                strokes,
                images,
                texts,
            } => {
                let layers = self.layers.len();
                *page < page_count
                    && !(strokes.is_empty() && images.is_empty() && texts.is_empty())
                    && ascending_below(strokes.iter().map(|item| item.0), stroke_count(*page))
                    && ascending_below(images.iter().map(|item| item.0), image_count(*page))
                    && ascending_below(texts.iter().map(|item| item.0), text_count(*page))
                    && images.iter().all(|(_, image)| image.is_valid())
                    && strokes.iter().all(|(_, stroke)| stroke.layer < layers)
                    && texts.iter().all(|(_, text)| text.layer < layers)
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

    fn apply(&mut self, change: &Change) -> Changed {
        match change {
            Change::AddPage {
                size,
                paper,
                endless,
                id,
            } => {
                let mut page = Page::new(*size);
                page.paper = *paper;
                page.endless = *endless;
                page.id = *id;
                self.pages.push(page);
                Changed::PageAdded(self.pages.len() - 1)
            }
            Change::InsertPage { index, page } => {
                self.pages.insert(*index, page.clone());
                Changed::PageAdded(*index)
            }
            Change::SetTags { page, after, .. } => {
                self.pages[*page].tags = after.clone();
                Changed::Page(*page)
            }
            Change::RemovePage { index, .. } => {
                self.pages.remove(*index);
                Changed::PageRemoved(*index)
            }
            Change::AddStroke { page, stroke } => {
                self.pages[*page].strokes.push(stroke.clone());
                Changed::Page(*page)
            }
            Change::MoveItems {
                page,
                strokes,
                images,
                texts,
                dx,
                dy,
            } => {
                self.shift(*page, strokes, images, texts, *dx, *dy);
                Changed::Page(*page)
            }
            Change::ScaleItems {
                page,
                strokes,
                images,
                texts,
                transform,
            } => {
                let page_content = &mut self.pages[*page];
                for (index, before) in strokes {
                    page_content.strokes[*index] = transform.stroke(before);
                }
                for (index, before) in images {
                    page_content.images[*index] = transform.image(before);
                }
                for (index, before) in texts {
                    page_content.texts[*index] = transform.text(before);
                }
                Changed::Page(*page)
            }
            Change::RemoveItems {
                page,
                strokes,
                images,
                texts,
            } => {
                // From the back, so the remaining indices stay valid.
                let page_content = &mut self.pages[*page];
                for (index, _) in strokes.iter().rev() {
                    page_content.strokes.remove(*index);
                }
                for (index, _) in images.iter().rev() {
                    page_content.images.remove(*index);
                }
                for (index, _) in texts.iter().rev() {
                    page_content.texts.remove(*index);
                }
                Changed::Page(*page)
            }
            Change::AddText { page, text } => {
                self.pages[*page].texts.push(text.clone());
                Changed::Page(*page)
            }
            Change::EditStroke {
                page, index, after, ..
            } => {
                self.pages[*page].strokes[*index] = after.clone();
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
            Change::AddImage { page, image } => {
                self.pages[*page].images.push(image.clone());
                Changed::Page(*page)
            }
            Change::EditImage {
                page, index, after, ..
            } => {
                self.pages[*page].images[*index] = after.clone();
                Changed::Page(*page)
            }
            Change::RemoveImage { page, index, .. } => {
                self.pages[*page].images.remove(*index);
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
            Change::InsertPage { index, .. } => {
                self.pages.remove(*index);
                Changed::PageRemoved(*index)
            }
            Change::SetTags { page, before, .. } => {
                self.pages[*page].tags = before.clone();
                Changed::Page(*page)
            }
            Change::RemovePage { index, page } => {
                self.pages.insert(*index, page.clone());
                Changed::PageAdded(*index)
            }
            Change::AddStroke { page, .. } => {
                self.pages[*page].strokes.pop();
                Changed::Page(*page)
            }
            Change::MoveItems {
                page,
                strokes,
                images,
                texts,
                dx,
                dy,
            } => {
                self.shift(*page, strokes, images, texts, -dx, -dy);
                Changed::Page(*page)
            }
            Change::ScaleItems {
                page,
                strokes,
                images,
                texts,
                ..
            } => {
                let page_content = &mut self.pages[*page];
                for (index, before) in strokes {
                    page_content.strokes[*index] = before.clone();
                }
                for (index, before) in images {
                    page_content.images[*index] = before.clone();
                }
                for (index, before) in texts {
                    page_content.texts[*index] = before.clone();
                }
                Changed::Page(*page)
            }
            Change::RemoveItems {
                page,
                strokes,
                images,
                texts,
            } => {
                // From the front, so each lands at its old index.
                let page_content = &mut self.pages[*page];
                for (index, stroke) in strokes {
                    page_content.strokes.insert(*index, stroke.clone());
                }
                for (index, image) in images {
                    page_content.images.insert(*index, image.clone());
                }
                for (index, text) in texts {
                    page_content.texts.insert(*index, text.clone());
                }
                Changed::Page(*page)
            }
            Change::AddText { page, .. } => {
                self.pages[*page].texts.pop();
                Changed::Page(*page)
            }
            Change::EditStroke {
                page,
                index,
                before,
                ..
            } => {
                self.pages[*page].strokes[*index] = before.clone();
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
            Change::AddImage { page, .. } => {
                self.pages[*page].images.pop();
                Changed::Page(*page)
            }
            Change::EditImage {
                page,
                index,
                before,
                ..
            } => {
                self.pages[*page].images[*index] = before.clone();
                Changed::Page(*page)
            }
            Change::RemoveImage { page, index, image } => {
                self.pages[*page].images.insert(*index, image.clone());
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

    /// Moves every point of the strokes at `strokes` and the corner of the
    /// text boxes at `texts` by (`dx`, `dy`).
    fn shift(
        &mut self,
        page: usize,
        strokes: &[usize],
        images: &[usize],
        texts: &[usize],
        dx: f32,
        dy: f32,
    ) {
        let page = &mut self.pages[page];
        for &index in strokes {
            let stroke = &mut page.strokes[index];
            for point in &mut stroke.points {
                point.x += dx;
                point.y += dy;
            }
            if let Some(shape) = &mut stroke.shape {
                shape.from = (shape.from.0 + dx, shape.from.1 + dy);
                shape.to = (shape.to.0 + dx, shape.to.1 + dy);
            }
        }
        for &index in images {
            let image = &mut page.images[index];
            image.x += dx;
            image.y += dy;
        }
        for &index in texts {
            let text = &mut page.texts[index];
            text.x += dx;
            text.y += dy;
        }
    }
}

/// Whether what lies on the layer at `index` of `layers` is drawn. Unknown
/// layers count as shown, so nothing vanishes by accident.
pub fn shown(layers: &[Layer], index: usize) -> bool {
    layers.get(index).is_none_or(|layer| layer.visible)
}

/// Whether every number of `stroke` is finite.
fn is_finite_stroke(stroke: &Stroke) -> bool {
    stroke.width.is_finite()
        && stroke.shape.is_none_or(|shape| {
            [shape.from.0, shape.from.1, shape.to.0, shape.to.1]
                .iter()
                .all(|number| number.is_finite())
        })
        && stroke
            .points
            .iter()
            .all(|point| point.x.is_finite() && point.y.is_finite())
}

/// Whether the place and size of `image` are finite.
fn is_finite_image(image: &ImageBox) -> bool {
    [
        image.x,
        image.y,
        image.width,
        image.height,
        image.angle,
        image.skew,
    ]
    .iter()
    .all(|value| value.is_finite())
}

/// Whether the place and width of `text` are finite.
fn is_finite_text(text: &TextBox) -> bool {
    text.x.is_finite() && text.y.is_finite() && text.width.is_finite()
}

/// The items at `indices`, each with its index, in ascending order and
/// each once.
///
/// Panics if there is no item at one of them.
fn taken<T: Clone>(items: &[T], indices: &[usize]) -> Vec<(usize, T)> {
    let mut indices = indices.to_vec();
    indices.sort_unstable();
    indices.dedup();
    indices
        .into_iter()
        .map(|index| (index, items[index].clone()))
        .collect()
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
    use crate::{Color, Shape, ShapeKind, StrokePoint};

    #[test]
    fn replaying_steps_rebuilds_document_and_history() {
        let start = Document::new(PageSize::A4);
        let mut original = start.clone();
        original.record_steps();
        original.add_stroke(0, stroke_down_to(100.0));
        original.add_page();
        original.add_stroke(1, stroke_down_to(200.0));
        original.remove_items(0, &[0], &[], &[]);
        original.undo();
        original.move_items(1, &[0], &[], &[], 5.0, 5.0);
        original.scale_items(
            1,
            &[0],
            &[],
            &[],
            Transform {
                about: (0.0, 0.0),
                scale: 2.0,
                offset: (1.0, 1.0),
            },
        );
        original.undo();
        original.redo();
        original.remove_items(1, &[0], &[], &[]);

        let mut copy = start;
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
    fn a_shape_follows_moving_and_scaling() {
        let mut document = Document::new(PageSize::A4);
        let mut stroke = stroke_down_to(100.0);
        stroke.shape = Some(Shape {
            kind: ShapeKind::Line,
            from: (10.0, 10.0),
            to: (20.0, 30.0),
        });
        document.add_stroke(0, stroke);
        document.move_items(0, &[0], &[], &[], 5.0, -5.0);
        let shape = document.pages()[0].strokes[0].shape.unwrap();
        assert_eq!((shape.from, shape.to), ((15.0, 5.0), (25.0, 25.0)));

        document.scale_items(
            0,
            &[0],
            &[],
            &[],
            Transform {
                about: (15.0, 5.0),
                scale: 2.0,
                offset: (0.0, 0.0),
            },
        );
        let shape = document.pages()[0].strokes[0].shape.unwrap();
        assert_eq!((shape.from, shape.to), ((15.0, 5.0), (35.0, 45.0)));
    }

    #[test]
    fn undo_and_redo_editing_a_stroke() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke_down_to(100.0));
        let before = document.pages()[0].strokes[0].clone();
        let mut after = before.clone();
        after.width = 9.0;
        document.set_stroke(0, 0, after.clone());
        // Setting the same stroke again records nothing.
        document.set_stroke(0, 0, after.clone());
        assert_eq!(document.pages()[0].strokes[0], after);
        document.undo();
        assert_eq!(document.pages()[0].strokes[0], before);
        document.redo();
        assert_eq!(document.pages()[0].strokes[0], after);
        document.undo();
        document.undo();
        assert!(document.pages()[0].strokes.is_empty());
    }

    #[test]
    fn steps_that_do_not_fit_change_nothing() {
        let start = Document::new(PageSize::A4);
        let mut document = start.clone();
        let stroke = stroke_down_to(100.0);
        let bad = [
            Step::Change(Change::AddStroke {
                page: 3,
                stroke: stroke.clone(),
            }),
            Step::Change(Change::RemoveItems {
                page: 0,
                strokes: vec![(0, stroke)],
                images: Vec::new(),
                texts: Vec::new(),
            }),
            Step::Change(Change::ScaleItems {
                page: 0,
                strokes: Vec::new(),
                images: Vec::new(),
                texts: Vec::new(),
                transform: Transform::moving((1.0, 0.0)),
            }),
            Step::Change(Change::MoveItems {
                page: 0,
                strokes: vec![0],
                images: Vec::new(),
                texts: Vec::new(),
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
                id: 1,
            }),
            Step::Undo,
            Step::Redo,
        ];
        for step in bad {
            assert_eq!(document.replay(step), Err(StepDoesNotFit));
        }
        assert_eq!(document, start);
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
        let top = document.add_layer().unwrap();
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
        document.add_layer().unwrap();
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
        document.add_layer().unwrap();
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
        document.add_layer().unwrap();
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
    fn writing_does_not_change_the_extent_of_an_endless_page() {
        let mut document = Document::with_page(PageSize::A4, Paper::Lined, true);
        document.add_stroke(0, stroke_down_to(2_000.0));
        assert_eq!(document.pages()[0].origin, (0.0, 0.0));
        assert_eq!(document.pages()[0].size, PageSize::A4);
    }

    #[test]
    fn the_view_sets_the_extent_of_an_endless_page() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        let size = PageSize {
            width: 3_000.0,
            height: 2_000.0,
        };
        assert!(document.set_extent(0, (-1_000.0, -500.0), size));
        assert_eq!(document.pages()[0].origin, (-1_000.0, -500.0));
        assert_eq!(document.pages()[0].size, size);
        // Room, not content.
        assert!(!document.can_undo());
        // The same again changes nothing.
        assert!(!document.set_extent(0, (-1_000.0, -500.0), size));
    }

    #[test]
    fn invalid_extents_and_normal_pages_are_left_as_they_are() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        let huge = PageSize {
            width: PageSize::MAX_SIDE + 1.0,
            height: 100.0,
        };
        assert!(!document.set_extent(0, (0.0, 0.0), huge));
        assert!(!document.set_extent(0, (f32::NAN, 0.0), PageSize::LETTER));
        assert_eq!(document.pages()[0].size, PageSize::A4);

        let mut normal = Document::new(PageSize::A4);
        assert!(!normal.set_extent(0, (-10.0, 0.0), PageSize::LETTER));
        assert_eq!(normal.pages()[0].size, PageSize::A4);
    }

    #[test]
    fn page_after_an_endless_page_is_endless() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        let index = document.add_page();
        let page = &document.pages()[index];
        assert!(page.endless);
        assert_eq!(page.origin, (0.0, 0.0));
        assert_eq!(page.size, PageSize::A4);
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
        document.remove_items(0, &[3, 1, 1], &[], &[]);
        assert_eq!(widths(&document, 0), [1.0, 3.0]);

        document.undo();
        assert_eq!(widths(&document, 0), [1.0, 2.0, 3.0, 4.0]);
        document.redo();
        assert_eq!(widths(&document, 0), [1.0, 3.0]);
    }

    #[test]
    fn removing_nothing_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.remove_items(0, &[], &[], &[]);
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
    fn moving_items_and_undo() {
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
        document.add_text(
            0,
            TextBox {
                x: 5.0,
                y: 6.0,
                width: 100.0,
                size: TextBox::DEFAULT_SIZE,
                markdown: "Hi".to_owned(),
                layer: 0,
            },
        );
        document.move_items(0, &[0], &[], &[0, 0], 10.0, 20.0);
        let point = document.pages()[0].strokes[0].points[0];
        assert_eq!((point.x, point.y), (11.0, 22.0));
        let text = &document.pages()[0].texts[0];
        assert_eq!((text.x, text.y), (15.0, 26.0));

        // One undo puts both back.
        document.undo();
        let point = document.pages()[0].strokes[0].points[0];
        assert_eq!((point.x, point.y), (1.0, 2.0));
        let text = &document.pages()[0].texts[0];
        assert_eq!((text.x, text.y), (5.0, 6.0));
    }

    #[test]
    fn moving_by_nothing_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));
        document.undo();
        document.redo();
        document.move_items(0, &[0], &[], &[], 0.0, 0.0);
        document.undo();
        assert!(!document.can_undo());
    }

    #[test]
    fn scaling_items_and_undo() {
        let mut document = Document::new(PageSize::A4);
        let mut scaled = stroke(1.0);
        scaled.push(crate::StrokePoint {
            x: 1.0,
            y: 2.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: Some((0.0, 0.0)),
        });
        document.add_stroke(0, scaled.clone());
        let text = TextBox {
            x: 5.0,
            y: 5.0,
            width: 100.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: "Hi".to_owned(),
            layer: 0,
        };
        document.add_text(0, text.clone());
        let transform = Transform {
            about: (1.0, 2.0),
            scale: 2.0,
            offset: (10.0, 0.0),
        };
        document.scale_items(0, &[0, 0], &[], &[0], transform);
        let after = (transform.stroke(&scaled), transform.text(&text));
        assert_eq!(document.pages()[0].strokes[0], after.0);
        assert_eq!(document.pages()[0].texts[0], after.1);

        // One undo puts both back exactly.
        document.undo();
        assert_eq!(document.pages()[0].strokes[0], scaled);
        assert_eq!(document.pages()[0].texts[0], text);
        document.redo();
        assert_eq!(document.pages()[0].strokes[0], after.0);
        assert_eq!(document.pages()[0].texts[0], after.1);
    }

    #[test]
    fn scaling_by_nothing_is_not_a_change() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));
        document.undo();
        document.redo();
        document.scale_items(0, &[0], &[], &[], Transform::moving((0.0, 0.0)));
        document.undo();
        assert!(!document.can_undo());
    }

    #[test]
    #[should_panic(expected = "is not a valid transform")]
    fn scaling_by_zero_panics() {
        let mut document = Document::new(PageSize::A4);
        document.add_stroke(0, stroke(1.0));
        let transform = Transform {
            scale: 0.0,
            ..Transform::moving((0.0, 0.0))
        };
        document.scale_items(0, &[0], &[], &[], transform);
    }

    #[test]
    fn strokes_and_text_boxes_are_removed_and_come_back_together() {
        let mut document = Document::new(PageSize::A4);
        for width in [1.0, 2.0, 3.0] {
            document.add_stroke(0, stroke(width));
        }
        let text = |markdown: &str| TextBox {
            x: 0.0,
            y: 0.0,
            width: 50.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: markdown.to_owned(),
            layer: 0,
        };
        document.add_text(0, text("a"));
        document.add_text(0, text("b"));
        let before = document.pages()[0].clone();
        document.remove_items(0, &[2, 0], &[], &[0]);
        assert_eq!(widths(&document, 0), [2.0]);
        assert_eq!(document.pages()[0].texts, [text("b")]);
        document.undo();
        assert_eq!(document.pages()[0], before);
    }

    #[test]
    fn a_copy_without_history_keeps_the_layers() {
        let mut document = Document::new(PageSize::A4);
        let layer = document.add_layer().unwrap();
        let hidden = Layer {
            name: Some("Sketch".to_owned()),
            visible: false,
        };
        document.set_layer(layer, hidden.clone());
        let copy = document.without_history();
        assert_eq!(copy.layers(), [Layer::default(), hidden]);
        assert_eq!(copy.pages(), document.pages());
        assert!(!copy.can_undo());
    }

    #[test]
    fn pages_of_a_size_that_is_not_valid_make_no_document() {
        for size in [
            PageSize {
                width: 0.0,
                height: 100.0,
            },
            PageSize {
                width: PageSize::MAX_SIDE * 2.0,
                height: 100.0,
            },
        ] {
            assert!(Document::from_pages(vec![Page::new(size)]).is_none());
        }
    }

    #[test]
    fn layers_stop_at_the_most_a_file_may_hold() {
        let mut document = Document::new(PageSize::A4);
        while document.layers().len() < Document::MAX_LAYERS {
            document.add_layer().unwrap();
        }
        assert_eq!(document.add_layer(), None);
    }

    #[test]
    fn a_step_with_a_layer_name_too_long_does_not_fit() {
        let mut document = Document::new(PageSize::A4);
        let long = Layer {
            name: Some("x".repeat(Layer::MAX_NAME_LENGTH + 1)),
            visible: true,
        };
        let step = Step::Change(Change::SetLayer {
            index: 0,
            before: Layer::default(),
            after: long,
        });
        assert!(document.replay(step).is_err());
    }

    #[test]
    fn steps_that_would_leave_numbers_beyond_finite_do_not_fit() {
        let mut document = Document::new(PageSize::A4);
        let mut far = stroke(1.0);
        far.push(StrokePoint {
            x: 3e38,
            y: 0.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: Some((0.0, 0.0)),
        });
        document.add_stroke(0, far.clone());
        let moved = Step::Change(Change::MoveItems {
            page: 0,
            strokes: vec![0],
            images: Vec::new(),
            texts: Vec::new(),
            dx: 3e38,
            dy: 0.0,
        });
        assert!(document.replay(moved).is_err());
        let scaled = Step::Change(Change::ScaleItems {
            page: 0,
            strokes: vec![(0, far)],
            images: Vec::new(),
            texts: Vec::new(),
            transform: Transform {
                about: (0.0, 0.0),
                scale: 1e30,
                offset: (0.0, 0.0),
            },
        });
        assert!(document.replay(scaled).is_err());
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
            size: TextBox::DEFAULT_SIZE,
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

    fn image_box(x: f32) -> ImageBox {
        ImageBox {
            x,
            y: 20.0,
            width: 100.0,
            height: 50.0,
            angle: 0.0,
            skew: 0.0,
            png: vec![1, 2, 3].into(),
        }
    }

    #[test]
    fn images_can_be_added_moved_and_removed_with_undo() {
        let mut document = Document::new(PageSize::A4);
        let index = document.add_image(0, image_box(10.0));
        document.set_image(0, index, image_box(30.0));
        assert_eq!(document.pages()[0].images[0].x, 30.0);

        document.undo();
        assert_eq!(document.pages()[0].images[0].x, 10.0);
        document.redo();
        document.remove_image(0, index);
        assert!(document.pages()[0].images.is_empty());

        document.undo();
        assert_eq!(document.pages()[0].images[0].x, 30.0);
        document.undo();
        document.undo();
        assert!(document.pages()[0].images.is_empty());
    }

    #[test]
    fn images_move_scale_and_vanish_with_a_selection() {
        let mut document = Document::new(PageSize::A4);
        document.add_image(0, image_box(10.0));
        document.move_items(0, &[], &[0], &[], 5.0, 0.0);
        assert_eq!(document.pages()[0].images[0].x, 15.0);

        let doubled = Transform {
            about: (0.0, 0.0),
            scale: 2.0,
            offset: (0.0, 0.0),
        };
        document.scale_items(0, &[], &[0], &[], doubled);
        let image = &document.pages()[0].images[0];
        assert_eq!((image.x, image.width, image.height), (30.0, 200.0, 100.0));

        document.remove_items(0, &[], &[0], &[]);
        assert!(document.pages()[0].images.is_empty());
        document.undo();
        document.undo();
        document.undo();
        assert_eq!(document.pages()[0].images[0], image_box(10.0));
    }

    #[test]
    fn a_turned_image_has_turned_corners() {
        // A 100 × 50 picture with its middle at (60, 45), turned a quarter
        // clockwise: it now stands 50 wide and 100 high.
        let image = ImageBox {
            angle: std::f32::consts::FRAC_PI_2,
            ..image_box(10.0)
        };
        let [top_left, ..] = image.corners();
        assert!((top_left.0 - 85.0).abs() < 1e-3 && (top_left.1 + 5.0).abs() < 1e-3);
        let doubled = Transform {
            about: (0.0, 0.0),
            scale: 2.0,
            offset: (0.0, 0.0),
        };
        let scaled = doubled.image(&image);
        assert_eq!(scaled.angle, image.angle);
        assert_eq!(scaled.center(), (120.0, 90.0));
    }

    #[test]
    fn tags_are_cleaned() {
        let cleaned = clean_tags(["  #Math ", "math", "linear algebra", "", "#", "Physics"]);
        assert_eq!(cleaned, ["Math", "linear-algebra", "Physics"]);
        let many: Vec<String> = (0..40).map(|number| format!("tag{number}")).collect();
        assert_eq!(clean_tags(&many).len(), MAX_TAGS);
        let long = "x".repeat(100);
        assert_eq!(clean_tags([long])[0].chars().count(), MAX_TAG_LENGTH);
    }

    #[test]
    fn tags_can_be_set_and_undone() {
        let mut document = Document::new(PageSize::A4);
        document.set_tags(0, ["#a", "b"]);
        assert_eq!(document.pages()[0].tags, ["a", "b"]);
        // The same tags again are no change.
        document.set_tags(0, ["a", "b"]);
        document.undo();
        assert!(document.pages()[0].tags.is_empty());
        assert!(!document.can_undo());
        document.redo();
        assert_eq!(document.pages()[0].tags, ["a", "b"]);
    }

    #[test]
    fn pages_keep_their_ids_through_undo_and_redo() {
        let mut document = Document::new(PageSize::A4);
        let first = document.pages()[0].id;
        let added = document.add_page();
        let id = document.pages()[added].id;
        assert_ne!(first, id);
        assert_eq!(document.page_by_id(id), Some(added));
        document.undo();
        assert_eq!(document.page_by_id(id), None);
        document.redo();
        assert_eq!(document.page_by_id(id), Some(added));
    }

    #[test]
    fn a_page_from_a_template_gets_its_own_id_and_the_templates_content() {
        let mut template = Page::new(PageSize::A4);
        template.paper = Paper::Lined;
        template.bookmarked = true;
        template.tags = vec!["weekly".to_owned()];
        let mut document = Document::new(PageSize::A4);
        let index = document.insert_page_from(0, &template);
        let page = &document.pages()[index];
        assert_eq!(page.paper, Paper::Lined);
        assert_eq!(page.tags, ["weekly"]);
        assert!(!page.bookmarked);
        assert_ne!(page.id, template.id);
        document.undo();
        assert_eq!(document.pages().len(), 1);
    }

    #[test]
    #[should_panic(expected = "invalid image")]
    fn an_image_without_size_is_refused() {
        let mut document = Document::new(PageSize::A4);
        document.add_image(
            0,
            ImageBox {
                width: 0.0,
                ..image_box(0.0)
            },
        );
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
