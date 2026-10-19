//! Import and export of Rnote's `.rnote` files (ADR 0011,
//! `docs/decisions/0011-rnote-import.md`). The export is in `export`.
//!
//! An `.rnote` file is gzip-compressed JSON: a version and a snapshot of
//! Rnote's engine. Rnote draws on one large canvas; Kritzel has separate
//! pages. So the canvas is cut into pages of Rnote's page size, and every
//! stroke goes to the page that holds the middle of its bounds.
//!
//! Read are pen strokes, highlighter strokes, shapes and text. Images are
//! left out and counted, see `LeftOut`. The format is not documented; the
//! structures here follow Rnote's source code of version 0.14.2 and the
//! files in `tests/data/rnote`.

mod export;

pub use export::export;

use std::collections::BTreeSet;
use std::io::Read;

use flate2::read::MultiGzDecoder;
use kritzel_core::{Brush, Color, Document, Page, PageSize, Paper, Stroke, StrokePoint, TextBox};
use serde::Deserialize;
use serde_json::Value;

/// Rnote reads files from version 0.5.0 on; Kritzel does the same.
const OLDEST_VERSION: (u64, u64) = (0, 5);

/// The newest version whose files Kritzel was tested with.
const NEWEST_KNOWN_VERSION: (u64, u64) = (0, 14);

/// Larger files are refused, so a broken or hostile file cannot fill the
/// memory. Real notes with many pages stay far below.
const MAX_JSON_BYTES: u64 = 512 * 1024 * 1024;

/// Files that would make more pages are refused as damaged. A broken page
/// size or canvas height could otherwise ask for billions of pages.
const MAX_PAGES: usize = 10_000;

/// Points a Bézier curve of a stroke is divided into. Pen strokes are
/// made of many short curves.
const CURVE_STEPS: usize = 8;

/// Points a Bézier curve drawn as a shape is divided into, usually a long
/// one.
const SHAPE_CURVE_STEPS: usize = 32;

/// Longest distance between two points on the edge of a shape, in Rnote's
/// units, see `Line::through`.
const SHAPE_STEP: f64 = 2.0;

/// Most pieces one edge of a shape is divided into.
const MAX_EDGE_STEPS: f64 = 10_000.0;

/// Points the outline of an ellipse is divided into.
const ELLIPSE_STEPS: usize = 48;

/// Length of the two lines of an arrow head, in Rnote's units.
const ARROW_HEAD_LENGTH: f64 = 12.0;

/// Width of a text box when Rnote gives none, in Rnote's units.
const DEFAULT_TEXT_WIDTH: f64 = 400.0;

/// Why an `.rnote` file could not be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RnoteError {
    /// Not an `.rnote` file at all.
    NotRnote,
    /// Written by an Rnote older than 0.5.0. Carries the version.
    TooOld(String),
    /// Written by an Rnote newer than Kritzel knows, in a way Kritzel
    /// cannot read. Carries the version.
    TooNew(String),
    /// An `.rnote` file whose content does not make sense. Carries details
    /// for the log.
    Damaged(String),
}

/// What could not be imported and was left out.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// Pictures and imported PDF pages, which Kritzel cannot show yet.
    pub images: usize,
    /// Strokes and text boxes of a kind Kritzel does not know, or that are
    /// damaged.
    pub unknown: usize,
}

/// A document made from an `.rnote` file.
#[derive(Debug, Clone, PartialEq)]
pub struct RnoteImport {
    pub document: Document,
    pub left_out: LeftOut,
}

/// Reads the `.rnote` file in `bytes` as a Kritzel document.
pub fn import(bytes: &[u8]) -> Result<RnoteImport, RnoteError> {
    let mut json = Vec::new();
    MultiGzDecoder::new(bytes)
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut json)
        .map_err(|_| RnoteError::NotRnote)?;
    if json.len() as u64 > MAX_JSON_BYTES {
        return Err(RnoteError::Damaged("larger than 512 MiB".to_owned()));
    }
    let file: FileWrapper = serde_json::from_slice(&json).map_err(|_| RnoteError::NotRnote)?;
    let version = parse_version(&file.version).ok_or(RnoteError::NotRnote)?;
    if version < OLDEST_VERSION {
        return Err(RnoteError::TooOld(file.version));
    }
    convert(&file.data).map_err(|error| {
        if version > NEWEST_KNOWN_VERSION {
            RnoteError::TooNew(file.version.clone())
        } else {
            RnoteError::Damaged(error)
        }
    })
}

/// The major and minor number of a version like "0.14.2".
fn parse_version(version: &str) -> Option<(u64, u64)> {
    let mut numbers = version.split(['.', '-']);
    let major = numbers.next()?.parse().ok()?;
    let minor = numbers.next()?.parse().ok()?;
    Some((major, minor))
}

/// Turns the engine snapshot in `data` into a document. Errors are details
/// for the log.
fn convert(data: &Value) -> Result<RnoteImport, String> {
    // Before 0.5.10 the strokes were in a "store snapshot" next to the
    // document, which was called "sheet" before that.
    let snapshot = data
        .get("engine_snapshot")
        .or_else(|| data.get("store_snapshot"))
        .ok_or("no engine snapshot")?;
    let document = snapshot
        .get("document")
        .or_else(|| data.get("document"))
        .or_else(|| data.get("sheet"))
        .ok_or("no document")?;
    // Since 0.13 the settings are in "config".
    let config = document.get("config").unwrap_or(document);
    let config = Config::deserialize(config).map_err(|error| format!("document: {error}"))?;
    let extent = Extent::deserialize(document).map_err(|error| format!("document: {error}"))?;
    if !(config.format.width > 0.0 && config.format.height > 0.0 && config.format.dpi > 0.0) {
        return Err("page size is not positive".to_owned());
    }

    let slots = |name| {
        snapshot
            .get(name)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("no {name}"))
    };
    let strokes = slots("stroke_components")?;
    let chronos = slots("chrono_components")?;

    let mut left_out = LeftOut::default();
    let mut items = Vec::new();
    for (stroke, chrono) in strokes.iter().zip(chronos) {
        let Some(stroke) = stroke.get("value").filter(|value| !value.is_null()) else {
            continue;
        };
        let chrono = chrono
            .get("value")
            .and_then(|value| Chrono::deserialize(value).ok());
        let Ok(stroke) = RnoteStroke::deserialize(stroke) else {
            left_out.unknown += 1;
            continue;
        };
        let highlighter = chrono.as_ref().is_some_and(Chrono::is_highlighter);
        match Item::from_stroke(stroke, highlighter) {
            Some(item) => items.push((chrono.map_or(0, |chrono| chrono.t), item)),
            None => left_out.images += 1,
        }
    }
    // The order strokes were made in, so later ones are drawn on top.
    items.sort_by_key(|(time, _)| *time);

    let pages = paginate(
        &config,
        &extent,
        items.into_iter().map(|(_, item)| item),
        &mut left_out,
    )?;
    let document = Document::from_pages(pages).ok_or("no pages")?;
    Ok(RnoteImport { document, left_out })
}

/// Cuts the canvas into pages and places the items on them. Leaves out
/// what Kritzel could not load again, counted in `left_out`.
fn paginate(
    config: &Config,
    extent: &Extent,
    items: impl Iterator<Item = Item>,
    left_out: &mut LeftOut,
) -> Result<Vec<Page>, String> {
    let format = &config.format;
    let scale = 72.0 / format.dpi;
    let size = PageSize {
        width: (format.width * scale) as f32,
        height: (format.height * scale) as f32,
    };
    if !size.is_valid() {
        return Err(format!("page size {} × {}", size.width, size.height));
    }
    let paper = config.background.paper();

    // A page is a tile of the canvas, named by row and column. Rnote's page
    // borders are at multiples of the page size from the origin.
    let tile_of = |(x, y): (f64, f64)| {
        (
            (y / format.height).floor() as i64,
            (x / format.width).floor() as i64,
        )
    };
    let items: Vec<((i64, i64), Item)> = items.map(|item| (tile_of(item.center()), item)).collect();
    let mut tiles: BTreeSet<(i64, i64)> = items.iter().map(|(tile, _)| *tile).collect();
    // Layouts with a fixed width show all pages, empty ones too. A tiny
    // margin keeps rounding from adding an empty page at the end.
    if !config.layout.grows_sideways() {
        let rows = ((extent.height / format.height) - 0.01).ceil().max(1.0);
        if rows > MAX_PAGES as f64 {
            return Err(format!("{rows} pages"));
        }
        tiles.extend((0..rows as i64).map(|row| (row, 0)));
    }

    if tiles.len() > MAX_PAGES {
        return Err(format!("{} pages", tiles.len()));
    }
    // BTreeSet sorts by row, then column: the reading order.
    let tiles: Vec<(i64, i64)> = tiles.into_iter().collect();
    let mut pages: Vec<Page> = tiles
        .iter()
        .map(|_| {
            let mut page = Page::new(size);
            page.paper = paper;
            page
        })
        .collect();
    if pages.is_empty() {
        let mut page = Page::new(size);
        page.paper = paper;
        pages.push(page);
    }
    for (tile, item) in items {
        let index = tiles
            .binary_search(&tile)
            .expect("every tile of an item is in the set");
        let origin = (tile.1 as f64 * format.width, tile.0 as f64 * format.height);
        let to_page = |(x, y): (f64, f64)| {
            (
                ((x - origin.0) * scale) as f32,
                ((y - origin.1) * scale) as f32,
            )
        };
        let page = &mut pages[index];
        match item {
            Item::Strokes(strokes) => {
                for stroke in strokes {
                    let stroke = stroke.into_stroke(scale, to_page);
                    if crate::native::is_valid_stroke(&stroke) {
                        page.strokes.push(stroke);
                    } else {
                        left_out.unknown += 1;
                    }
                }
            }
            Item::Text {
                position,
                width,
                size,
                text,
            } => {
                let (x, y) = to_page(position);
                let (smallest, largest) = (*TextBox::SIZES.start(), *TextBox::SIZES.end());
                let size = size
                    .map(|size| (size * scale) as f32)
                    .filter(|size| size.is_finite())
                    .map_or(TextBox::DEFAULT_SIZE, |size| size.clamp(smallest, largest));
                let text = TextBox {
                    x,
                    y,
                    width: (width * scale) as f32,
                    size,
                    markdown: escape_markdown(&text),
                    layer: 0,
                };
                if crate::native::is_valid_text(&text) {
                    page.texts.push(text);
                } else {
                    left_out.unknown += 1;
                }
            }
        }
    }
    Ok(pages)
}

/// Something on the canvas, in Rnote's units.
enum Item {
    /// A pen stroke, or the lines a shape is drawn with.
    Strokes(Vec<Line>),
    Text {
        position: (f64, f64),
        width: f64,
        /// The font size, if the file gives one.
        size: Option<f64>,
        text: String,
    },
}

impl Item {
    /// `None` for images.
    fn from_stroke(stroke: RnoteStroke, highlighter: bool) -> Option<Self> {
        let item = match stroke {
            RnoteStroke::Brush { path, style } => {
                let mut line = Line::new(&style, highlighter);
                path.add_points(&mut line, style.options().curve());
                Item::Strokes(vec![line])
            }
            RnoteStroke::Shape { shape, style } => Item::Strokes(shape.lines(&style)),
            RnoteStroke::Text {
                text,
                transform,
                text_style,
            } => Item::Text {
                position: transform.apply((0.0, 0.0)),
                width: text_style.max_width.unwrap_or(DEFAULT_TEXT_WIDTH),
                size: text_style.font_size,
                text,
            },
            RnoteStroke::VectorImage(_) | RnoteStroke::BitmapImage(_) => return None,
        };
        Some(item)
    }

    /// The middle of the item's bounds, which decides its page.
    fn center(&self) -> (f64, f64) {
        match self {
            Item::Strokes(lines) => {
                let points = lines.iter().flat_map(|line| &line.points);
                let mut min = (f64::INFINITY, f64::INFINITY);
                let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                for &(x, y, _) in points {
                    min = (min.0.min(x), min.1.min(y));
                    max = (max.0.max(x), max.1.max(y));
                }
                if min.0 > max.0 {
                    return (0.0, 0.0);
                }
                ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0)
            }
            Item::Text { position, .. } => *position,
        }
    }
}

/// A line on the canvas in Rnote's units: points with their pressure.
struct Line {
    width: f64,
    color: Color,
    brush: Brush,
    points: Vec<(f64, f64, f64)>,
}

impl Line {
    fn new(style: &Style, highlighter: bool) -> Self {
        let options = style.options();
        Self {
            width: options.stroke_width,
            color: options
                .stroke_color
                .map_or(Color::BLACK, RnoteColor::to_color),
            brush: if highlighter {
                Brush::Highlighter
            } else {
                Brush::Pen
            },
            points: Vec::new(),
        }
    }

    /// A line of constant width along straight edges through `points`,
    /// for shapes.
    ///
    /// Kritzel draws strokes as smooth curves through their points. Points
    /// close together along each edge keep the edges straight and the
    /// corners sharp.
    fn through(style: &Style, points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let mut line = Self::new(style, false);
        for (x, y) in points {
            if let Some(&(last_x, last_y, _)) = line.points.last() {
                let length = (x - last_x).hypot(y - last_y);
                // Capped, so a damaged file with a huge shape cannot fill
                // the memory.
                let steps = (length / SHAPE_STEP).ceil().clamp(1.0, MAX_EDGE_STEPS) as usize;
                for step in 1..steps {
                    let t = step as f64 / steps as f64;
                    line.push((last_x + (x - last_x) * t, last_y + (y - last_y) * t), 1.0);
                }
            }
            line.push((x, y), 1.0);
        }
        line
    }

    fn push(&mut self, (x, y): (f64, f64), pressure: f64) {
        self.points.push((x, y, pressure));
    }

    /// Adds points along a Bézier curve from the last point to `end`.
    /// `controls` are its one or two control points.
    fn curve_to(&mut self, controls: &[[f64; 2]], end: &Element) {
        let Some(&(x, y, start_pressure)) = self.points.last() else {
            self.push(end.position(), end.pressure);
            return;
        };
        for step in 1..=CURVE_STEPS {
            let t = step as f64 / CURVE_STEPS as f64;
            let point = bezier((x, y), controls, end.position(), t);
            self.push(point, start_pressure + (end.pressure - start_pressure) * t);
        }
    }

    fn into_stroke(self, scale: f64, to_page: impl Fn((f64, f64)) -> (f32, f32)) -> Stroke {
        let mut stroke = Stroke::new((self.width * scale) as f32, self.color);
        stroke.brush = self.brush;
        for (x, y, pressure) in self.points {
            let (x, y) = to_page((x, y));
            stroke.push(StrokePoint {
                x,
                y,
                pressure: pressure.clamp(0.0, 1.0) as f32,
                // Rnote does not store when points were made.
                time_ms: 0,
                tilt: (0.0, 0.0),
            });
        }
        stroke
    }
}

/// The point at `t` (0 to 1) on a Bézier curve with one or two control
/// points.
fn bezier(start: (f64, f64), controls: &[[f64; 2]], end: (f64, f64), t: f64) -> (f64, f64) {
    let lerp = |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    // De Casteljau: interpolate between neighbors until one point is left.
    let mut points: Vec<(f64, f64)> = std::iter::once(start)
        .chain(controls.iter().map(|&[x, y]| (x, y)))
        .chain(std::iter::once(end))
        .collect();
    while points.len() > 1 {
        points = points
            .windows(2)
            .map(|pair| lerp(pair[0], pair[1]))
            .collect();
    }
    points[0]
}

/// Escapes characters that Markdown would treat as formatting, since Rnote
/// text is plain text.
fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        // Characters that only matter at the start of a line: headings,
        // lists and quotes.
        let trimmed = line.trim_start_matches(' ');
        escaped.push_str(&line[..line.len() - trimmed.len()]);
        if trimmed.starts_with(['#', '-', '+', '=', '>']) {
            escaped.push('\\');
        }
        // "1." or "1)" followed by a space starts a numbered list.
        let after_digits = trimmed.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = trimmed.len() - after_digits.len();
        let numbered_list = digits > 0
            && after_digits.starts_with(['.', ')'])
            && after_digits[1..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace);
        for (index, c) in trimmed.char_indices() {
            let list_marker = numbered_list && index == digits;
            if list_marker || matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '~' | '|') {
                escaped.push('\\');
            }
            escaped.push(c);
        }
    }
    escaped
}

// The structures below mirror Rnote's JSON. Fields Kritzel does not use are
// not listed; serde skips them.

#[derive(Deserialize)]
struct FileWrapper {
    version: String,
    data: Value,
}

#[derive(Deserialize)]
struct Config {
    format: Format,
    background: Background,
    layout: Layout,
}

#[derive(Deserialize)]
struct Format {
    width: f64,
    height: f64,
    dpi: f64,
}

#[derive(Deserialize)]
struct Background {
    pattern: String,
}

impl Background {
    /// The closest Kritzel paper. Isometric patterns have no match and get
    /// the regular one.
    fn paper(&self) -> Paper {
        match self.pattern.as_str() {
            "lines" => Paper::Lined,
            "grid" | "isometric_grid" => Paper::Squared,
            "dots" | "isometric_dots" => Paper::Dotted,
            _ => Paper::Blank,
        }
    }
}

#[derive(Deserialize)]
enum Layout {
    #[serde(rename = "fixed_size")]
    FixedSize,
    #[serde(rename = "continuous_vertical", alias = "endless_vertical")]
    ContinuousVertical,
    #[serde(rename = "semi_infinite")]
    SemiInfinite,
    #[serde(rename = "infinite")]
    Infinite,
}

impl Layout {
    fn grows_sideways(&self) -> bool {
        matches!(self, Layout::SemiInfinite | Layout::Infinite)
    }
}

/// The size of the canvas.
#[derive(Deserialize)]
struct Extent {
    height: f64,
}

/// When a stroke was made and on which layer.
#[derive(Deserialize)]
struct Chrono {
    t: u64,
    #[serde(default)]
    layer: Value,
}

impl Chrono {
    /// Rnote 0.5 wrote "Highlighter", later versions "highlighter".
    fn is_highlighter(&self) -> bool {
        self.layer
            .as_str()
            .is_some_and(|layer| layer.eq_ignore_ascii_case("highlighter"))
    }
}

#[derive(Deserialize)]
enum RnoteStroke {
    #[serde(rename = "brushstroke")]
    Brush { path: PenPath, style: Style },
    #[serde(rename = "shapestroke")]
    Shape { shape: Shape, style: Style },
    #[serde(rename = "textstroke")]
    Text {
        text: String,
        transform: Transform,
        text_style: TextStyle,
    },
    #[serde(rename = "vectorimage")]
    VectorImage(serde::de::IgnoredAny),
    #[serde(rename = "bitmapimage")]
    BitmapImage(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PenPath {
    Current {
        start: Element,
        segments: Vec<Segment>,
    },
    /// Before 0.5.9, a path was a list of segments with start and end each.
    Old(Vec<OldSegment>),
}

impl PenPath {
    fn add_points(&self, line: &mut Line, curve: PressureCurve) {
        match self {
            PenPath::Current { start, segments } => {
                line.push(start.position(), start.pressure);
                for segment in segments {
                    match segment {
                        Segment::Line { end } => line.push(end.position(), end.pressure),
                        Segment::QuadBez { cp, end } => line.curve_to(&[*cp], end),
                        Segment::CubBez { cp1, cp2, end } => line.curve_to(&[*cp1, *cp2], end),
                    }
                }
            }
            PenPath::Old(segments) => {
                for segment in segments {
                    let (start, end) = match segment {
                        OldSegment::Dot { element } => (element, None),
                        OldSegment::Line { start, end } => (start, Some((end, vec![]))),
                        OldSegment::QuadBez { start, cp, end } => (start, Some((end, vec![*cp]))),
                        OldSegment::CubBez {
                            start,
                            cp1,
                            cp2,
                            end,
                        } => (start, Some((end, vec![*cp1, *cp2]))),
                    };
                    // Each segment starts where the last one ended.
                    if line.points.last() != Some(&(start.pos[0], start.pos[1], start.pressure)) {
                        line.push(start.position(), start.pressure);
                    }
                    if let Some((end, controls)) = end {
                        if controls.is_empty() {
                            line.push(end.position(), end.pressure);
                        } else {
                            line.curve_to(&controls, end);
                        }
                    }
                }
            }
        }
        // Rnote draws a point as wide as the stroke width times the curve's
        // factor. The Kritzel pressure with the same factor keeps the width.
        for point in &mut line.points {
            let factor = curve.width_factor(point.2) as f32;
            point.2 = f64::from(kritzel_ink::pressure_for_width_factor(factor));
        }
    }
}

#[derive(Deserialize)]
enum Segment {
    #[serde(rename = "lineto", alias = "line")]
    Line { end: Element },
    #[serde(rename = "quadbezto", alias = "quadbez")]
    QuadBez { cp: [f64; 2], end: Element },
    #[serde(rename = "cubbezto", alias = "cubbez")]
    CubBez {
        cp1: [f64; 2],
        cp2: [f64; 2],
        end: Element,
    },
}

#[derive(Deserialize)]
enum OldSegment {
    #[serde(rename = "dot")]
    Dot { element: Element },
    #[serde(rename = "line")]
    Line { start: Element, end: Element },
    #[serde(rename = "quadbez")]
    QuadBez {
        start: Element,
        cp: [f64; 2],
        end: Element,
    },
    #[serde(rename = "cubbez")]
    CubBez {
        start: Element,
        cp1: [f64; 2],
        cp2: [f64; 2],
        end: Element,
    },
}

#[derive(Deserialize)]
struct Element {
    pos: [f64; 2],
    #[serde(default = "full_pressure")]
    pressure: f64,
}

fn full_pressure() -> f64 {
    1.0
}

impl Element {
    fn position(&self) -> (f64, f64) {
        (self.pos[0], self.pos[1])
    }
}

#[derive(Deserialize)]
enum Style {
    #[serde(rename = "smooth")]
    Smooth(StyleOptions),
    #[serde(rename = "rough")]
    Rough(StyleOptions),
    #[serde(rename = "textured")]
    Textured(StyleOptions),
}

impl Style {
    fn options(&self) -> &StyleOptions {
        match self {
            Style::Smooth(options) | Style::Rough(options) | Style::Textured(options) => options,
        }
    }
}

#[derive(Deserialize)]
struct StyleOptions {
    stroke_width: f64,
    stroke_color: Option<RnoteColor>,
    pressure_curve: Option<PressureCurve>,
}

impl StyleOptions {
    fn curve(&self) -> PressureCurve {
        self.pressure_curve.unwrap_or(PressureCurve::Linear)
    }
}

/// How Rnote turns pressure into width.
#[derive(Debug, Clone, Copy, Deserialize)]
enum PressureCurve {
    #[serde(rename = "const")]
    Const,
    #[serde(rename = "linear")]
    Linear,
    #[serde(rename = "sqrt")]
    Sqrt,
    #[serde(rename = "cbrt")]
    Cbrt,
    #[serde(rename = "pow2")]
    Pow2,
    #[serde(rename = "pow3")]
    Pow3,
}

impl PressureCurve {
    /// Share of the stroke width Rnote draws at `pressure`.
    fn width_factor(self, pressure: f64) -> f64 {
        match self {
            PressureCurve::Const => 1.0,
            PressureCurve::Linear => pressure,
            PressureCurve::Sqrt => pressure.sqrt(),
            PressureCurve::Cbrt => pressure.cbrt(),
            PressureCurve::Pow2 => pressure.powi(2),
            PressureCurve::Pow3 => pressure.powi(3),
        }
    }
}

/// A color with channels from 0 to 1. Kritzel's ink is opaque, so alpha
/// is dropped.
#[derive(Deserialize, Clone, Copy)]
struct RnoteColor {
    r: f64,
    g: f64,
    b: f64,
}

impl RnoteColor {
    fn to_color(self) -> Color {
        let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color::rgb(channel(self.r), channel(self.g), channel(self.b))
    }
}

#[derive(Deserialize)]
enum Shape {
    #[serde(rename = "line")]
    Line { start: [f64; 2], end: [f64; 2] },
    #[serde(rename = "arrow")]
    Arrow { start: [f64; 2], tip: [f64; 2] },
    #[serde(rename = "rect")]
    Rectangle {
        cuboid: Cuboid,
        transform: Transform,
    },
    #[serde(rename = "ellipse")]
    Ellipse {
        radii: [f64; 2],
        transform: Transform,
    },
    #[serde(rename = "quadbez")]
    QuadBez {
        start: [f64; 2],
        cp: [f64; 2],
        end: [f64; 2],
    },
    #[serde(rename = "cubbez")]
    CubBez {
        start: [f64; 2],
        cp1: [f64; 2],
        cp2: [f64; 2],
        end: [f64; 2],
    },
    #[serde(rename = "polyline")]
    Polyline {
        start: [f64; 2],
        path: Vec<[f64; 2]>,
    },
    #[serde(rename = "polygon")]
    Polygon {
        start: [f64; 2],
        path: Vec<[f64; 2]>,
    },
}

impl Shape {
    /// The lines that draw the shape's outline. Fills are left out.
    fn lines(&self, style: &Style) -> Vec<Line> {
        let point = |[x, y]: [f64; 2]| (x, y);
        let curve = |start: [f64; 2], controls: &[[f64; 2]], end: [f64; 2]| {
            (0..=SHAPE_CURVE_STEPS)
                .map(|step| {
                    let t = step as f64 / SHAPE_CURVE_STEPS as f64;
                    bezier(point(start), controls, point(end), t)
                })
                .collect::<Vec<_>>()
        };
        let line = |points: Vec<(f64, f64)>| Line::through(style, points);
        match self {
            Shape::Line { start, end } => vec![line(vec![point(*start), point(*end)])],
            Shape::Arrow { start, tip } => {
                let (start, tip) = (point(*start), point(*tip));
                let angle = (start.1 - tip.1).atan2(start.0 - tip.0);
                let head = |turn: f64| {
                    let angle = angle + turn;
                    (
                        tip.0 + ARROW_HEAD_LENGTH * angle.cos(),
                        tip.1 + ARROW_HEAD_LENGTH * angle.sin(),
                    )
                };
                let spread = std::f64::consts::FRAC_PI_6;
                vec![
                    line(vec![start, tip]),
                    line(vec![head(spread), tip, head(-spread)]),
                ]
            }
            Shape::Rectangle { cuboid, transform } => {
                let [x, y] = cuboid.half_extents;
                let corners = [(-x, -y), (x, -y), (x, y), (-x, y), (-x, -y)];
                vec![line(corners.map(|corner| transform.apply(corner)).to_vec())]
            }
            Shape::Ellipse { radii, transform } => {
                let points = (0..=ELLIPSE_STEPS).map(|step| {
                    let angle = std::f64::consts::TAU * step as f64 / ELLIPSE_STEPS as f64;
                    transform.apply((radii[0] * angle.cos(), radii[1] * angle.sin()))
                });
                vec![line(points.collect())]
            }
            Shape::QuadBez { start, cp, end } => vec![line(curve(*start, &[*cp], *end))],
            Shape::CubBez {
                start,
                cp1,
                cp2,
                end,
            } => vec![line(curve(*start, &[*cp1, *cp2], *end))],
            Shape::Polyline { start, path } => {
                let points = std::iter::once(start).chain(path).map(|p| point(*p));
                vec![line(points.collect())]
            }
            Shape::Polygon { start, path } => {
                let points = std::iter::once(start)
                    .chain(path)
                    .chain(std::iter::once(start))
                    .map(|p| point(*p));
                vec![line(points.collect())]
            }
        }
    }
}

#[derive(Deserialize)]
struct Cuboid {
    half_extents: [f64; 2],
}

/// A 2D affine transformation as a 3×3 matrix, stored column by column.
#[derive(Deserialize)]
struct Transform {
    affine: [f64; 9],
}

impl Transform {
    fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let m = &self.affine;
        (m[0] * x + m[3] * y + m[6], m[1] * x + m[4] * y + m[7])
    }
}

#[derive(Deserialize)]
struct TextStyle {
    max_width: Option<f64>,
    font_size: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/tests/data/rnote/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn gzip(json: &str) -> Vec<u8> {
        use std::io::Write;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(json.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    fn stroke_count(document: &Document) -> usize {
        document.pages().iter().map(|page| page.strokes.len()).sum()
    }

    #[test]
    fn imports_every_kind_of_stroke_of_the_current_format() {
        let import = import(&fixture("v0-14-2.rnote")).unwrap();
        assert_eq!(
            import.left_out,
            LeftOut {
                images: 1,
                unknown: 0
            }
        );

        let pages = import.document.pages();
        assert_eq!(pages.len(), 2);
        let page = &pages[0];
        // 1123 × 1587 pixels at 96 dpi.
        assert_eq!(
            page.size,
            PageSize {
                width: 842.25,
                height: 1190.25
            }
        );
        assert_eq!(page.paper, Paper::Lined);
        // Pen, highlighter, and the shapes: line, arrow (two lines),
        // rectangle, ellipse, two curves, polyline and polygon.
        assert_eq!(page.strokes.len(), 11);
        assert_eq!(pages[1].strokes.len(), 1);

        let highlighter = &page.strokes[1];
        assert_eq!(highlighter.brush, Brush::Highlighter);
        assert_eq!(highlighter.color, Color::rgb(255, 230, 0));
        assert_eq!(highlighter.width, 12.0);

        // The text keeps its characters but does not turn into Markdown.
        assert_eq!(page.texts.len(), 1);
        let text = &page.texts[0];
        assert_eq!(
            text.markdown,
            "\\# Not a heading \\*but plain\\*\n1\\. text"
        );
        assert_eq!((text.x, text.y, text.width), (75.0, 487.5, 300.0));
    }

    #[test]
    fn pen_strokes_keep_pressure_and_follow_curves() {
        let import = import(&fixture("v0-14-2.rnote")).unwrap();
        let pen = &import.document.pages()[0].strokes[0];
        assert_eq!(pen.brush, Brush::Pen);
        assert_eq!(pen.width, 2.25);
        // Start, 8 straight segments, then 8 points on each of two curves.
        assert_eq!(pen.points.len(), 1 + 8 + 2 * CURVE_STEPS);
        assert_eq!((pen.points[0].x, pen.points[0].y), (75.0, 75.0));
        assert_eq!(pen.points[0].pressure, 0.0);
        // Rnote draws this point at 80 % of the width, Kritzel too.
        let after_line = &pen.points[8];
        assert!((kritzel_ink::width_factor(after_line.pressure) - 0.8).abs() < 1e-6);
    }

    #[test]
    fn shapes_are_transformed() {
        let import = import(&fixture("v0-14-2.rnote")).unwrap();
        let strokes = &import.document.pages()[0].strokes;
        // The rectangle is 100 × 50, turned by 30° around (450, 325).
        let rectangle = &strokes[5];
        let corner = rectangle.points[0];
        let expected = (
            (450.0 - 50.0 * 0.866 + 25.0 * 0.5) * 0.75,
            (325.0 - 50.0 * 0.5 - 25.0 * 0.866) * 0.75,
        );
        assert!((corner.x - expected.0 as f32).abs() < 1e-3);
        assert!((corner.y - expected.1 as f32).abs() < 1e-3);
        // The polygon is closed.
        let polygon = &strokes[10];
        assert_eq!(polygon.points.first(), polygon.points.last());
    }

    #[test]
    fn imports_files_of_older_versions() {
        // Version, pages, strokes and text boxes in each test file.
        let files = [
            ("v0-5-5.rnote", 7, 4, 0),
            ("v0-5-13.rnote", 3, 5, 1),
            ("v0-6-0.rnote", 3, 6, 1),
            ("v0-9-0.rnote", 1, 5, 1),
        ];
        for (name, pages, strokes, texts) in files {
            let import = import(&fixture(name)).unwrap_or_else(|error| panic!("{name}: {error:?}"));
            let document = &import.document;
            assert_eq!(import.left_out, LeftOut::default(), "{name}");
            assert_eq!(document.pages().len(), pages, "{name}");
            assert_eq!(stroke_count(document), strokes, "{name}");
            let text_count: usize = document.pages().iter().map(|page| page.texts.len()).sum();
            assert_eq!(text_count, texts, "{name}");
            let points: usize = document
                .pages()
                .iter()
                .flat_map(|page| &page.strokes)
                .map(|stroke| stroke.points.len())
                .sum();
            assert!(points > strokes * 2, "{name}");
        }
    }

    #[test]
    fn infinite_canvas_keeps_only_pages_with_content() {
        let import = import(&fixture("v0-9-0.rnote")).unwrap();
        let page = &import.document.pages()[0];
        assert_eq!(page.paper, Paper::Dotted);
        assert!(
            page.strokes
                .iter()
                .any(|stroke| stroke.brush == Brush::Highlighter)
        );
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(import(b"not gzip"), Err(RnoteError::NotRnote));
        assert_eq!(import(&gzip("{}")), Err(RnoteError::NotRnote));
        assert_eq!(
            import(&gzip(r#"{"version": "0.4.0", "data": {}}"#)),
            Err(RnoteError::TooOld("0.4.0".to_owned()))
        );
        assert_eq!(
            import(&gzip(r#"{"version": "0.99.0", "data": {}}"#)),
            Err(RnoteError::TooNew("0.99.0".to_owned()))
        );
        assert!(matches!(
            import(&gzip(r#"{"version": "0.14.2", "data": {}}"#)),
            Err(RnoteError::Damaged(_))
        ));
    }

    #[test]
    fn unknown_strokes_are_counted() {
        let json = r#"{"version": "0.14.2", "data": {"engine_snapshot": {
            "document": {"config": {
                "format": {"width": 800.0, "height": 1000.0, "dpi": 96.0},
                "background": {"pattern": "none"}, "layout": "fixed_size"},
                "x": 0.0, "y": 0.0, "width": 800.0, "height": 1000.0},
            "stroke_components": [{"value": null}, {"value": {"sticker": {}}}],
            "chrono_components": [{"value": null}, {"value": {"t": 1}}]}}}"#;
        let import = import(&gzip(json)).unwrap();
        assert_eq!(
            import.left_out,
            LeftOut {
                images: 0,
                unknown: 1
            }
        );
        assert_eq!(import.document.pages().len(), 1);
    }

    #[test]
    fn too_many_pages_are_refused() {
        let json = r#"{"version": "0.14.2", "data": {"engine_snapshot": {
            "document": {"config": {
                "format": {"width": 800.0, "height": 1e-9, "dpi": 96.0},
                "background": {"pattern": "none"}, "layout": "fixed_size"},
                "x": 0.0, "y": 0.0, "width": 800.0, "height": 1e300},
            "stroke_components": [], "chrono_components": []}}}"#;
        assert!(matches!(import(&gzip(json)), Err(RnoteError::Damaged(_))));
    }

    #[test]
    fn huge_shapes_stay_small() {
        let json = r#"{"version": "0.14.2", "data": {"engine_snapshot": {
            "document": {"config": {
                "format": {"width": 800.0, "height": 1000.0, "dpi": 96.0},
                "background": {"pattern": "none"}, "layout": "infinite"},
                "x": 0.0, "y": 0.0, "width": 800.0, "height": 1000.0},
            "stroke_components": [{"value": {"shapestroke": {
                "shape": {"line": {"start": [0.0, 0.0], "end": [1e300, 0.0]}},
                "style": {"smooth": {"stroke_width": 1.0, "stroke_color": null}}}}}],
            "chrono_components": [{"value": {"t": 1}}]}}}"#;
        let import = import(&gzip(json)).unwrap();
        // Its far end does not fit an f32, so loading the notebook would
        // fail: it is left out instead.
        assert_eq!(stroke_count(&import.document), 0);
        assert_eq!(import.left_out.unknown, 1);
    }

    #[test]
    fn what_kritzel_could_not_load_again_is_left_out() {
        let json = |format_width: f64, text: &str| {
            format!(
                r#"{{"version": "0.14.2", "data": {{"engine_snapshot": {{
            "document": {{"config": {{
                "format": {{"width": {format_width}, "height": 1000.0, "dpi": 96.0}},
                "background": {{"pattern": "none"}}, "layout": "infinite"}},
                "x": 0.0, "y": 0.0, "width": 800.0, "height": 1000.0}},
            "stroke_components": [{{"value": {{"textstroke": {text}}}}}],
            "chrono_components": [{{"value": {{"t": 1}}}}]}}}}}}"#
            )
        };
        let text = |max_width: f64, font_size: f64| {
            format!(
                r#"{{"text": "Hi", "transform": {{"affine": [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 20.0, 1.0]}},
                "text_style": {{"font_size": {font_size}, "max_width": {max_width}}}}}"#
            )
        };

        // A page larger than Kritzel allows.
        assert!(import(&gzip(&json(1e6, &text(100.0, 16.0)))).is_err());
        // A text box without width.
        let import_of =
            |max_width, font_size| import(&gzip(&json(800.0, &text(max_width, font_size))));
        let without_width = import_of(0.0, 16.0).unwrap();
        assert_eq!(without_width.document.pages()[0].texts.len(), 0);
        assert_eq!(without_width.left_out.unknown, 1);
        // Text sizes beyond the range stop at its ends.
        let huge = import_of(100.0, 400.0).unwrap();
        assert_eq!(
            huge.document.pages()[0].texts[0].size,
            *TextBox::SIZES.end()
        );
        let tiny = import_of(100.0, 1.0).unwrap();
        assert_eq!(
            tiny.document.pages()[0].texts[0].size,
            *TextBox::SIZES.start()
        );
    }

    /// Damaged files must give an error, never a crash or a hang. Changes
    /// bytes of the test files at random, with a fixed seed so failures
    /// can be repeated. A light stand-in for fuzzing (roadmap E8.5).
    #[test]
    fn damaged_files_do_not_crash() {
        let mut seed: u64 = 0x5eed;
        let mut random = move || {
            // xorshift64
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for name in ["v0-5-5.rnote", "v0-9-0.rnote", "v0-14-2.rnote"] {
            let mut json = Vec::new();
            MultiGzDecoder::new(&fixture(name)[..])
                .read_to_end(&mut json)
                .unwrap();
            for _ in 0..200 {
                let mut damaged = json.clone();
                for _ in 0..1 + random() % 4 {
                    let index = random() as usize % damaged.len();
                    damaged[index] = b"0123456789-.e,:{}[]\"x"[random() as usize % 20];
                }
                let _ = import(&gzip(&String::from_utf8_lossy(&damaged)));
            }
        }
    }

    #[test]
    fn markdown_characters_are_escaped() {
        assert_eq!(escape_markdown("- a_b"), "\\- a\\_b");
        assert_eq!(escape_markdown("  12) x\n# y"), "  12\\) x\n\\# y");
        assert_eq!(escape_markdown("3.5 kg"), "3.5 kg");
    }
}
