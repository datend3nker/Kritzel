//! Mermaid diagrams in text boxes, code blocks marked ```` ```mermaid ````,
//! drawn with merman (ADR 0013, `docs/decisions/0013-formulas-with-latex-rust.md`).
//!
//! merman lays out the diagram and writes SVG without a browser. usvg reads
//! it back, turning its text into glyph shapes, and every shape becomes a
//! colored outline. So the renderer and the PDF export draw diagrams like
//! colored text, without knowing about them.

use std::sync::{Arc, OnceLock};

use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgRequest};

use crate::PathCommand;

/// Longest diagram source that is drawn, in bytes. Longer ones show as
/// source; this bounds the time a damaged or hostile note can take.
const MAX_SOURCE: usize = 16 * 1024;

/// Points per SVG pixel: Mermaid's 16 pixel text becomes 12 points, the
/// size of the text around it.
const POINTS_PER_PIXEL: f32 = 0.75;

/// Asks merman for real SVG text instead of HTML inside `foreignObject`,
/// which usvg cannot draw.
const PLAIN_LABELS: &str =
    "%%{init: {\"htmlLabels\": false, \"flowchart\": {\"htmlLabels\": false}}}%%\n";

/// The system fonts for the diagrams' text, loaded at the first diagram.
/// cosmic-text has its own copy, of another version of the same library.
static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

/// Loads the system fonts. Mermaid asks for Arial, then `sans-serif`, which
/// fontdb also takes as Arial. Where Arial is missing, the labels would
/// vanish, so `sans-serif` becomes `body_family`, the font of the text
/// around the diagram.
fn load_fonts(body_family: Option<&str>) -> Arc<usvg::fontdb::Database> {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    if let Some(family) = body_family {
        fonts.set_sans_serif_family(family);
    }
    Arc::new(fonts)
}

/// A drawn diagram, in points, with its top left corner at (0, 0).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Diagram {
    /// Outlines to fill with the nonzero rule, each in its color.
    pub parts: Vec<((u8, u8, u8), Vec<PathCommand>)>,
    pub width: f32,
    pub height: f32,
}

/// Draws the Mermaid diagram in `source`, scaled down to fit `max_width`
/// points if it is wider. Labels use `body_family`, see `load_fonts`; the
/// fonts are loaded once, so only the first call's `body_family` counts and
/// every caller must pass the same one. `None` if it is not a diagram
/// merman can draw.
pub(crate) fn draw(source: &str, max_width: f32, body_family: Option<&str>) -> Option<Diagram> {
    if source.len() > MAX_SOURCE {
        return None;
    }
    let source = format!("{PLAIN_LABELS}{source}");
    let output = Renderer::new()
        .render(RenderRequest::svg(
            &source,
            OperationControl::new(),
            SvgRequest::default(),
        ))
        .ok()?;
    let RenderOutput::Svg(Some(svg)) = output else {
        return None;
    };
    let options = usvg::Options {
        fontdb: FONTS.get_or_init(|| load_fonts(body_family)).clone(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg.svg(), &options).ok()?;
    let size = tree.size();
    let natural = size.width() * POINTS_PER_PIXEL;
    let scale = POINTS_PER_PIXEL * (max_width / natural).min(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let mut parts = Vec::new();
    add_group(tree.root(), scale, &mut parts);
    Some(Diagram {
        parts,
        width: size.width() * scale,
        height: size.height() * scale,
    })
}

type Parts = Vec<((u8, u8, u8), Vec<PathCommand>)>;

fn add_group(group: &usvg::Group, scale: f32, parts: &mut Parts) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => add_group(group, scale, parts),
            usvg::Node::Text(text) => add_group(text.flattened(), scale, parts),
            usvg::Node::Path(path) => {
                let transform = path.abs_transform();
                if let Some(fill) = path.fill()
                    && let Some(color) = solid(fill.paint())
                    && let Some(filled) = path.data().clone().transform(transform)
                {
                    add_path(parts, color, &filled, scale);
                }
                if let Some(stroke) = path.stroke()
                    && let Some(color) = solid(stroke.paint())
                    && let Some(area) = path.data().stroke(&stroke.to_tiny_skia(), 1.0)
                    && let Some(area) = area.transform(transform)
                {
                    add_path(parts, color, &area, scale);
                }
            }
            usvg::Node::Image(_) => {}
        }
    }
}

/// The color of a plain color paint. Gradients and patterns, rare in
/// Mermaid diagrams, are left out.
fn solid(paint: &usvg::Paint) -> Option<(u8, u8, u8)> {
    match paint {
        usvg::Paint::Color(color) => Some((color.red, color.green, color.blue)),
        _ => None,
    }
}

fn add_path(parts: &mut Parts, color: (u8, u8, u8), path: &usvg::tiny_skia_path::Path, scale: f32) {
    use usvg::tiny_skia_path::PathSegment;
    // Shapes of one color are drawn in their order, so a later color on top
    // of an earlier one starts a new part.
    if parts.last().is_none_or(|(last, _)| *last != color) {
        parts.push((color, Vec::new()));
    }
    let outline = &mut parts.last_mut().expect("just pushed").1;
    let at = |point: usvg::tiny_skia_path::Point| (point.x * scale, point.y * scale);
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

    /// The family `layout` passes in. Tests must pass it too, see `draw`.
    fn body_family() -> Option<String> {
        let mut guard = crate::FONTS.lock().unwrap();
        crate::body_font_family(&mut guard.0)
    }

    #[test]
    fn flowcharts_are_drawn_with_their_labels() {
        let diagram = draw(
            "flowchart TD\n  A[Start] --> B[Done]",
            300.0,
            body_family().as_deref(),
        )
        .unwrap();
        assert!(diagram.width > 0.0 && diagram.width <= 300.0);
        assert!(diagram.height > 0.0);
        let commands: usize = diagram.parts.iter().map(|(_, outline)| outline.len()).sum();
        // Boxes and arrow alone take far fewer; the rest are the labels.
        assert!(commands > 100, "{commands}");
    }

    #[test]
    fn wide_diagrams_shrink_to_fit() {
        let diagram = draw(
            "flowchart LR\n  A --> B --> C --> D --> E --> F",
            100.0,
            None,
        )
        .unwrap();
        assert!(diagram.width <= 100.0 + 1e-3);
    }

    #[test]
    fn other_text_is_no_diagram() {
        assert_eq!(
            draw("just some words", 300.0, body_family().as_deref()),
            None
        );
    }
}
