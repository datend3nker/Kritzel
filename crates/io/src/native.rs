//! The native file format: a ZIP file with the document as CBOR inside.
//! See ADR 0008 (`docs/decisions/0008-native-format-zip-with-cbor.md`).
//!
//! The types below describe the file and are separate from the document
//! model in `kritzel-core`, so changing the model cannot change the format
//! by accident. Files are untrusted input: everything read is checked
//! before it becomes a document.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kritzel_core::{
    Background, Brush, Color, Document, ImageBox, Layer, Page, PageSize, Paper, Shape, ShapeKind,
    Stroke, StrokePoint, TextBox,
};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// File name extension of notebooks, without the dot.
pub const EXTENSION: &str = "kritzel";

/// Content of the first entry, which identifies a Kritzel file.
const MIMETYPE: &str = "application/x-kritzel";

/// The format version this code writes and the newest it reads.
const FORMAT_VERSION: u32 = 1;

/// Largest `document.cbor` that is read, in bytes. Protects against files
/// that unpack to far more than they claim ("ZIP bombs").
const MAX_DOCUMENT_SIZE: u64 = 512 * 1024 * 1024;

/// Largest `preview.png` that is read, in bytes. Previews are small; this
/// keeps a broken or hostile file from filling memory while the library
/// lists it.
const MAX_PREVIEW_SIZE: u64 = 4 * 1024 * 1024;

/// Largest attached PDF that is read, in bytes.
const MAX_PDF_SIZE: u64 = 1024 * 1024 * 1024;

/// Most attached PDFs a notebook may have.
const MAX_PDFS: u32 = 256;

/// Why a file could not be opened.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be read.
    Io(io::Error),
    /// The file is not a Kritzel notebook.
    NotANotebook,
    /// The file was written by a newer Kritzel, with this format version.
    NewerVersion(u32),
    /// The file is a notebook but its content is broken. The text says
    /// what is wrong, for logs; it is not meant for users.
    Damaged(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "could not read the file: {error}"),
            Self::NotANotebook => write!(f, "not a Kritzel notebook"),
            Self::NewerVersion(version) => {
                write!(f, "written by a newer Kritzel (format {version})")
            }
            Self::Damaged(reason) => write!(f, "damaged notebook: {reason}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn damaged(reason: impl Into<String>) -> LoadError {
    LoadError::Damaged(reason.into())
}

#[derive(Serialize, Deserialize)]
struct FileDocument {
    version: u32,
    /// Counts the saves of this notebook, so its journals can tell which
    /// state they continue (ADR 0012). Missing in files from before
    /// journals.
    #[serde(default)]
    generation: u64,
    pages: Vec<FilePage>,
    /// How many PDF files are attached, stored as `pdfs/0.pdf`, `pdfs/1.pdf`
    /// and so on. Missing in files from before PDF import.
    #[serde(default)]
    pdfs: u32,
    /// The layers, bottom first. Missing in files from before layers; then
    /// there are as many as strokes and text boxes use.
    #[serde(default)]
    layers: Vec<FileLayer>,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct FileLayer {
    #[serde(default)]
    name: Option<String>,
    visible: bool,
}

pub(crate) fn layer_to_file(layer: &Layer) -> FileLayer {
    FileLayer {
        name: layer.name.clone(),
        visible: layer.visible,
    }
}

/// The layer, or `None` if its name is too long.
pub(crate) fn layer_from_file(file: FileLayer) -> Option<Layer> {
    if file
        .name
        .as_ref()
        .is_some_and(|name| name.len() > Layer::MAX_NAME_LENGTH)
    {
        return None;
    }
    Some(Layer {
        name: file.name,
        visible: file.visible,
    })
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FilePage {
    /// The point of the page at its top left corner. Missing in files from
    /// before endless pages reached in every direction; those start at
    /// (0, 0). Older versions of Kritzel ignore it and show the page from
    /// (0, 0).
    #[serde(default)]
    origin: (f32, f32),
    width: f32,
    height: f32,
    /// Missing in files from before paper existed; those are blank.
    #[serde(default)]
    paper: FilePaper,
    /// Index of the attached PDF and of the page in it, if the page shows
    /// one underneath.
    #[serde(default)]
    background: Option<(u32, u32)>,
    strokes: Vec<FileStroke>,
    /// Missing in files from before pictures. Older versions of Kritzel
    /// ignore it, so saving there drops the pictures.
    #[serde(default)]
    images: Vec<FileImage>,
    /// Missing in files from before text boxes.
    #[serde(default)]
    texts: Vec<FileText>,
    /// Missing in files from before endless pages; those are not endless.
    /// Older versions of Kritzel ignore it and keep the page's size.
    #[serde(default)]
    endless: bool,
    /// Missing in files from before bookmarks.
    #[serde(default)]
    bookmarked: bool,
    /// Missing in files from before page tags.
    #[serde(default)]
    tags: Vec<String>,
    /// Missing in files from before page links; those pages get an id
    /// when the file is opened.
    #[serde(default)]
    id: u64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FileImage {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    /// Missing in files from before pictures could be turned; those are
    /// upright.
    #[serde(default)]
    angle: f32,
    /// Missing in files from before pictures could be sheared.
    #[serde(default)]
    skew: f32,
    /// The PNG file.
    #[serde(with = "serde_bytes")]
    png: Vec<u8>,
}

pub(crate) fn image_to_file(image: &ImageBox) -> FileImage {
    FileImage {
        x: image.x,
        y: image.y,
        width: image.width,
        height: image.height,
        angle: image.angle,
        skew: image.skew,
        png: image.png.to_vec(),
    }
}

/// The picture, or `None` if a number is not usable or the PNG empty or
/// too large.
pub(crate) fn image_from_file(file: FileImage) -> Option<ImageBox> {
    let image = ImageBox {
        x: file.x,
        y: file.y,
        width: file.width,
        height: file.height,
        angle: file.angle,
        skew: file.skew,
        png: file.png.into(),
    };
    image.is_valid().then_some(image)
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FileText {
    x: f32,
    y: f32,
    width: f32,
    /// Size of normal text in points. Missing in files from before text
    /// sizes; those have the size every text box had then.
    #[serde(default = "default_text_size")]
    size: f32,
    markdown: String,
    /// Missing in files from before layers.
    #[serde(default)]
    layer: u32,
}

fn default_text_size() -> f32 {
    TextBox::DEFAULT_SIZE
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FilePaper {
    #[default]
    Blank,
    Lined,
    Squared,
    Dotted,
    Cornell,
    Planner,
    /// A paper of a newer Kritzel, read as blank so the notes still open.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FileStroke {
    brush: FileBrush,
    color: [u8; 3],
    width: f32,
    started_at_ms: u64,
    /// x, y, pressure and milliseconds since the stroke started. A tuple
    /// instead of a map keeps files small: strokes have many points.
    points: Vec<(f32, f32, f32, u32)>,
    /// Missing in files from before layers.
    #[serde(default)]
    layer: u32,
    /// The pen's tilt along x and y at each of `points`, if the pen
    /// reported it for all of them. Missing in files from before tilt and
    /// left out when there is none; older versions of Kritzel ignore it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tilts: Vec<(f32, f32)>,
    /// Set if the shape tool drew the stroke and it can be adjusted. Missing
    /// before shapes and left out for other strokes; older versions of
    /// Kritzel ignore it and show the points as an ordinary stroke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shape: Option<FileShape>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FileShape {
    kind: FileShapeKind,
    from: (f32, f32),
    to: (f32, f32),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FileShapeKind {
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    /// A shape of a newer Kritzel: the stroke stays, without being
    /// adjustable.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FileBrush {
    Pen,
    Highlighter,
    /// Missing before the fountain pen. Kritzel from before refuses files
    /// with it.
    Fountain,
}

/// Only the version, read first so that a newer file is refused with a
/// clear error before its unknown content is parsed.
#[derive(Deserialize)]
struct FileVersion {
    version: u32,
}

/// Saves `document` to `path`, replacing any file there. `generation`
/// counts the saves, see `crate::journal`. `preview` is a PNG image of the
/// first page for the library, see `read_preview`.
///
/// The new content is written to a temporary file in the same folder and
/// then renamed over the old file, so `path` always holds a complete
/// notebook, even if Kritzel crashes while saving.
pub fn save(
    document: &Document,
    generation: u64,
    preview: Option<&[u8]>,
    path: &Path,
) -> io::Result<()> {
    let temporary = temporary_path(path);
    let result = write_file(document, generation, preview, &temporary)
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        // Best effort: the error that matters is the one being returned.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// A hidden file next to `path` for writing the new content.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.saving"))
}

fn write_file(
    document: &Document,
    generation: u64,
    preview: Option<&[u8]>,
    path: &Path,
) -> io::Result<()> {
    let mut zip = ZipWriter::new(File::create(path)?);
    // The type comes first and uncompressed, so it can be read without
    // unpacking, as in OpenDocument files.
    zip.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(io::Error::other)?;
    zip.write_all(MIMETYPE.as_bytes())?;

    zip.start_file(
        "document.cbor",
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )
    .map_err(io::Error::other)?;
    ciborium::into_writer(&to_file(document, generation), &mut zip).map_err(io::Error::other)?;

    // PDF files are compressed inside already. Note that every save writes
    // them again, which takes time for large files.
    for (index, pdf) in document.pdfs().iter().enumerate() {
        zip.start_file(
            pdf_entry(index),
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(pdf.len() as u64 >= u32::MAX as u64),
        )
        .map_err(io::Error::other)?;
        zip.write_all(pdf)?;
    }

    // Small, so the library can find pages by tag and id without opening
    // whole notebooks.
    zip.start_file(
        PAGES_ENTRY,
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )
    .map_err(io::Error::other)?;
    ciborium::into_writer(&page_entries_of(document), &mut zip).map_err(io::Error::other)?;

    if let Some(preview) = preview {
        // PNG is compressed already.
        zip.start_file(
            "preview.png",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(io::Error::other)?;
        zip.write_all(preview)?;
    }

    let file = zip.finish().map_err(io::Error::other)?;
    // On disk before the rename, so the rename never exposes an empty file.
    file.sync_all()
}

/// The name of the small file in the ZIP that lists the pages, see
/// [`PageEntry`].
const PAGES_ENTRY: &str = "pages.cbor";

/// The most pages `page_entries` reads from one notebook.
const MAX_PAGE_ENTRIES: usize = 100_000;

/// What the library knows about a page without opening the notebook.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageEntry {
    /// See `kritzel_core::Page::id`.
    pub id: u64,
    pub tags: Vec<String>,
}

fn page_entries_of(document: &Document) -> Vec<PageEntry> {
    (document.pages().iter())
        .map(|page| PageEntry {
            id: page.id,
            tags: page.tags.clone(),
        })
        .collect()
}

/// The pages of the notebook at `path` in order, with their ids and tags,
/// without reading the rest of it. Notebooks saved by Kritzel from before
/// page tags are opened for it instead, which takes longer. `None` if the
/// file cannot be read.
pub fn page_entries(path: &Path) -> Option<Vec<PageEntry>> {
    let mut zip = ZipArchive::new(File::open(path).ok()?).ok()?;
    if let Ok(entry) = zip.by_name(PAGES_ENTRY) {
        let entries: Vec<PageEntry> = ciborium::from_reader(entry.take(MAX_PAGES_SIZE)).ok()?;
        return (entries.len() <= MAX_PAGE_ENTRIES).then_some(entries);
    }
    load(path).ok().map(|document| page_entries_of(&document))
}

/// Most bytes `page_entries` reads from the page list.
const MAX_PAGES_SIZE: u64 = 16 * 1024 * 1024;

/// The preview image of the notebook at `path` as PNG, without reading the
/// rest of the notebook. `None` if there is none or the file cannot be read;
/// the library then shows an icon instead.
pub fn read_preview(path: &Path) -> Option<Vec<u8>> {
    let mut zip = ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut entry = zip.by_name("preview.png").ok()?;
    if entry.size() > MAX_PREVIEW_SIZE {
        return None;
    }
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(MAX_PREVIEW_SIZE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_PREVIEW_SIZE).then_some(bytes)
}

/// Opens the notebook at `path`.
pub fn load(path: &Path) -> Result<Document, LoadError> {
    load_with_generation(path).map(|(document, _)| document)
}

/// Reads the notebook at `path` and the generation it was saved with. Its
/// journals are left alone; `crate::journal::open` replays them.
pub fn load_with_generation(path: &Path) -> Result<(Document, u64), LoadError> {
    load_from(File::open(path)?)
}

/// Reads a notebook and its generation from `file`, the content of a
/// `.kritzel` file.
fn load_from(file: impl Read + io::Seek) -> Result<(Document, u64), LoadError> {
    let mut zip = ZipArchive::new(file).map_err(|_| LoadError::NotANotebook)?;

    let mut mimetype = String::new();
    zip.by_name("mimetype")
        .map_err(|_| LoadError::NotANotebook)?
        .take(MIMETYPE.len() as u64 + 1)
        .read_to_string(&mut mimetype)
        .map_err(|_| LoadError::NotANotebook)?;
    if mimetype != MIMETYPE {
        return Err(LoadError::NotANotebook);
    }

    let bytes = read_entry(&mut zip, "document.cbor", MAX_DOCUMENT_SIZE)?;
    let file = parse(&bytes)?;
    if file.pdfs > MAX_PDFS {
        return Err(damaged("too many PDF files"));
    }
    let pdfs = (0..file.pdfs as usize)
        .map(|index| read_entry(&mut zip, &pdf_entry(index), MAX_PDF_SIZE).map(Arc::from))
        .collect::<Result<_, _>>()?;
    let generation = file.generation;
    Ok((from_file(file, pdfs)?, generation))
}

/// The name of the ZIP entry of the attached PDF at `index`.
fn pdf_entry(index: usize) -> String {
    format!("pdfs/{index}.pdf")
}

/// Reads the entry `name`, which must exist and be at most `limit` bytes.
fn read_entry(
    zip: &mut ZipArchive<impl Read + io::Seek>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, LoadError> {
    let mut entry = zip
        .by_name(name)
        .map_err(|_| damaged(format!("{name} is missing")))?;
    if entry.size() > limit {
        return Err(damaged(format!("{name} is too large")));
    }
    let mut bytes = Vec::new();
    // The file was opened already, so a failure here means the compressed
    // data is broken.
    entry
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| damaged(format!("{name} cannot be unpacked: {error}")))?;
    if bytes.len() as u64 > limit {
        return Err(damaged(format!("{name} is too large")));
    }
    Ok(bytes)
}

/// Turns the bytes of `document.cbor` into the file's description of the
/// document.
fn parse(bytes: &[u8]) -> Result<FileDocument, LoadError> {
    let FileVersion { version } =
        ciborium::from_reader(bytes).map_err(|error| damaged(format!("no version: {error}")))?;
    if version > FORMAT_VERSION {
        return Err(LoadError::NewerVersion(version));
    }
    // Version 1 is the only one so far. Older versions will be migrated
    // here once there are any (roadmap E4.3).
    ciborium::from_reader(bytes).map_err(|error| damaged(error.to_string()))
}

fn to_file(document: &Document, generation: u64) -> FileDocument {
    FileDocument {
        version: FORMAT_VERSION,
        generation,
        pages: document.pages().iter().map(page_to_file).collect(),
        pdfs: document.pdfs().len() as u32,
        layers: document.layers().iter().map(layer_to_file).collect(),
    }
}

pub(crate) fn page_to_file(page: &Page) -> FilePage {
    FilePage {
        origin: page.origin,
        width: page.size.width,
        height: page.size.height,
        paper: paper_to_file(page.paper),
        background: page
            .background
            .map(|background| (background.pdf as u32, background.page as u32)),
        strokes: page.strokes.iter().map(stroke_to_file).collect(),
        images: page.images.iter().map(image_to_file).collect(),
        texts: page.texts.iter().map(text_to_file).collect(),
        endless: page.endless,
        bookmarked: page.bookmarked,
        tags: page.tags.clone(),
        id: page.id,
    }
}

pub(crate) fn paper_to_file(paper: Paper) -> FilePaper {
    match paper {
        Paper::Blank => FilePaper::Blank,
        Paper::Lined => FilePaper::Lined,
        Paper::Squared => FilePaper::Squared,
        Paper::Dotted => FilePaper::Dotted,
        Paper::Cornell => FilePaper::Cornell,
        Paper::Planner => FilePaper::Planner,
    }
}

pub(crate) fn text_to_file(text: &TextBox) -> FileText {
    FileText {
        x: text.x,
        y: text.y,
        width: text.width,
        size: text.size,
        markdown: text.markdown.clone(),
        layer: text.layer as u32,
    }
}

pub(crate) fn stroke_to_file(stroke: &Stroke) -> FileStroke {
    FileStroke {
        brush: match stroke.brush {
            Brush::Pen => FileBrush::Pen,
            Brush::Highlighter => FileBrush::Highlighter,
            Brush::Fountain => FileBrush::Fountain,
        },
        color: [stroke.color.red, stroke.color.green, stroke.color.blue],
        width: stroke.width,
        started_at_ms: stroke.started_at_ms,
        layer: stroke.layer as u32,
        points: stroke
            .points
            .iter()
            .map(|point| (point.x, point.y, point.pressure, point.time_ms))
            .collect(),
        tilts: stroke
            .points
            .iter()
            .map(|point| point.tilt)
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default(),
        shape: stroke.shape.map(|shape| FileShape {
            kind: match shape.kind {
                ShapeKind::Line => FileShapeKind::Line,
                ShapeKind::Arrow => FileShapeKind::Arrow,
                ShapeKind::Rectangle => FileShapeKind::Rectangle,
                ShapeKind::Ellipse => FileShapeKind::Ellipse,
            },
            from: shape.from,
            to: shape.to,
        }),
    }
}

/// Checks the file content and turns it into a document, with the attached
/// PDF files in `pdfs`.
fn from_file(file: FileDocument, pdfs: Vec<Arc<[u8]>>) -> Result<Document, LoadError> {
    let pages = file
        .pages
        .into_iter()
        .enumerate()
        .map(|(number, page)| {
            page_from_file(page).ok_or_else(|| damaged(format!("page {number} is invalid")))
        })
        .collect::<Result<_, _>>()?;
    let document = Document::from_parts(pages, pdfs)
        .ok_or_else(|| damaged("no pages, or a page shows a PDF that is missing"))?;
    if file.layers.is_empty() {
        return Ok(document);
    }
    if file.layers.len() > Document::MAX_LAYERS {
        return Err(damaged("too many layers"));
    }
    let layers = file
        .layers
        .into_iter()
        .map(layer_from_file)
        .collect::<Option<_>>()
        .ok_or_else(|| damaged("a layer is invalid"))?;
    document
        .with_layers(layers)
        .ok_or_else(|| damaged("strokes on layers that are missing"))
}

/// The page, or `None` if its size, a text box or a stroke is invalid.
/// Whether its PDF background exists is up to the document.
pub(crate) fn page_from_file(file_page: FilePage) -> Option<Page> {
    let size = PageSize {
        width: file_page.width,
        height: file_page.height,
    };
    let (x, y) = file_page.origin;
    if !size.is_valid() || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let mut page = Page::new(size);
    page.origin = file_page.origin;
    page.endless = file_page.endless;
    page.bookmarked = file_page.bookmarked;
    page.tags = kritzel_core::clean_tags(file_page.tags);
    if file_page.id != 0 {
        page.id = file_page.id;
    }
    page.paper = paper_from_file(file_page.paper);
    page.background = file_page.background.map(|(pdf, page)| Background {
        pdf: pdf as usize,
        page: page as usize,
    });
    page.images = file_page
        .images
        .into_iter()
        .map(image_from_file)
        .collect::<Option<_>>()?;
    page.texts = file_page
        .texts
        .into_iter()
        .map(text_from_file)
        .collect::<Option<_>>()?;
    page.strokes = file_page
        .strokes
        .into_iter()
        .map(stroke_from_file)
        .collect::<Option<_>>()?;
    Some(page)
}

/// Whether both sides are positive numbers up to the largest page side.
pub(crate) fn paper_from_file(paper: FilePaper) -> Paper {
    match paper {
        FilePaper::Blank => Paper::Blank,
        FilePaper::Lined => Paper::Lined,
        FilePaper::Squared => Paper::Squared,
        FilePaper::Dotted => Paper::Dotted,
        FilePaper::Cornell => Paper::Cornell,
        FilePaper::Planner => Paper::Planner,
        FilePaper::Unknown => Paper::Blank,
    }
}

/// The text box, or `None` if a number is not usable or the text too long.
pub(crate) fn text_from_file(file: FileText) -> Option<TextBox> {
    let text = TextBox {
        x: file.x,
        y: file.y,
        width: file.width,
        size: file.size,
        markdown: file.markdown,
        layer: file.layer as usize,
    };
    is_valid_text(&text).then_some(text)
}

/// Whether loading would keep `text`. Imports check with it, so they never
/// make a file that cannot be opened again.
pub(crate) fn is_valid_text(text: &TextBox) -> bool {
    text.x.is_finite()
        && text.y.is_finite()
        && text.width.is_finite()
        && text.width > 0.0
        && TextBox::SIZES.contains(&text.size)
        && text.markdown.len() <= TextBox::MAX_LENGTH
        && text.layer < Document::MAX_LAYERS
}

/// Whether loading would keep `stroke`, like `is_valid_text`.
pub(crate) fn is_valid_stroke(stroke: &Stroke) -> bool {
    stroke.width.is_finite()
        && stroke.width >= 0.0
        && stroke.layer < Document::MAX_LAYERS
        && stroke.shape.is_none_or(|shape| {
            [shape.from.0, shape.from.1, shape.to.0, shape.to.1]
                .iter()
                .all(|number| number.is_finite())
        })
        && stroke.points.iter().all(|point| {
            point.x.is_finite()
                && point.y.is_finite()
                && point.pressure.is_finite()
                && point
                    .tilt
                    .is_none_or(|(x, y)| x.is_finite() && y.is_finite())
        })
}

/// The stroke, or `None` if a number is not finite or out of range.
pub(crate) fn stroke_from_file(file: FileStroke) -> Option<Stroke> {
    let [red, green, blue] = file.color;
    let mut stroke = Stroke::new(file.width, Color::rgb(red, green, blue));
    stroke.brush = match file.brush {
        FileBrush::Pen => Brush::Pen,
        FileBrush::Highlighter => Brush::Highlighter,
        FileBrush::Fountain => Brush::Fountain,
    };
    stroke.started_at_ms = file.started_at_ms;
    stroke.layer = file.layer as usize;
    stroke.shape = file.shape.and_then(|shape| {
        let kind = match shape.kind {
            FileShapeKind::Line => ShapeKind::Line,
            FileShapeKind::Arrow => ShapeKind::Arrow,
            FileShapeKind::Rectangle => ShapeKind::Rectangle,
            FileShapeKind::Ellipse => ShapeKind::Ellipse,
            FileShapeKind::Unknown => return None,
        };
        Some(Shape {
            kind,
            from: shape.from,
            to: shape.to,
        })
    });
    // Tilt that does not belong to every point, or is not finite, is
    // dropped; the stroke itself is fine without it.
    let tilts = (file.tilts.len() == file.points.len()
        && file
            .tilts
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite()))
    .then_some(file.tilts);
    for (index, (x, y, pressure, time_ms)) in file.points.into_iter().enumerate() {
        if !(x.is_finite() && y.is_finite() && pressure.is_finite()) {
            return None;
        }
        stroke.push(StrokePoint {
            x,
            y,
            // NaN stays NaN, which `is_valid_stroke` turns away.
            pressure: pressure.clamp(0.0, 1.0),
            time_ms,
            tilt: tilts.as_ref().map(|tilts| {
                (
                    tilts[index].0.clamp(-1.0, 1.0),
                    tilts[index].1.clamp(-1.0, 1.0),
                )
            }),
        });
    }
    is_valid_stroke(&stroke).then_some(stroke)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The document in the bytes of a `document.cbor` without attached PDFs.
    fn parse_document(bytes: &[u8]) -> Result<Document, LoadError> {
        from_file(parse(bytes)?, Vec::new())
    }
    use crate::test_dir::TestDir;

    fn sample_document() -> Document {
        let mut document = Document::with_paper(PageSize::A4, Paper::Squared);
        let mut stroke = Stroke::new(3.0, Color::rgb(10, 20, 30));
        stroke.started_at_ms = 1_700_000_000_000;
        for (index, x) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            stroke.push(StrokePoint {
                x,
                y: 4.0,
                pressure: 0.5,
                time_ms: index as u32 * 8,
                tilt: None,
            });
        }
        document.add_stroke(0, stroke);
        let page = document.add_page();
        let mut highlight = Stroke::new(14.0, Color::rgb(248, 228, 92));
        highlight.brush = Brush::Highlighter;
        document.add_stroke(page, highlight);
        document.add_text(
            page,
            TextBox {
                x: 20.0,
                y: 30.0,
                width: 200.0,
                size: TextBox::DEFAULT_SIZE,
                markdown: "# Notes\n- one".to_owned(),
                layer: 0,
            },
        );
        document.set_tags(page, ["math", "exam-prep"]);
        document.add_image(
            page,
            ImageBox {
                x: 5.0,
                y: 6.0,
                width: 120.0,
                height: 80.0,
                angle: 0.4,
                skew: 0.25,
                png: vec![0x89, b'P', b'N', b'G', 0, 255].into(),
            },
        );
        document
    }

    #[test]
    fn saved_notebook_opens_the_same() {
        let dir = TestDir::new("roundtrip");
        let path = dir.0.join("notes.kritzel");
        let document = sample_document();
        save(&document, 0, Some(b"not really a PNG"), &path).unwrap();
        assert_eq!(
            read_preview(&path).as_deref(),
            Some(&b"not really a PNG"[..])
        );
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.pages(), document.pages());
        assert!(!loaded.can_undo());
    }

    #[test]
    fn the_page_list_gives_ids_and_tags_without_opening_the_notebook() {
        let dir = TestDir::new("page-entries");
        let path = dir.0.join("notes.kritzel");
        let document = sample_document();
        save(&document, 0, None, &path).unwrap();
        let entries = page_entries(&path).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].tags, ["math", "exam-prep"]);
        assert_eq!(entries[1].id, document.pages()[1].id);
        // Ids and tags survive opening, too.
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.pages()[1].id, document.pages()[1].id);
        assert_eq!(loaded.pages()[1].tags, ["math", "exam-prep"]);
    }

    #[test]
    fn pages_of_older_files_get_ids_and_the_page_list_is_made_by_opening() {
        let mut file = to_file(&sample_document(), 0);
        for page in &mut file.pages {
            page.id = 0;
        }
        let document = from_file(file, Vec::new()).unwrap();
        assert!(document.pages().iter().all(|page| page.id != 0));
        assert_ne!(document.pages()[0].id, document.pages()[1].id);
    }

    /// A stroke whose points carry `tilts`, through the file format and
    /// back.
    fn through_file(tilts: [Option<(f32, f32)>; 2]) -> Stroke {
        let mut stroke = Stroke::new(1.0, Color::BLACK);
        for (index, tilt) in tilts.into_iter().enumerate() {
            stroke.push(StrokePoint {
                x: index as f32 * 10.0,
                y: 0.0,
                pressure: 0.5,
                time_ms: 0,
                tilt,
            });
        }
        stroke_from_file(stroke_to_file(&stroke)).unwrap()
    }

    #[test]
    fn a_shape_is_kept() {
        let mut stroke = through_file([None, None]);
        stroke.shape = Some(Shape {
            kind: ShapeKind::Ellipse,
            from: (1.0, 2.0),
            to: (30.0, 40.0),
        });
        let kept = stroke_from_file(stroke_to_file(&stroke)).unwrap();
        assert_eq!(kept.shape, stroke.shape);
    }

    #[test]
    fn a_shape_of_a_newer_version_leaves_a_plain_stroke() {
        let mut file = stroke_to_file(&through_file([None, None]));
        file.shape = Some(FileShape {
            kind: FileShapeKind::Unknown,
            from: (0.0, 0.0),
            to: (1.0, 1.0),
        });
        let stroke = stroke_from_file(file).unwrap();
        assert_eq!(stroke.shape, None);
        assert_eq!(stroke.points.len(), 2);
    }

    #[test]
    fn tilt_is_kept() {
        let tilts = [Some((0.25, -0.5)), Some((0.3, -0.4))];
        let stroke = through_file(tilts);
        let kept: Vec<_> = stroke.points.iter().map(|point| point.tilt).collect();
        assert_eq!(kept, tilts);
    }

    #[test]
    fn tilt_of_only_some_points_is_left_out() {
        let stroke = through_file([Some((0.25, -0.5)), None]);
        assert!(stroke.points.iter().all(|point| point.tilt.is_none()));
        let file = stroke_to_file(&stroke);
        assert!(file.tilts.is_empty());
    }

    #[test]
    fn tilt_that_does_not_match_the_points_is_dropped() {
        let mut file = stroke_to_file(&through_file([Some((0.1, 0.1)); 2]));
        file.tilts.pop();
        let stroke = stroke_from_file(file).unwrap();
        assert_eq!(stroke.points.len(), 2);
        assert!(stroke.points.iter().all(|point| point.tilt.is_none()));
    }

    #[test]
    fn saving_replaces_the_old_file_and_leaves_nothing_behind() {
        let dir = TestDir::new("replace");
        let path = dir.0.join("notes.kritzel");
        save(&Document::new(PageSize::A4), 0, None, &path).unwrap();
        save(&sample_document(), 0, None, &path).unwrap();
        assert_eq!(load(&path).unwrap().pages().len(), 2);
        let names: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["notes.kritzel"]);
    }

    #[test]
    fn other_files_are_not_notebooks() {
        let dir = TestDir::new("other");
        let path = dir.0.join("text.kritzel");
        fs::write(&path, "hello").unwrap();
        assert!(matches!(load(&path), Err(LoadError::NotANotebook)));
    }

    #[test]
    fn newer_versions_are_refused() {
        let bytes = cbor(&FileVersion2 {
            version: 2,
            pages: "whatever".into(),
        });
        assert!(matches!(
            parse_document(&bytes),
            Err(LoadError::NewerVersion(2))
        ));
    }

    #[test]
    fn document_without_pages_is_damaged() {
        let bytes = cbor(&FileDocument {
            version: 1,
            generation: 0,
            pages: Vec::new(),
            pdfs: 0,
            layers: Vec::new(),
        });
        assert!(matches!(parse_document(&bytes), Err(LoadError::Damaged(_))));
    }

    #[test]
    fn invalid_numbers_are_damaged() {
        let mut file = to_file(&sample_document(), 0);
        file.pages[0].strokes[0].points[1].0 = f32::NAN;
        assert!(matches!(
            parse_document(&cbor(&file)),
            Err(LoadError::Damaged(_))
        ));

        let mut file = to_file(&sample_document(), 0);
        file.pages[0].width = -1.0;
        assert!(matches!(
            parse_document(&cbor(&file)),
            Err(LoadError::Damaged(_))
        ));
    }

    #[test]
    fn fountain_pens_are_kept() {
        let mut document = sample_document();
        let mut nib = Stroke::new(6.0, Color::BLACK);
        nib.brush = Brush::Fountain;
        nib.push(StrokePoint {
            x: 1.0,
            y: 2.0,
            pressure: 0.5,
            time_ms: 0,
            tilt: Some((0.3, -0.2)),
        });
        document.add_stroke(0, nib);
        let loaded = parse_document(&cbor(&to_file(&document, 0))).unwrap();
        assert_eq!(loaded.pages(), document.pages());
    }

    #[test]
    fn garbage_is_damaged_not_a_crash() {
        assert!(matches!(
            parse_document(&[0xff, 0x00, 0x13]),
            Err(LoadError::Damaged(_))
        ));
    }

    /// A file from a future version, with content this code cannot read.
    #[derive(Serialize)]
    struct FileVersion2 {
        version: u32,
        pages: String,
    }

    fn cbor(value: &impl Serialize) -> Vec<u8> {
        let mut bytes = Vec::new();
        ciborium::into_writer(value, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn notebook_without_preview_has_none() {
        let dir = TestDir::new("no-preview");
        let path = dir.0.join("notes.kritzel");
        save(&sample_document(), 0, None, &path).unwrap();
        assert_eq!(read_preview(&path), None);
        assert_eq!(read_preview(&dir.0.join("missing.kritzel")), None);
    }

    #[test]
    fn pages_without_paper_are_blank() {
        #[derive(Serialize)]
        struct OldPage {
            width: f32,
            height: f32,
            strokes: Vec<FileStroke>,
        }
        #[derive(Serialize)]
        struct OldDocument {
            version: u32,
            pages: Vec<OldPage>,
        }
        let old = OldDocument {
            version: 1,
            pages: vec![OldPage {
                width: 100.0,
                height: 100.0,
                strokes: Vec::new(),
            }],
        };
        let document = parse_document(&cbor(&old)).unwrap();
        assert_eq!(document.pages()[0].paper, Paper::Blank);
    }

    /// A small random number generator (xorshift), so the mutation tests
    /// below are the same on every run and need no extra crate.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, limit: usize) -> usize {
            (self.next() % limit.max(1) as u64) as usize
        }
    }

    /// `bytes` with a few random changes: bytes overwritten, removed or
    /// inserted, or the end cut off.
    fn mutate(bytes: &[u8], random: &mut Random) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        for _ in 0..1 + random.below(4) {
            let position = random.below(bytes.len());
            match random.below(4) {
                0 => {
                    if let Some(byte) = bytes.get_mut(position) {
                        *byte = random.next() as u8;
                    }
                }
                1 if !bytes.is_empty() => {
                    bytes.remove(position);
                }
                2 => bytes.insert(position, random.next() as u8),
                _ => bytes.truncate(position),
            }
        }
        bytes
    }

    /// Thousands of randomly broken notebooks must give an error, never a
    /// crash. This is a cheap stand-in for real fuzzing (roadmap E4.4),
    /// run with every `cargo test`.
    #[test]
    fn broken_files_never_crash_the_reader() {
        let dir = TestDir::new("mutations");
        let path = dir.0.join("notes.kritzel");
        save(&sample_document(), 0, Some(b"preview"), &path).unwrap();
        let file = fs::read(&path).unwrap();
        let mut cbor_bytes = Vec::new();
        ciborium::into_writer(&to_file(&sample_document(), 0), &mut cbor_bytes).unwrap();

        let mut random = Random(0x4b72_6974_7a65_6c21);
        for _ in 0..20_000 {
            let _ = load_from(io::Cursor::new(mutate(&file, &mut random)));
            let _ = parse_document(&mutate(&cbor_bytes, &mut random));
        }
    }

    #[test]
    fn attached_pdfs_are_saved_and_opened() {
        let dir = TestDir::new("pdfs");
        let path = dir.0.join("slides.kritzel");
        let mut page = Page::new(PageSize::A4);
        page.background = Some(Background { pdf: 0, page: 2 });
        let pdf: Arc<[u8]> = Arc::from(&b"%PDF-1.7 pretend"[..]);
        let document = Document::from_parts(vec![page], vec![pdf]).unwrap();

        save(&document, 0, None, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.pages(), document.pages());
        assert_eq!(loaded.pdfs(), document.pdfs());
    }

    #[test]
    fn layers_are_saved_and_opened() {
        let dir = TestDir::new("layers");
        let path = dir.0.join("layers.kritzel");
        let mut document = sample_document();
        let top = document.add_layer().unwrap();
        document.set_layer(
            top,
            Layer {
                name: Some("Answers".to_owned()),
                visible: false,
            },
        );
        let mut stroke = Stroke::new(1.0, Color::BLACK);
        stroke.layer = top;
        stroke.push(StrokePoint {
            x: 1.0,
            y: 1.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: None,
        });
        document.add_stroke(0, stroke);
        save(&document, 0, None, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.layers(), document.layers());
        assert_eq!(loaded.pages(), document.pages());
    }

    #[test]
    fn huge_layer_numbers_are_damaged() {
        let mut file = to_file(&sample_document(), 0);
        file.pages[0].strokes[0].layer = u32::MAX;
        assert!(matches!(
            parse_document(&cbor(&file)),
            Err(LoadError::Damaged(_))
        ));
    }

    #[test]
    fn unknown_papers_open_as_blank() {
        let mut value = ciborium::Value::serialized(&to_file(&sample_document(), 0)).unwrap();
        // Change the paper of the first page to one from the future.
        if let ciborium::Value::Map(fields) = &mut value
            && let Some((_, ciborium::Value::Array(pages))) = fields
                .iter_mut()
                .find(|(key, _)| key.as_text() == Some("pages"))
            && let ciborium::Value::Map(page) = &mut pages[0]
            && let Some((_, paper)) = page
                .iter_mut()
                .find(|(key, _)| key.as_text() == Some("paper"))
        {
            *paper = ciborium::Value::Text("hexagons".to_owned());
        }
        let mut bytes = Vec::new();
        ciborium::into_writer(&value, &mut bytes).unwrap();
        let document = parse_document(&bytes).unwrap();
        assert_eq!(document.pages()[0].paper, Paper::Blank);
    }

    #[test]
    fn endless_pages_are_saved_and_opened() {
        let dir = TestDir::new("endless");
        let path = dir.0.join("roll.kritzel");
        let mut document = Document::with_page(PageSize::A4, Paper::Lined, true);
        document.set_extent(0, (-300.0, -200.0), PageSize::LETTER);
        save(&document, 0, None, &path).unwrap();
        let loaded = load(&path).unwrap();
        let page = &loaded.pages()[0];
        assert!(page.endless);
        assert_eq!(page.origin, (-300.0, -200.0));
        assert_eq!(page.size, PageSize::LETTER);
    }

    #[test]
    fn missing_pdf_is_damaged() {
        let mut file = to_file(&sample_document(), 0);
        file.pages[0].background = Some((0, 0));
        let result = from_file(parse(&cbor(&file)).unwrap(), Vec::new());
        assert!(matches!(result, Err(LoadError::Damaged(_))));
    }

    #[test]
    fn invalid_text_boxes_are_damaged() {
        let mut file = to_file(&sample_document(), 0);
        file.pages[1].texts[0].width = 0.0;
        assert!(matches!(
            parse_document(&cbor(&file)),
            Err(LoadError::Damaged(_))
        ));

        let mut file = to_file(&sample_document(), 0);
        file.pages[1].texts[0].size = f32::NAN;
        assert!(matches!(
            parse_document(&cbor(&file)),
            Err(LoadError::Damaged(_))
        ));
    }

    #[test]
    fn text_sizes_are_saved_and_opened() {
        let mut document = sample_document();
        let mut text = document.pages()[1].texts[0].clone();
        text.size = 20.0;
        document.set_text(1, 0, text);
        let opened = parse_document(&cbor(&to_file(&document, 0))).unwrap();
        assert_eq!(opened.pages()[1].texts[0].size, 20.0);
    }
}
