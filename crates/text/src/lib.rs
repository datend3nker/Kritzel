//! Text boxes: their Markdown laid out as outlines of glyphs, ready to be
//! filled on screen or in a PDF. See ADR 0010
//! (`docs/decisions/0010-text-with-cosmic-text.md`).
//!
//! Supported Markdown: headings, *emphasis*, **strong**, lists, `code` and
//! code blocks. Everything else shows as plain text. A single line break
//! breaks the line, as people expect in notes.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping, Style,
    SwashCache, Weight,
};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Size of normal text, in points.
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
    /// Fill these with the nonzero rule to draw the text.
    pub outline: Vec<PathCommand>,
    pub height: f32,
}

/// The fonts of the system and a cache of glyph outlines. Loading the fonts
/// takes a moment, so it happens once, on first use.
static FONTS: LazyLock<Mutex<(FontSystem, SwashCache)>> =
    LazyLock::new(|| Mutex::new((FontSystem::new(), SwashCache::new())));

/// Layouts made recently, by text and width. Pages are drawn again often,
/// for example after every stroke, while their text rarely changes.
static LAYOUTS: LazyLock<Mutex<HashMap<(String, u32), Layout>>> = LazyLock::new(Mutex::default);

/// How many layouts `LAYOUTS` keeps before it starts over.
const MAX_CACHED_LAYOUTS: usize = 256;

/// Lays out `markdown` to wrap at `width` points.
pub fn layout(markdown: &str, width: f32) -> Layout {
    let key = (markdown.to_owned(), width.to_bits());
    let mut layouts = LAYOUTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(layout) = layouts.get(&key) {
        return layout.clone();
    }
    let layout = layout_uncached(markdown, width);
    if layouts.len() >= MAX_CACHED_LAYOUTS {
        layouts.clear();
    }
    layouts.insert(key, layout.clone());
    layout
}

fn layout_uncached(markdown: &str, width: f32) -> Layout {
    let spans = spans(markdown);
    let mut guard = FONTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (fonts, cache) = &mut *guard;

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
            for command in commands {
                use zeno::Command;
                layout.outline.push(match *command {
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
}

impl TextStyle {
    const BODY: TextStyle = TextStyle {
        size: BODY_SIZE,
        bold: false,
        italic: false,
        code: false,
    };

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

/// The text of `markdown` split into pieces of the same style, with the
/// Markdown syntax removed and list markers added.
fn spans(markdown: &str) -> Vec<(String, TextStyle)> {
    let mut spans: Vec<(String, TextStyle)> = Vec::new();
    let mut style = TextStyle::BODY;
    // For each open list: the number of the next item, or `None` for
    // bullets.
    let mut lists: Vec<Option<u64>> = Vec::new();
    let push = |spans: &mut Vec<(String, TextStyle)>, text: &str, style: TextStyle| match spans
        .last_mut()
    {
        Some((last, last_style)) if *last_style == style => last.push_str(text),
        _ => spans.push((text.to_owned(), style)),
    };

    for event in Parser::new_ext(markdown, Options::empty()) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                style.size = BODY_SIZE * heading_scale(level);
                style.bold = true;
            }
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::Start(Tag::Strong) => style.bold = true,
            Event::Start(Tag::CodeBlock(_)) => style.code = true,
            Event::Start(Tag::List(first)) => lists.push(first),
            Event::Start(Tag::Item) => {
                let depth = lists.len().saturating_sub(1);
                let marker = match lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}. ", *number - 1)
                    }
                    _ => "• ".to_owned(),
                };
                push(
                    &mut spans,
                    &format!("{}{marker}", "    ".repeat(depth)),
                    TextStyle::BODY,
                );
            }
            Event::End(TagEnd::Heading(_)) => {
                push(&mut spans, "\n", style);
                style = TextStyle::BODY;
            }
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::End(TagEnd::CodeBlock) => style.code = false,
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) => push(&mut spans, "\n", style),
            Event::Text(text) => push(&mut spans, &text, style),
            Event::Code(text) => push(
                &mut spans,
                &text,
                TextStyle {
                    code: true,
                    ..style
                },
            ),
            Event::SoftBreak | Event::HardBreak => push(&mut spans, "\n", style),
            _ => {}
        }
    }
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
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn lists_get_markers() {
        assert_eq!(texts("- milk\n- eggs").concat(), "• milk\n• eggs");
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
        let one = layout("Hello", 200.0);
        let two = layout("Hello\nWorld", 200.0);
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
        let narrow = layout("many words that do not fit on one line", 60.0);
        let wide = layout("many words that do not fit on one line", 1000.0);
        assert!(narrow.height > wide.height);
    }
}
