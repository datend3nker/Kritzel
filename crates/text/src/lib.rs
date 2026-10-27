//! Text boxes: their Markdown laid out as outlines of glyphs, ready to be
//! filled on screen or in a PDF. See ADR 0010
//! (`docs/decisions/0010-text-with-cosmic-text.md`).
//!
//! Supported Markdown: headings, *emphasis*, **strong**, lists, `code` and
//! code blocks, and from GitHub and Obsidian: tables, task lists,
//! ~~strikethrough~~, ==highlight==, colors (`{red}text{/red}`,
//! `=={yellow}marker==`), links and `[[wiki links]]`
//! (underlined), footnotes, quotes and callouts (`> [!note]`), and
//! formulas `$…$` and `$$…$$` (see `formula`), colored code (see `code`)
//! and Mermaid diagrams (see `diagram`). Everything else shows as plain
//! text. A single line
//! break breaks the line, as people expect in notes.

mod code;
mod convert;
mod diagram;
mod formula;

pub use convert::{html_from_markdown, markdown_from_html};
pub use formula::{Formula, typeset as typeset_formula};

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping, Style,
    SwashCache, Weight,
};
use pulldown_cmark::{
    BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
};

/// Size of normal text, in points, unless a text box asks for another;
/// headings, code and formulas follow it.
pub const BODY_SIZE: f32 = 12.0;

/// Line height as a multiple of the font size.
const LINE_HEIGHT: f32 = 1.3;

/// One step of drawing a glyph's outline, in points, with y pointing down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCommand {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    /// Control point, then end point.
    QuadTo(f32, f32, f32, f32),
    /// Two control points, then end point.
    CurveTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A text box's text, laid out: the outlines of all glyphs, relative to the
/// box's top left corner, and the height the text takes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    /// Fill these with the nonzero rule to draw the text, including the
    /// lines of strikethrough and underline.
    pub outline: Vec<PathCommand>,
    /// Areas marked with `==highlight==`, to fill in a marker color before
    /// the text.
    pub highlights: Vec<Highlight>,
    /// Outlines of colored text, such as highlighted code, filled in the
    /// color of their `Ink` after `outline`.
    pub inked: Vec<(Ink, Vec<PathCommand>)>,
    /// Places that do something when tapped: task boxes and links.
    pub actions: Vec<(Rect, Action)>,
    pub height: f32,
}

/// An area marked with `==highlight==`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight {
    pub area: Rect,
    /// The color of `=={green}highlight==` as red, green and blue; `None`
    /// for the usual marker yellow.
    pub color: Option<(u8, u8, u8)>,
}

/// What tapping a place in a text box does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Ticks or unticks the task list box at `range` in the Markdown, the
    /// `[ ]` or `[x]`; see `toggle_task`.
    ToggleTask { range: std::ops::Range<usize> },
    /// Opens a web or mail link, or a `kritzel://` link to a page of a
    /// notebook, which the app follows.
    OpenLink { url: String },
    /// Opens the notebook named `name`, from a `[[wiki link]]`.
    OpenNote { name: String },
}

/// The action at (`x`, `y`) in the text box with `markdown` laid out at
/// `width` with text of `size`, in points relative to the box.
pub fn action_at(markdown: &str, width: f32, size: f32, x: f32, y: f32) -> Option<Action> {
    layout(markdown, width, size)
        .actions
        .iter()
        .find(|(rect, _)| {
            (rect.x..=rect.x + rect.width).contains(&x)
                && (rect.y..=rect.y + rect.height).contains(&y)
        })
        .map(|(_, action)| action.clone())
}

/// `markdown` with the task list box at `range` ticked if it was not, and
/// unticked if it was.
pub fn toggle_task(markdown: &str, range: std::ops::Range<usize>) -> String {
    let Some(marker) = markdown.get(range.clone()) else {
        return markdown.to_owned();
    };
    let toggled = if marker.contains(' ') { "[x]" } else { "[ ]" };
    format!(
        "{}{toggled}{}",
        &markdown[..range.start],
        &markdown[range.end..]
    )
}

/// The colors of highlighted code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Keyword,
    String,
    Comment,
    Number,
    /// A color of a diagram, as red, green and blue.
    Color(u8, u8, u8),
}

impl Ink {
    const ALL: [Ink; 4] = [Ink::Keyword, Ink::String, Ink::Comment, Ink::Number];

    /// The color as red, green and blue, from the GNOME palette, dark
    /// enough to read on white paper.
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Ink::Keyword => (0x81, 0x3d, 0x9c),
            Ink::String => (0x26, 0xa2, 0x69),
            Ink::Comment => (0x77, 0x76, 0x7b),
            Ink::Number => (0xc6, 0x46, 0x00),
            Ink::Color(red, green, blue) => (red, green, blue),
        }
    }
}

/// The colors text and markers can have, named as in `{red}text{/red}` and
/// `=={red}marker==`: the English or the German name, then the color of
/// text (dark enough to read on white paper) and of a marker (light, since
/// it is multiplied with the page); from the GNOME palette.
const PALETTE: [PaletteColor; 7] = [
    PaletteColor::new(["red", "rot"], (0xc0, 0x1c, 0x28), (0xf6, 0x61, 0x51)),
    PaletteColor::new(["orange", "orange"], (0xc6, 0x46, 0x00), (0xff, 0xbe, 0x6f)),
    PaletteColor::new(["yellow", "gelb"], (0x9c, 0x6e, 0x00), (0xf8, 0xe4, 0x5c)),
    PaletteColor::new(["green", "grün"], (0x26, 0xa2, 0x69), (0x8f, 0xf0, 0xa4)),
    PaletteColor::new(["blue", "blau"], (0x1c, 0x71, 0xd8), (0x99, 0xc1, 0xf1)),
    PaletteColor::new(["purple", "lila"], (0x81, 0x3d, 0x9c), (0xdc, 0x8a, 0xdd)),
    PaletteColor::new(["brown", "braun"], (0x86, 0x5e, 0x3c), (0xcd, 0xab, 0x8f)),
];

struct PaletteColor {
    names: [&'static str; 2],
    text: (u8, u8, u8),
    marker: (u8, u8, u8),
}

impl PaletteColor {
    const fn new(names: [&'static str; 2], text: (u8, u8, u8), marker: (u8, u8, u8)) -> Self {
        Self {
            names,
            text,
            marker,
        }
    }
}

/// How many colors there are; their numbers go from 1 to this.
pub const COLORS: usize = PALETTE.len();

/// The color of text with this number, as red, green and blue.
pub fn text_color(number: usize) -> (u8, u8, u8) {
    PALETTE[number - 1].text
}

/// The color of a marker with this number, as red, green and blue.
pub fn marker_color(number: usize) -> (u8, u8, u8) {
    PALETTE[number - 1].marker
}

/// The number of the color called `name` in `PALETTE`, counted from 1.
fn palette_number(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    PALETTE
        .iter()
        .position(|color| color.names.contains(&name.as_str()))
        .map(|index| index + 1)
}

/// A rectangle relative to the text box, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Bits of a glyph's metadata: which lines go with it. The bits from
/// `ACTION_SHIFT` up hold the number of its action, see `Layout::actions`.
const STRIKE: usize = 1;
const UNDERLINE: usize = 1 << 1;
const HIGHLIGHT: usize = 1 << 2;
const ACTION_SHIFT: usize = 8;
/// Actions get 12 bits, formulas the bits above.
const ACTION_MASK: usize = 0xfff;
const FORMULA_SHIFT: usize = 20;
/// Formulas get 8 bits, so at most this many per text box are typeset.
const MAX_FORMULAS: usize = 0xff;
/// The ink of highlighted code, counted from 1, in the bits from here.
const INK_SHIFT: usize = 28;
/// Inks of code get 3 bits; the colors the bits from `TEXT_COLOR_SHIFT`;
/// diagrams, counted from 1, the bits from `DIAGRAM_SHIFT`.
const INK_MASK: usize = 0b111;
/// Colors of text and of a marker, counted from 1 in `PALETTE`, 3 bits
/// each.
const TEXT_COLOR_SHIFT: usize = 31;
const MARK_COLOR_SHIFT: usize = 34;
const COLOR_MASK: usize = 0b111;
const DIAGRAM_SHIFT: usize = 40;
// Diagrams need the bits above 40 of the metadata.
const _: () = assert!(usize::BITS >= 64, "Kritzel needs a 64-bit target");

/// Width of a no-break space as a share of the font size, for making room
/// for a formula; measured once.
static SPACE_WIDTH: std::sync::OnceLock<f32> = std::sync::OnceLock::new();

/// The fonts for diagrams, see `diagram_fonts`.
static DIAGRAM_FONTS: std::sync::OnceLock<Arc<usvg::fontdb::Database>> = std::sync::OnceLock::new();

/// The fonts of the system and a cache of glyph outlines. Loading the fonts
/// takes a moment, so it happens once, on first use.
static FONTS: LazyLock<Mutex<(FontSystem, SwashCache)>> =
    LazyLock::new(|| Mutex::new((FontSystem::new(), SwashCache::new())));

/// Layouts made recently, by text, width and size. Pages are drawn again
/// often, for example after every stroke, while their text rarely changes.
/// Shared, so a layout found here is not copied with all its outlines.
static LAYOUTS: LazyLock<Mutex<HashMap<LayoutKey, Arc<Layout>>>> = LazyLock::new(Mutex::default);

/// A layout's text, and the bits of its width and size.
type LayoutKey = (String, u32, u32);

/// How many layouts `LAYOUTS` keeps before it starts over.
const MAX_CACHED_LAYOUTS: usize = 256;

/// Lays out `markdown` to wrap at `width` points, with normal text of
/// `size` points.
pub fn layout(markdown: &str, width: f32, size: f32) -> Arc<Layout> {
    let key = (markdown.to_owned(), width.to_bits(), size.to_bits());
    let mut layouts = LAYOUTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(layout) = layouts.get(&key) {
        return layout.clone();
    }
    // Everything grows with the size: laid out at the normal size in a box
    // as much narrower, then scaled up.
    let factor = size / BODY_SIZE;
    let layout = Arc::new(match factor.is_finite() && factor > 0.0 {
        true => layout_uncached(markdown, width / factor).scaled(factor),
        false => layout_uncached(markdown, width),
    });
    if layouts.len() >= MAX_CACHED_LAYOUTS {
        layouts.clear();
    }
    layouts.insert(key, layout.clone());
    layout
}

/// How tall a text box with `markdown` is at `width` with text of `size`,
/// in points: as its layout, but at least one line, so an empty box can
/// still be touched.
pub fn box_height(markdown: &str, width: f32, size: f32) -> f32 {
    layout(markdown, width, size).height.max(size * LINE_HEIGHT)
}

impl Layout {
    /// The layout `factor` times as large.
    fn scaled(self, factor: f32) -> Layout {
        if factor == 1.0 {
            return self;
        }
        let rect = |rect: Rect| Rect {
            x: rect.x * factor,
            y: rect.y * factor,
            width: rect.width * factor,
            height: rect.height * factor,
        };
        let outline = |outline: Vec<PathCommand>| -> Vec<PathCommand> {
            outline
                .into_iter()
                .map(|command| command.scaled(factor))
                .collect()
        };
        Layout {
            outline: outline(self.outline),
            highlights: self
                .highlights
                .into_iter()
                .map(|highlight| Highlight {
                    area: rect(highlight.area),
                    ..highlight
                })
                .collect(),
            inked: self
                .inked
                .into_iter()
                .map(|(ink, path)| (ink, outline(path)))
                .collect(),
            actions: self
                .actions
                .into_iter()
                .map(|(area, action)| (rect(area), action))
                .collect(),
            height: self.height * factor,
        }
    }
}

impl PathCommand {
    /// The command `factor` times as far from the origin.
    fn scaled(self, factor: f32) -> PathCommand {
        let f = factor;
        match self {
            PathCommand::MoveTo(x, y) => PathCommand::MoveTo(x * f, y * f),
            PathCommand::LineTo(x, y) => PathCommand::LineTo(x * f, y * f),
            PathCommand::QuadTo(cx, cy, x, y) => PathCommand::QuadTo(cx * f, cy * f, x * f, y * f),
            PathCommand::CurveTo(ax, ay, bx, by, x, y) => {
                PathCommand::CurveTo(ax * f, ay * f, bx * f, by * f, x * f, y * f)
            }
            PathCommand::Close => PathCommand::Close,
        }
    }
}

fn layout_uncached(markdown: &str, width: f32) -> Layout {
    let Parsed {
        spans,
        actions,
        formulas,
        diagrams,
    } = parse(markdown);
    let mut guard = FONTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (fonts, cache) = &mut *guard;
    let space = *SPACE_WIDTH.get_or_init(|| measure_space(fonts));
    let diagram_fonts = diagram_fonts(fonts);
    // Not valid Mermaid shows as source.
    let diagrams: Vec<Option<diagram::Diagram>> = diagrams
        .iter()
        .map(|source| diagram::draw(source, width, diagram_fonts))
        .collect();
    // Each formula's text becomes no-break spaces that take its room: as
    // wide as the formula, and large enough for the line to fit its
    // height. The formula is drawn there, see `decorate`.
    let spans: Vec<(String, TextStyle)> = spans
        .into_iter()
        .map(
            |(text, style)| match style.formula.checked_sub(1).map(|index| &formulas[index]) {
                Some(formula) => {
                    let size = style
                        .size
                        .max((formula.ascent + formula.descent) / LINE_HEIGHT * 1.1);
                    let count = (formula.width / (space * size)).ceil().max(1.0) as usize;
                    ("\u{a0}".repeat(count), TextStyle { size, ..style })
                }
                None => match style
                    .diagram
                    .checked_sub(1)
                    .and_then(|index| diagrams[index].as_ref())
                {
                    // A diagram takes the room of one no-break space so
                    // large that its line is as tall as the diagram.
                    Some(diagram) => (
                        "\u{a0}".to_owned(),
                        TextStyle {
                            size: diagram.height / LINE_HEIGHT,
                            ..style
                        },
                    ),
                    None => (text, style),
                },
            },
        )
        .collect();
    let mut placed = vec![false; formulas.len()];
    let mut drawn = vec![false; diagrams.len()];

    let body = Metrics::new(BODY_SIZE, BODY_SIZE * LINE_HEIGHT);
    let mut buffer = Buffer::new(fonts, body);
    buffer.set_size(Some(width.max(1.0)), None);
    buffer.set_rich_text(
        spans
            .iter()
            .map(|(text, style)| (text.as_str(), style.attrs())),
        &Attrs::new(),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fonts, false);

    let mut layout = Layout::default();
    for run in buffer.layout_runs() {
        layout.height = layout.height.max(run.line_top + run.line_height);
        for glyph in run.glyphs {
            decorate(&mut layout, glyph, &run, &actions);
            let formula = (glyph.metadata >> FORMULA_SHIFT) & MAX_FORMULAS;
            if let Some(index) = formula.checked_sub(1)
                && !std::mem::replace(&mut placed[index], true)
            {
                let formula = &formulas[index];
                let x = if formula.display {
                    ((width - formula.width) / 2.0).max(glyph.x)
                } else {
                    glyph.x
                };
                place_formula(&mut layout, formula, x, run.line_y);
            }
            let diagram = glyph.metadata >> DIAGRAM_SHIFT;
            if let Some(index) = diagram.checked_sub(1)
                && let Some(diagram) = &diagrams[index]
                && !std::mem::replace(&mut drawn[index], true)
            {
                // Centered, like a display formula.
                let left = ((width - diagram.width) / 2.0).max(0.0);
                for ((red, green, blue), outline) in &diagram.parts {
                    let moved = outline
                        .iter()
                        .map(|command| moved_by(*command, left, run.line_top))
                        .collect();
                    layout.inked.push((Ink::Color(*red, *green, *blue), moved));
                }
            }
            // Positions as exact numbers; cosmic-text's `physical` rounds
            // them to pixels, which only fits drawing pixels directly.
            let x = glyph.x + glyph.font_size * glyph.x_offset;
            let y = run.line_y + glyph.y - glyph.font_size * glyph.y_offset;
            let (key, _, _) = CacheKey::new(
                glyph.font_id,
                glyph.glyph_id,
                glyph.font_size,
                (0.0, 0.0),
                glyph.font_weight,
                glyph.cache_key_flags,
            );
            let Some(commands) = cache.get_outline_commands(fonts, key) else {
                continue;
            };
            // Font outlines have y pointing up.
            let at = |point: zeno::Point| (x + point.x, y - point.y);
            let ink = ((glyph.metadata >> INK_SHIFT) & INK_MASK)
                .checked_sub(1)
                .and_then(|index| Ink::ALL.get(index).copied())
                .or_else(|| {
                    ((glyph.metadata >> TEXT_COLOR_SHIFT) & COLOR_MASK)
                        .checked_sub(1)
                        .and_then(|index| PALETTE.get(index))
                        .map(|color| Ink::Color(color.text.0, color.text.1, color.text.2))
                });
            let target = match ink {
                Some(ink) => {
                    let index = match layout.inked.iter().position(|(known, _)| *known == ink) {
                        Some(index) => index,
                        None => {
                            layout.inked.push((ink, Vec::new()));
                            layout.inked.len() - 1
                        }
                    };
                    &mut layout.inked[index].1
                }
                None => &mut layout.outline,
            };
            for command in commands {
                use zeno::Command;
                target.push(match *command {
                    Command::MoveTo(p) => {
                        let (px, py) = at(p);
                        PathCommand::MoveTo(px, py)
                    }
                    Command::LineTo(p) => {
                        let (px, py) = at(p);
                        PathCommand::LineTo(px, py)
                    }
                    Command::QuadTo(c, p) => {
                        let ((cx, cy), (px, py)) = (at(c), at(p));
                        PathCommand::QuadTo(cx, cy, px, py)
                    }
                    Command::CurveTo(c1, c2, p) => {
                        let ((ax, ay), (bx, by), (px, py)) = (at(c1), at(c2), at(p));
                        PathCommand::CurveTo(ax, ay, bx, by, px, py)
                    }
                    Command::Close => PathCommand::Close,
                });
            }
        }
    }
    layout
}

/// Width of a no-break space as a share of the font size.
fn measure_space(fonts: &mut FontSystem) -> f32 {
    // The body style carries its own size, which the buffer's metrics do
    // not change.
    let size = TextStyle::BODY.size;
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size));
    buffer.set_text("\u{a0}", &TextStyle::BODY.attrs(), Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.w))
        .next()
        .filter(|width| *width > 0.0)
        .map_or(0.25, |width| width / size)
}

/// The fonts for diagrams, loaded on first use with the family of body text
/// as `sans-serif`, see `diagram::load_fonts`.
fn diagram_fonts(fonts: &mut FontSystem) -> &'static Arc<usvg::fontdb::Database> {
    DIAGRAM_FONTS.get_or_init(|| diagram::load_fonts(body_font_family(fonts).as_deref()))
}

/// Name of the font family body text is set in. cosmic-text picks an
/// installed font for `sans-serif`, possibly a fallback; the diagrams use
/// the same one, see `diagram_fonts`.
fn body_font_family(fonts: &mut FontSystem) -> Option<String> {
    let size = TextStyle::BODY.size;
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size));
    buffer.set_text("A", &TextStyle::BODY.attrs(), Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    let font = buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.font_id))
        .next()?;
    let face = fonts.db().face(font)?;
    face.families.first().map(|(name, _)| name.clone())
}

/// `command` moved right by `dx` and down by `dy`.
fn moved_by(command: PathCommand, dx: f32, dy: f32) -> PathCommand {
    match command {
        PathCommand::MoveTo(x, y) => PathCommand::MoveTo(x + dx, y + dy),
        PathCommand::LineTo(x, y) => PathCommand::LineTo(x + dx, y + dy),
        PathCommand::QuadTo(cx, cy, x, y) => PathCommand::QuadTo(cx + dx, cy + dy, x + dx, y + dy),
        PathCommand::CurveTo(ax, ay, bx, by, x, y) => {
            PathCommand::CurveTo(ax + dx, ay + dy, bx + dx, by + dy, x + dx, y + dy)
        }
        PathCommand::Close => PathCommand::Close,
    }
}

/// Adds the outline of `formula` with its left end at `x` and its baseline
/// at `baseline`.
fn place_formula(layout: &mut Layout, formula: &formula::Formula, x: f32, baseline: f32) {
    let at = |px: f32, py: f32| (x + px, baseline + py);
    layout
        .outline
        .extend(formula.outline.iter().map(|command| match *command {
            PathCommand::MoveTo(px, py) => {
                let (px, py) = at(px, py);
                PathCommand::MoveTo(px, py)
            }
            PathCommand::LineTo(px, py) => {
                let (px, py) = at(px, py);
                PathCommand::LineTo(px, py)
            }
            PathCommand::QuadTo(cx, cy, px, py) => {
                let ((cx, cy), (px, py)) = (at(cx, cy), at(px, py));
                PathCommand::QuadTo(cx, cy, px, py)
            }
            PathCommand::CurveTo(ax, ay, bx, by, px, py) => {
                let ((ax, ay), (bx, by), (px, py)) = (at(ax, ay), at(bx, by), at(px, py));
                PathCommand::CurveTo(ax, ay, bx, by, px, py)
            }
            PathCommand::Close => PathCommand::Close,
        }));
}

/// Adds the strikethrough, underline and highlight of `glyph`, if it has
/// any. Each glyph gets its own piece; neighbors touch, so the lines look
/// whole.
fn decorate(
    layout: &mut Layout,
    glyph: &cosmic_text::LayoutGlyph,
    run: &cosmic_text::LayoutRun,
    actions: &[Action],
) {
    let action = (glyph.metadata >> ACTION_SHIFT) & ACTION_MASK;
    if let Some(action) = action.checked_sub(1).and_then(|index| actions.get(index)) {
        let rect = Rect {
            x: glyph.x,
            y: run.line_top,
            width: glyph.w,
            height: run.line_height,
        };
        layout.actions.push((rect, action.clone()));
    }
    let size = glyph.font_size;
    let thickness = (size * 0.06).max(0.5);
    let mut line = |y: f32| {
        let (x, right, bottom) = (glyph.x, glyph.x + glyph.w, y + thickness);
        layout.outline.extend([
            PathCommand::MoveTo(x, y),
            PathCommand::LineTo(right, y),
            PathCommand::LineTo(right, bottom),
            PathCommand::LineTo(x, bottom),
            PathCommand::Close,
        ]);
    };
    if glyph.metadata & STRIKE != 0 {
        line(run.line_y - size * 0.3);
    }
    if glyph.metadata & UNDERLINE != 0 {
        line(run.line_y + size * 0.12);
    }
    if glyph.metadata & HIGHLIGHT != 0 {
        let color = ((glyph.metadata >> MARK_COLOR_SHIFT) & COLOR_MASK)
            .checked_sub(1)
            .and_then(|index| PALETTE.get(index))
            .map(|color| color.marker);
        layout.highlights.push(Highlight {
            area: Rect {
                x: glyph.x,
                y: run.line_top,
                width: glyph.w,
                height: run.line_height,
            },
            color,
        });
    }
}

/// The text of `markdown` as it reads on the page: Markdown syntax removed,
/// list markers kept. For formats without Markdown.
pub fn plain_text(markdown: &str) -> String {
    let text: String = spans(markdown).into_iter().map(|(text, _)| text).collect();
    text.trim_end().to_owned()
}

/// How a piece of text looks.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TextStyle {
    size: f32,
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    underline: bool,
    highlight: bool,
    /// The color of the text and of the marker, as in `PALETTE` counted
    /// from 1; 0 for the usual one.
    color: usize,
    mark_color: usize,
    /// Number of the action of this text, counted from 1; 0 for none.
    action: usize,
    /// Number of the formula this text stands for, counted from 1; 0 for
    /// none. Its text is the formula's source.
    formula: usize,
    /// The color of highlighted code, as in `Ink::ALL` counted from 1; 0
    /// for the text color.
    ink: usize,
    /// Number of the Mermaid diagram this text stands for, counted from 1;
    /// 0 for none. Its text is the diagram's source.
    diagram: usize,
}

impl TextStyle {
    const BODY: TextStyle = TextStyle {
        size: BODY_SIZE,
        bold: false,
        italic: false,
        code: false,
        strike: false,
        underline: false,
        highlight: false,
        color: 0,
        mark_color: 0,
        action: 0,
        formula: 0,
        ink: 0,
        diagram: 0,
    };

    /// The lines and marks that go with this style, as glyph metadata
    /// for `decorate`.
    fn decorations(&self) -> usize {
        let mut bits = 0;
        for (on, bit) in [
            (self.strike, STRIKE),
            (self.underline, UNDERLINE),
            (self.highlight, HIGHLIGHT),
        ] {
            if on {
                bits |= bit;
            }
        }
        // An action beyond the bits does nothing, rather than another's.
        let action = if self.action <= ACTION_MASK {
            self.action
        } else {
            0
        };
        bits | (action << ACTION_SHIFT)
            | (self.formula << FORMULA_SHIFT)
            | (self.ink.min(INK_MASK) << INK_SHIFT)
            | (self.color << TEXT_COLOR_SHIFT)
            | (self.mark_color << MARK_COLOR_SHIFT)
            | (self.diagram << DIAGRAM_SHIFT)
    }

    fn attrs(&self) -> Attrs<'static> {
        Attrs::new()
            .family(if self.code {
                Family::Monospace
            } else {
                Family::SansSerif
            })
            .weight(if self.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            })
            .style(if self.italic {
                Style::Italic
            } else {
                Style::Normal
            })
            .metrics(Metrics::new(self.size, self.size * LINE_HEIGHT))
            .metadata(self.decorations())
            // Outlines are scaled freely for zoom and PDF; hinting would
            // bend them towards one pixel size.
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING)
    }
}

/// Font size of a heading, as a multiple of the body size.
fn heading_scale(level: HeadingLevel) -> f32 {
    match level {
        HeadingLevel::H1 => 1.6,
        HeadingLevel::H2 => 1.35,
        _ => 1.15,
    }
}

/// The Markdown extensions Kritzel understands, see the module comment.
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
}

/// Builds the styled pieces of a text, joining neighbors of the same style.
#[derive(Default)]
struct Spans(Vec<(String, TextStyle)>);

impl Spans {
    fn push(&mut self, text: &str, style: TextStyle) {
        match self.0.last_mut() {
            Some((last, last_style)) if *last_style == style => last.push_str(text),
            _ => self.0.push((text.to_owned(), style)),
        }
    }

    /// Whether the text is empty or ends with a line break.
    fn at_line_start(&self) -> bool {
        self.0.last().is_none_or(|(last, _)| last.ends_with('\n'))
    }

    /// Removes `marker` from the end, if the text ends with it.
    fn remove_ending(&mut self, marker: &str) {
        if let Some((last, _)) = self.0.last_mut()
            && last.ends_with(marker)
        {
            last.truncate(last.len() - marker.len());
        }
    }
}

/// A table being read: its rows of cells as plain text, the first row
/// being the header.
#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    cell: String,
}

impl Table {
    /// The table as lines of monospace text with the columns lined up.
    /// ASCII lines, since monospace fonts often lack box drawing signs.
    fn write(self, spans: &mut Spans) {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns)
            .map(|column| {
                self.rows
                    .iter()
                    .filter_map(|row| row.get(column))
                    .map(|cell| cell.chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let code = TextStyle {
            code: true,
            ..TextStyle::BODY
        };
        for (index, row) in self.rows.iter().enumerate() {
            let line: Vec<String> = widths
                .iter()
                .enumerate()
                .map(|(column, width)| {
                    let cell = row.get(column).map_or("", String::as_str);
                    format!("{cell:<width$}")
                })
                .collect();
            let style = TextStyle {
                bold: index == 0,
                ..code
            };
            spans.push(line.join(" | ").trim_end(), style);
            spans.push("\n", code);
            if index == 0 {
                let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
                spans.push(&rule.join("-+-"), code);
                spans.push("\n", code);
            }
        }
    }
}

/// The text of `markdown` split into pieces of the same style, with the
/// Markdown syntax removed and list markers added.
fn spans(markdown: &str) -> Vec<(String, TextStyle)> {
    parse(markdown).spans
}

/// A text split into styled pieces, and the actions they refer to.
struct Parsed {
    spans: Vec<(String, TextStyle)>,
    actions: Vec<Action>,
    formulas: Vec<formula::Formula>,
    /// Sources of the Mermaid diagrams, drawn when laid out.
    diagrams: Vec<String>,
}

/// See `spans`; also collects the actions of task boxes and links.
fn parse(markdown: &str) -> Parsed {
    let mut actions: Vec<Action> = Vec::new();
    let mut formulas: Vec<formula::Formula> = Vec::new();
    // The language of the code block being read, for highlighting.
    let mut code_language: Option<String> = None;
    let mut diagrams: Vec<String> = Vec::new();
    // While a Mermaid code block is read: its source so far.
    let mut mermaid: Option<String> = None;
    let mut spans = Spans::default();
    let mut style = TextStyle::BODY;
    // For each open list: the number of the next item, or `None` for
    // bullets.
    let mut lists: Vec<Option<u64>> = Vec::new();
    // Whether the event before was the end of a list.
    let mut list_ended = false;
    let mut quotes = 0;
    let mut table: Option<Table> = None;

    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        let after_list = std::mem::take(&mut list_ended);
        // Inside a table, text is gathered per cell and laid out at the end.
        if let Some(current) = &mut table {
            match event {
                Event::Html(text) | Event::InlineHtml(text) if is_comment(&text) => {}
                Event::Text(text)
                | Event::Code(text)
                | Event::Html(text)
                | Event::InlineHtml(text) => current.cell.push_str(&text),
                // Shown as source: a cell holds plain text only.
                Event::InlineMath(source) => {
                    current.cell.push_str(&format!("${source}$"));
                }
                Event::DisplayMath(source) => {
                    current.cell.push_str(&format!("$${source}$$"));
                }
                Event::FootnoteReference(label) => {
                    current.cell.push_str(&format!("[{label}]"));
                }
                Event::End(TagEnd::TableCell) => {
                    let cell = std::mem::take(&mut current.cell);
                    match current.rows.last_mut() {
                        Some(row) => row.push(cell),
                        None => current.rows.push(vec![cell]),
                    }
                }
                Event::Start(Tag::TableHead | Tag::TableRow) => current.rows.push(Vec::new()),
                Event::End(TagEnd::Table) => {
                    if let Some(finished) = table.take() {
                        finished.write(&mut spans);
                    }
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                style.size = BODY_SIZE * heading_scale(level);
                style.bold = true;
            }
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::Start(Tag::Strong) => style.bold = true,
            Event::Start(Tag::Strikethrough) => style.strike = true,
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                style.underline = true;
                let action = if matches!(link_type, LinkType::WikiLink { .. }) {
                    // `[[Note#Heading]]` names a heading in the note; the
                    // note is what can be opened.
                    let name = dest_url.split('#').next().unwrap_or_default().trim();
                    (!name.is_empty()).then(|| Action::OpenNote {
                        name: name.to_owned(),
                    })
                } else if ["http://", "https://", "mailto:", "kritzel://"]
                    .iter()
                    .any(|scheme| dest_url.starts_with(scheme))
                {
                    Some(Action::OpenLink {
                        url: dest_url.to_string(),
                    })
                } else {
                    None
                };
                if let Some(action) = action {
                    actions.push(action);
                    style.action = actions.len();
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                style.code = true;
                if matches!(&kind, CodeBlockKind::Fenced(language) if language.trim() == "mermaid")
                {
                    mermaid = Some(String::new());
                }
                code_language = match kind {
                    CodeBlockKind::Fenced(language) if !language.is_empty() => {
                        Some(language.to_lowercase())
                    }
                    _ => None,
                };
            }
            Event::Start(Tag::Table(_)) => table = Some(Table::default()),
            Event::Start(Tag::BlockQuote(kind)) => {
                quotes += 1;
                // Callouts start with a sign for their kind.
                let sign = match kind {
                    Some(BlockQuoteKind::Note) => "ℹ",
                    Some(BlockQuoteKind::Tip) => "✱",
                    Some(BlockQuoteKind::Important) => "❗",
                    Some(BlockQuoteKind::Warning) => "⚠",
                    Some(BlockQuoteKind::Caution) => "⛔",
                    None => "",
                };
                if !sign.is_empty() {
                    spans.push(&"▎ ".repeat(quotes), TextStyle::BODY);
                    let bold = TextStyle {
                        bold: true,
                        ..TextStyle::BODY
                    };
                    spans.push(sign, bold);
                    spans.push("\n", TextStyle::BODY);
                }
            }
            Event::Start(Tag::Paragraph) if quotes > 0 => {
                spans.push(&"▎ ".repeat(quotes), TextStyle::BODY);
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                spans.push(&format!("[{label}] "), TextStyle::BODY);
            }
            Event::Start(Tag::List(first)) => {
                // In a tight list the item's text has no paragraph that
                // ends its line before a list inside it starts.
                if !lists.is_empty() && !spans.at_line_start() {
                    spans.push("\n", TextStyle::BODY);
                }
                lists.push(first);
            }
            Event::Start(Tag::Item) => {
                let depth = lists.len().saturating_sub(1);
                let marker = match lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}. ", *number - 1)
                    }
                    _ => "• ".to_owned(),
                };
                spans.push(
                    &format!("{}{marker}", "    ".repeat(depth)),
                    TextStyle::BODY,
                );
            }
            Event::TaskListMarker(done) => {
                // The box takes the place of the bullet.
                spans.remove_ending("• ");
                actions.push(Action::ToggleTask { range });
                let marker = TextStyle {
                    action: actions.len(),
                    ..TextStyle::BODY
                };
                spans.push(if done { "☑" } else { "☐" }, marker);
                spans.push(" ", TextStyle::BODY);
            }
            Event::End(TagEnd::Heading(_)) => {
                spans.push("\n", style);
                style = TextStyle::BODY;
            }
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::End(TagEnd::Strikethrough) => style.strike = false,
            Event::End(TagEnd::Link) => {
                style.underline = false;
                style.action = 0;
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(source) = mermaid.take() {
                    diagrams.push(source.clone());
                    let diagram = TextStyle {
                        diagram: diagrams.len(),
                        ..style
                    };
                    spans.push(source.trim_end(), diagram);
                    spans.push("\n", style);
                }
                style.code = false;
                code_language = None;
            }
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                list_ended = true;
            }
            // The last item of a list inside an item has ended the line.
            Event::End(TagEnd::Item) if after_list && spans.at_line_start() => {}
            Event::End(TagEnd::Paragraph | TagEnd::Item) => {
                // A highlight ends with its paragraph at the latest.
                style.highlight = false;
                style.mark_color = 0;
                style.color = 0;
                spans.push("\n", style);
            }
            Event::Text(text) if mermaid.is_some() => {
                if let Some(source) = &mut mermaid {
                    source.push_str(&text);
                }
            }
            Event::Text(text) => match &code_language {
                Some(language) => {
                    for (piece, ink) in code::highlight(&text, language) {
                        let ink = ink.map_or(0, |ink| {
                            Ink::ALL.iter().position(|known| *known == ink).unwrap_or(0) + 1
                        });
                        spans.push(piece, TextStyle { ink, ..style });
                    }
                }
                None => push_highlighted(&mut spans, &text, &mut style),
            },
            Event::Code(text) => spans.push(
                &text,
                TextStyle {
                    code: true,
                    ..style
                },
            ),
            Event::InlineMath(source) => {
                let math = math_style(&mut formulas, &source, style, false);
                spans.push(&source, math);
            }
            Event::DisplayMath(source) => {
                let math = math_style(&mut formulas, source.trim(), TextStyle::BODY, true);
                spans.push("\n", style);
                spans.push(source.trim(), math);
                spans.push("\n", style);
            }
            Event::FootnoteReference(label) => spans.push(
                &format!("[{label}]"),
                TextStyle {
                    size: style.size * 0.75,
                    ..style
                },
            ),
            Event::SoftBreak | Event::HardBreak => spans.push("\n", style),
            // HTML is not drawn as such, but its text stays readable.
            // Comments stay hidden, as in other Markdown viewers.
            Event::Html(text) | Event::InlineHtml(text) if !is_comment(&text) => {
                spans.push(&text, style)
            }
            _ => {}
        }
    }
    let mut spans = spans.0;
    // Blocks end with a line break; the last one would add an empty line.
    while let Some((last, _)) = spans.last_mut() {
        let trimmed = last.trim_end_matches('\n').len();
        last.truncate(trimmed);
        if last.is_empty() {
            spans.pop();
        } else {
            break;
        }
    }
    Parsed {
        spans,
        actions,
        formulas,
        diagrams,
    }
}

/// Whether the HTML `html` is a comment, `<!-- … -->`.
fn is_comment(html: &str) -> bool {
    html.trim_start().starts_with("<!--")
}

/// The style for the formula `source`: typeset and added to `formulas` if
/// it is valid LaTeX math, else shown as source in code style.
fn math_style(
    formulas: &mut Vec<formula::Formula>,
    source: &str,
    style: TextStyle,
    display: bool,
) -> TextStyle {
    let typeset = (formulas.len() < MAX_FORMULAS)
        .then(|| formula::typeset(source, style.size, display))
        .flatten();
    match typeset {
        Some(formula) => {
            formulas.push(formula);
            TextStyle {
                formula: formulas.len(),
                ..style
            }
        }
        None => TextStyle {
            code: true,
            italic: true,
            ..style
        },
    }
}

/// A sign in the text that changes how what follows looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// `==` or `=={red}`: starts or ends a highlight.
    Highlight {
        /// Number of the color, see `COLORS`; 0 for the usual marker.
        color: usize,
    },
    /// `{red}`: starts colored text in the color with this number.
    Color(usize),
    /// `{/red}`: ends it.
    EndColor,
}

/// The sign at the start of `rest`, and its length in bytes. A `{…}` that
/// names no color is no sign.
pub fn sign_at(rest: &str) -> Option<(Sign, usize)> {
    if let Some(after) = rest.strip_prefix("==") {
        let (color, len) = match color_sign(after) {
            Some((Sign::Color(number), len)) => (number, len),
            _ => (0, 0),
        };
        return Some((Sign::Highlight { color }, 2 + len));
    }
    color_sign(rest)
}

/// `{red}` or `{/red}` at the start of `rest`, and its length in bytes.
fn color_sign(rest: &str) -> Option<(Sign, usize)> {
    let (closing, name) = match rest.strip_prefix("{/") {
        Some(name) => (true, name),
        None => (false, rest.strip_prefix('{')?),
    };
    let end = name.find('}')?;
    let number = palette_number(&name[..end])?;
    let len = rest.len() - name.len() + end + 1;
    let sign = if closing {
        Sign::EndColor
    } else {
        Sign::Color(number)
    };
    Some((sign, len))
}

/// Adds `text`, where each `==` switches highlighting on or off, `=={red}`
/// highlights in a color, and `{red}` … `{/red}` colors the text between.
/// Markdown itself has none of this; the highlight follows Obsidian.
fn push_highlighted(spans: &mut Spans, text: &str, style: &mut TextStyle) {
    let mut plain_from = 0;
    let mut at = 0;
    while at < text.len() {
        let Some((sign, len)) = sign_at(&text[at..]) else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        spans.push(&text[plain_from..at], *style);
        match sign {
            Sign::Highlight { color } => {
                style.highlight = !style.highlight;
                style.mark_color = if style.highlight { color } else { 0 };
            }
            Sign::Color(number) => style.color = number,
            Sign::EndColor => style.color = 0,
        }
        at += len;
        plain_from = at;
    }
    spans.push(&text[plain_from..], *style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn larger_text_is_laid_out_larger_and_wraps_sooner() {
        let text = "some words that wrap";
        let normal = layout(text, 100.0, BODY_SIZE);
        let large = layout(text, 100.0, 2.0 * BODY_SIZE);
        // Twice as tall lines, and more of them in the same width.
        assert!(
            large.height > 2.0 * normal.height,
            "{} vs {}",
            large.height,
            normal.height
        );
        assert_eq!(box_height("", 100.0, 24.0), 24.0 * LINE_HEIGHT);
    }

    #[test]
    fn plain_text_drops_the_syntax() {
        assert_eq!(
            plain_text("# Title\n**bold** and *it*\n\n- a\n- b\n\n1. one"),
            "Title\nbold and it\n• a\n• b\n1. one"
        );
    }

    fn texts(markdown: &str) -> Vec<String> {
        spans(markdown).into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn markdown_syntax_is_removed() {
        assert_eq!(
            texts("# Title\nSome *notes*"),
            ["Title\n", "Some ", "notes"]
        );
    }

    #[test]
    fn headings_are_bold_and_larger() {
        let spans = spans("## Topic");
        assert!(spans[0].1.bold);
        assert_eq!(spans[0].1.size, BODY_SIZE * 1.35);
    }

    #[test]
    fn task_lists_get_boxes_instead_of_bullets() {
        assert_eq!(texts("- [ ] open\n- [x] done").concat(), "☐ open\n☑ done");
    }

    #[test]
    fn formulas_and_html_in_tables_stay_readable() {
        let text = texts("| a $x^2$ b | <kbd>Ctrl</kbd> |\n|---|---|").concat();
        assert_eq!(
            text,
            "a $x^2$ b | <kbd>Ctrl</kbd>\n----------+----------------"
        );
    }

    #[test]
    fn html_shows_as_text() {
        assert_eq!(texts("Call <Bob> now").concat(), "Call <Bob> now");
    }

    #[test]
    fn html_comments_stay_hidden() {
        assert_eq!(texts("a <!-- note --> b").concat(), "a  b");
        assert_eq!(texts("<!-- note -->\n\nText").concat(), "Text");
        assert_eq!(texts("| a <!-- x --> |\n|---|").concat(), "a\n--");
        assert_eq!(texts("| $$x$$ |\n|---|").concat(), "$$x$$\n-----");
    }

    #[test]
    fn actions_beyond_the_bits_do_nothing() {
        let style = TextStyle {
            action: ACTION_MASK + 1,
            ..TextStyle::BODY
        };
        assert_eq!((style.decorations() >> ACTION_SHIFT) & ACTION_MASK, 0);
    }

    #[test]
    fn tables_line_up_their_columns() {
        let text = texts("| a | long |\n|---|---|\n| xyz | b |").concat();
        assert_eq!(text, "a   | long\n----+-----\nxyz | b");
    }

    #[test]
    fn highlight_follows_obsidian() {
        let spans = spans("plain ==marked== plain");
        let marked: Vec<&str> = spans
            .iter()
            .filter(|(_, style)| style.highlight)
            .map(|(text, _)| text.as_str())
            .collect();
        assert_eq!(marked, ["marked"]);
        assert_eq!(plain_text("a ==b== c"), "a b c");
    }

    #[test]
    fn struck_and_linked_text_gets_lines() {
        let plain = layout("word", 200.0, BODY_SIZE).outline.len();
        let struck = layout("~~word~~", 200.0, BODY_SIZE).outline.len();
        assert!(struck > plain);
        let link = spans("[site](https://example.org) and [[Page]]");
        assert!(link[0].1.underline);
        assert_eq!(plain_text("[[Page]]"), "Page");
    }

    /// The text and style of each piece of `markdown`.
    fn pieces(markdown: &str) -> Vec<(String, usize, usize)> {
        spans(markdown)
            .into_iter()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, style)| (text, style.color, style.mark_color))
            .collect()
    }

    #[test]
    fn text_colors_come_in_english_and_german() {
        let red = palette_number("red").unwrap();
        assert_eq!(
            pieces("a {red}b{/red} c"),
            [
                ("a ".into(), 0, 0),
                ("b".into(), red, 0),
                (" c".into(), 0, 0)
            ]
        );
        assert_eq!(pieces("{rot}b{/Rot}"), [("b".into(), red, 0)]);
        assert_eq!(plain_text("a {rot}b{/rot}"), "a b");
    }

    #[test]
    fn markers_can_have_a_color() {
        let green = palette_number("grün").unwrap();
        assert_eq!(
            pieces("=={grün}x== y"),
            [("x".into(), 0, green), (" y".into(), 0, 0)]
        );
        // Without a color it is the usual marker.
        assert_eq!(pieces("==x=="), [("x".into(), 0, 0)]);
        let layout = layout("=={green}x==", 200.0, BODY_SIZE);
        assert_eq!(layout.highlights.len(), 1);
        assert_eq!(layout.highlights[0].color, Some((0x8f, 0xf0, 0xa4)));
    }

    #[test]
    fn colored_text_is_inked() {
        let layout = layout("{blue}hi{/blue} ho", 200.0, BODY_SIZE);
        assert!(
            layout
                .inked
                .iter()
                .any(|(ink, _)| *ink == Ink::Color(0x1c, 0x71, 0xd8))
        );
        assert!(!layout.outline.is_empty());
    }

    #[test]
    fn braces_that_name_no_color_stay_text() {
        assert_eq!(plain_text("{x} {/} {rot"), "{x} {/} {rot");
        assert_eq!(plain_text("=={rot"), "{rot");
    }

    #[test]
    fn colors_end_with_their_paragraph() {
        let red = palette_number("red").unwrap();
        let second = pieces("{red}a\n\nb");
        assert!(second.last().unwrap().0.ends_with('b') && second.last().unwrap().1 == 0);
        assert!(second.iter().any(|(_, color, _)| *color == red));
    }

    #[test]
    fn highlights_become_areas() {
        let layout = layout("==yes== no", 200.0, BODY_SIZE);
        assert!(!layout.highlights.is_empty());
        assert!(layout.highlights.iter().all(|mark| mark.area.width > 0.0));
    }

    #[test]
    fn callouts_and_formulas_keep_their_content() {
        assert_eq!(plain_text("> [!NOTE]\n> Read this"), "▎ ℹ\n▎ Read this");
        assert_eq!(plain_text("Area $a^2$"), "Area a^2");
    }

    #[test]
    fn task_boxes_can_be_tapped_and_ticked() {
        let markdown = "- [ ] milk\n- [x] eggs";
        let layout = layout(markdown, 200.0, BODY_SIZE);
        let (rect, action) = layout.actions[0].clone();
        assert_eq!(action, Action::ToggleTask { range: 2..5 });
        let tapped = action_at(markdown, 200.0, BODY_SIZE, rect.x + 1.0, rect.y + 1.0);
        assert_eq!(tapped, Some(action));
        assert_eq!(toggle_task(markdown, 2..5), "- [x] milk\n- [x] eggs");
        assert_eq!(toggle_task(markdown, 13..16), "- [ ] milk\n- [ ] eggs");
    }

    #[test]
    fn links_to_pages_are_actions() {
        let layout = layout("[Page 3](kritzel://page/ab12)", 300.0, BODY_SIZE);
        assert!(layout.actions.iter().any(|(_, action)| {
            *action
                == Action::OpenLink {
                    url: "kritzel://page/ab12".to_owned(),
                }
        }));
    }

    #[test]
    fn web_and_wiki_links_open() {
        let layout = layout(
            "[site](https://example.org) [[Math#Proofs|notes]]",
            300.0,
            BODY_SIZE,
        );
        let actions: Vec<&Action> = layout.actions.iter().map(|(_, action)| action).collect();
        assert!(actions.contains(&&Action::OpenLink {
            url: "https://example.org".to_owned()
        }));
        assert!(actions.contains(&&Action::OpenNote {
            name: "Math".to_owned()
        }));
    }

    #[test]
    fn display_formulas_are_centered() {
        let layout = layout("$$x$$", 300.0, BODY_SIZE);
        let xs: Vec<f32> = layout
            .outline
            .iter()
            .filter_map(|command| match *command {
                PathCommand::MoveTo(x, _) => Some(x),
                _ => None,
            })
            .collect();
        assert!(xs.iter().all(|x| *x > 100.0 && *x < 200.0), "{xs:?}");
    }

    #[test]
    fn lists_get_markers() {
        assert_eq!(texts("- milk\n- eggs").concat(), "• milk\n• eggs");
        assert_eq!(
            texts("- milk\n  - oat\n  - soy\n- eggs").concat(),
            "• milk\n    • oat\n    • soy\n• eggs"
        );
        assert_eq!(
            texts("- milk\n\n  - oat\n- eggs").concat(),
            "• milk\n    • oat\n• eggs"
        );
        assert_eq!(texts("1. first\n2. second").concat(), "1. first\n2. second");
    }

    #[test]
    fn line_breaks_in_a_paragraph_are_kept() {
        assert_eq!(texts("one\ntwo").concat(), "one\ntwo");
    }

    #[test]
    fn code_is_monospace() {
        let spans = spans("run `cargo test`");
        assert!(
            spans
                .iter()
                .any(|(text, style)| text == "cargo test" && style.code)
        );
    }

    #[test]
    fn layout_draws_glyphs_and_grows_with_lines() {
        let one = layout("Hello", 200.0, BODY_SIZE);
        let two = layout("Hello\nWorld", 200.0, BODY_SIZE);
        assert!(!one.outline.is_empty(), "no glyphs; are fonts installed?");
        assert!(two.height > one.height);
        // Glyphs lie inside the box.
        for command in &one.outline {
            if let PathCommand::MoveTo(x, y) = command {
                assert!((0.0..200.0).contains(x) && (0.0..=one.height).contains(y));
            }
        }
    }

    #[test]
    fn long_text_wraps_at_the_width() {
        let narrow = layout("many words that do not fit on one line", 60.0, BODY_SIZE);
        let wide = layout("many words that do not fit on one line", 1000.0, BODY_SIZE);
        assert!(narrow.height > wide.height);
    }
}
