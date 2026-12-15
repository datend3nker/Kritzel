//! Formulas in text boxes, `$…$` and `$$…$$`, typeset with latex-rust
//! (ADR 0013, `docs/decisions/0013-formulas-with-latex-rust.md`).
//!
//! latex-rust lays out the LaTeX math and writes it as SVG made only of
//! paths, rectangles and lines. usvg reads that SVG back, and its shapes
//! become outlines like those of the text's glyphs, so the renderer and the
//! PDF export draw formulas without knowing about them.

use std::sync::LazyLock;

use latex_rust::{Dim, MathFont, MathStyle, SvgOptions};

use crate::PathCommand;

/// The size latex-rust draws at; the outline is scaled from there. Large,
/// so rounding in the SVG numbers does not show.
const DRAW_SIZE: i64 = 100;

/// Longest formula source that is typeset, in bytes. Longer ones show as
/// source; this bounds the time a damaged or hostile note can take.
const MAX_SOURCE: usize = 4096;

/// The math font, read once. `None` if it cannot be loaded; formulas then
/// show as source.
static FONT: LazyLock<Option<MathFont>> = LazyLock::new(|| MathFont::stix_two_math().ok());

/// A typeset formula, in points, with its baseline at y = 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    /// Fill with the nonzero rule.
    pub outline: Vec<PathCommand>,
    pub width: f32,
    /// How far the formula reaches above the baseline.
    pub ascent: f32,
    /// How far it reaches below the baseline.
    pub descent: f32,
    /// A display formula (`$$…$$`) stands centered on its own line.
    pub display: bool,
}

/// Typesets `source` at `size` points, as a display formula (`$$…$$`) or
/// inline. `None` if it is not valid LaTeX math or cannot be drawn.
pub fn typeset(source: &str, size: f32, display: bool) -> Option<Formula> {
    if source.len() > MAX_SOURCE {
        return None;
    }
    let font = FONT.as_ref()?;
    let ast = latex_rust::parse(source).ok()?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let draw_size = Dim::from_i64(DRAW_SIZE);
    let tree = latex_rust::layout_with_em_size_pt(&ast, font, style, &draw_size).ok()?;
    let options = SvgOptions {
        font_size_pt: draw_size,
        ..SvgOptions::new()
    };
    let svg = latex_rust::render_svg(&tree, font, &options).ok()?;

    // Box sizes are in ems.
    let em = |dim: &Dim| f32::from_bits(dim.to_ieee32_bits()) * size;
    let (width, ascent, descent) = (em(&tree.width), em(&tree.height), em(&tree.depth));
    let outline = svg_outline(&svg, width, ascent)?;
    Some(Formula {
        outline,
        width,
        ascent,
        descent,
        display,
    })
}

/// The shapes of `svg` as outlines, scaled to `width` points and moved up
/// by `baseline` points, so the baseline lands at y = 0. Lines and frames
/// are turned into the area they cover.
///
/// The SVG has its top at y = 0. Its size is given in points, which usvg
/// turns into pixels; scaling by the width undoes that.
fn svg_outline(svg: &str, width: f32, baseline: f32) -> Option<Vec<PathCommand>> {
    let tree =
        usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let scale = width / tree.size().width();
    if !scale.is_finite() {
        return None;
    }
    let mut outline = Vec::new();
    add_group(tree.root(), scale, baseline, &mut outline);
    Some(outline)
}

fn add_group(group: &usvg::Group, scale: f32, baseline: f32, outline: &mut Vec<PathCommand>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => add_group(group, scale, baseline, outline),
            usvg::Node::Path(path) => {
                let transform = path.abs_transform();
                if path.fill().is_some()
                    && let Some(filled) = path.data().clone().transform(transform)
                {
                    add_path(&filled, scale, baseline, outline);
                }
                if let Some(stroke) = path.stroke()
                    && let Some(area) = path.data().stroke(&stroke.to_tiny_skia(), 1.0)
                    && let Some(area) = area.transform(transform)
                {
                    add_path(&area, scale, baseline, outline);
                }
            }
            // latex-rust writes neither images nor text.
            _ => {}
        }
    }
}

fn add_path(
    path: &usvg::tiny_skia_path::Path,
    scale: f32,
    baseline: f32,
    outline: &mut Vec<PathCommand>,
) {
    use usvg::tiny_skia_path::PathSegment;
    let at = |point: usvg::tiny_skia_path::Point| (point.x * scale, point.y * scale - baseline);
    for segment in path.segments() {
        outline.push(match segment {
            PathSegment::MoveTo(p) => {
                let (x, y) = at(p);
                PathCommand::MoveTo(x, y)
            }
            PathSegment::LineTo(p) => {
                let (x, y) = at(p);
                PathCommand::LineTo(x, y)
            }
            PathSegment::QuadTo(c, p) => {
                let ((cx, cy), (x, y)) = (at(c), at(p));
                PathCommand::QuadTo(cx, cy, x, y)
            }
            PathSegment::CubicTo(a, b, p) => {
                let ((ax, ay), (bx, by), (x, y)) = (at(a), at(b), at(p));
                PathCommand::CurveTo(ax, ay, bx, by, x, y)
            }
            PathSegment::Close => PathCommand::Close,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_typeset_around_the_baseline() {
        let formula = typeset(r"\frac{a}{b}", 12.0, false).unwrap();
        assert!(!formula.outline.is_empty());
        assert!(formula.width > 0.0);
        assert!(formula.ascent > 0.0 && formula.descent > 0.0);
        // Everything lies between the ascent and the descent.
        for command in &formula.outline {
            let y = match *command {
                PathCommand::MoveTo(_, y) | PathCommand::LineTo(_, y) => y,
                _ => continue,
            };
            assert!(y >= -formula.ascent - 0.5 && y <= formula.descent + 0.5);
        }
    }

    #[test]
    fn invalid_math_is_none() {
        assert_eq!(typeset(r"\frac{a", 12.0, false), None);
        assert_eq!(typeset(&"x".repeat(MAX_SOURCE + 1), 12.0, false), None);
    }
}
