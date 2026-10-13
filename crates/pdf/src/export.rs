//! Exporting a notebook as PDF with krilla.
//!
//! Pages with a PDF background embed that page unchanged, so its text stays
//! sharp and selectable. Paper and ink are drawn on top as vectors, in the
//! same order and with the same smoothed curves as on screen.

use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use krilla::blend::BlendMode;
use krilla::color::rgb;
use krilla::geom::{Path, PathBuilder, Size};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin};
use krilla::pdf::PdfDocument;
use krilla::surface::Surface;
use kritzel_core::{Brush, Document, Page, PageSize, Paper, Stroke, StrokePoint};

/// Why a notebook could not be exported. The text says what went wrong,
/// for logs; it is not meant for users.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(pub String);

/// The notebook as a PDF file.
pub fn export(document: &Document) -> Result<Vec<u8>, ExportError> {
    // Attached PDFs that cannot be read are left out; their pages are
    // exported without background, as they are shown.
    let pdfs: Vec<Option<Embedded>> = document
        .pdfs()
        .iter()
        .map(|bytes| {
            let pdf = Pdf::new(bytes.to_vec()).ok()?;
            let page_count = pdf.pages().len();
            Some(Embedded {
                document: PdfDocument::new(Arc::new(pdf)),
                page_count,
            })
        })
        .collect();

    let mut output = krilla::Document::new();
    for page in document.pages() {
        let settings = PageSettings::from_wh(page.size.width, page.size.height)
            .ok_or_else(|| ExportError(format!("invalid page size {:?}", page.size)))?;
        let mut pdf_page = output.start_page_with(settings);
        let mut surface = pdf_page.surface();
        draw_page(&mut surface, page, &pdfs);
        surface.finish();
        pdf_page.finish();
    }
    output
        .finish()
        .map_err(|error| ExportError(format!("{error:?}")))
}

/// An attached PDF, ready to embed its pages.
struct Embedded {
    document: PdfDocument,
    /// How many pages it has, so a broken reference is left out instead of
    /// failing the export.
    page_count: usize,
}

fn draw_page(surface: &mut Surface, page: &Page, pdfs: &[Option<Embedded>]) {
    if let Some(background) = page.background
        && let Some(Some(pdf)) = pdfs.get(background.pdf)
        && background.page < pdf.page_count
        && let Some(size) = Size::from_wh(page.size.width, page.size.height)
    {
        surface.draw_pdf_page(&pdf.document, size, background.page);
    }
    draw_paper(surface, page.size, page.paper);

    // Highlighters first, so they lie behind the ink, as in `render`.
    let (highlighters, pens): (Vec<&Stroke>, Vec<&Stroke>) = page
        .strokes
        .iter()
        .partition(|stroke| stroke.brush == Brush::Highlighter);
    if !highlighters.is_empty() {
        surface.push_blend_mode(BlendMode::Multiply);
        for stroke in highlighters {
            draw_highlighter(surface, stroke);
        }
        surface.pop();
    }
    for stroke in pens {
        draw_pen_stroke(surface, stroke);
    }
}

/// Draws the pattern of the paper, as `kritzel_render` does on screen.
fn draw_paper(surface: &mut Surface, size: PageSize, paper: Paper) {
    // Must match `kritzel_render`; see there for the values.
    const MM: f32 = 72.0 / 25.4;
    const LINE_SPACING: f32 = 8.0 * MM;
    const GRID_SPACING: f32 = 5.0 * MM;
    const COLOR: (u8, u8, u8) = (190, 205, 225);

    let steps = |start: f32, end: f32, step: f32| {
        (0..)
            .map(move |index| start + index as f32 * step)
            .take_while(move |position| *position < end)
    };
    let mut builder = PathBuilder::new();
    match paper {
        Paper::Blank => return,
        Paper::Lined => {
            for y in steps(2.0 * LINE_SPACING, size.height, LINE_SPACING) {
                builder.move_to(0.0, y);
                builder.line_to(size.width, y);
            }
        }
        Paper::Squared => {
            for y in steps(GRID_SPACING, size.height, GRID_SPACING) {
                builder.move_to(0.0, y);
                builder.line_to(size.width, y);
            }
            for x in steps(GRID_SPACING, size.width, GRID_SPACING) {
                builder.move_to(x, 0.0);
                builder.line_to(x, size.height);
            }
        }
        Paper::Dotted => {
            for y in steps(GRID_SPACING, size.height, GRID_SPACING) {
                for x in steps(GRID_SPACING, size.width, GRID_SPACING) {
                    push_circle(&mut builder, x, y, 0.7);
                }
            }
        }
    }
    let Some(path) = builder.finish() else {
        return;
    };
    let (red, green, blue) = COLOR;
    let paint = rgb::Color::new(red, green, blue).into();
    if paper == Paper::Dotted {
        surface.set_fill(Some(Fill {
            paint,
            ..Default::default()
        }));
        surface.set_stroke(None);
    } else {
        surface.set_fill(None);
        surface.set_stroke(Some(krilla::paint::Stroke {
            paint,
            width: 0.5,
            ..Default::default()
        }));
    }
    surface.draw_path(&path);
}

/// Draws a pen stroke as short lines along its smoothed curve, each as wide
/// as the pressure there asks.
fn draw_pen_stroke(surface: &mut Surface, stroke: &Stroke) {
    surface.set_fill(None);
    let points = &stroke.points;
    if let [only] = points.as_slice() {
        // A dot: a line of zero length with round caps.
        draw_line(surface, stroke, *only, *only);
        return;
    }
    for index in 1..points.len() {
        let curve = curve_to(points, index);
        for piece in curve.windows(2) {
            draw_line(surface, stroke, piece[0], piece[1]);
        }
    }
}

fn draw_line(surface: &mut Surface, stroke: &Stroke, from: StrokePoint, to: StrokePoint) {
    let mut builder = PathBuilder::new();
    builder.move_to(from.x, from.y);
    builder.line_to(to.x, to.y);
    let Some(path) = builder.finish() else {
        return;
    };
    surface.set_stroke(Some(krilla::paint::Stroke {
        paint: color(stroke),
        width: kritzel_ink::width_at(stroke, (from.pressure + to.pressure) / 2.0),
        line_cap: LineCap::Round,
        ..Default::default()
    }));
    surface.draw_path(&path);
}

/// Draws a highlighter as one smooth path of constant width.
fn draw_highlighter(surface: &mut Surface, stroke: &Stroke) {
    let Some(path) = smooth_path(&stroke.points) else {
        return;
    };
    surface.set_fill(None);
    surface.set_stroke(Some(krilla::paint::Stroke {
        paint: color(stroke),
        width: stroke.width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    surface.draw_path(&path);
}

/// The smoothed curve through all points, or `None` for fewer than two.
fn smooth_path(points: &[StrokePoint]) -> Option<Path> {
    let first = points.first()?;
    let mut builder = PathBuilder::new();
    builder.move_to(first.x, first.y);
    for index in 1..points.len() {
        for point in &curve_to(points, index)[1..] {
            builder.line_to(point.x, point.y);
        }
    }
    builder.finish()
}

/// The smoothed curve from the point before `index` to the one at `index`,
/// with the same neighbors as `kritzel_render` uses.
fn curve_to(points: &[StrokePoint], index: usize) -> Vec<StrokePoint> {
    let before = points[index.saturating_sub(2)];
    let after = points.get(index + 1).copied().unwrap_or(points[index]);
    kritzel_ink::curve(before, points[index - 1], points[index], after)
}

fn color(stroke: &Stroke) -> krilla::paint::Paint {
    let color = stroke.color;
    rgb::Color::new(color.red, color.green, color.blue).into()
}

/// Adds a circle of four Bézier curves to `builder`.
fn push_circle(builder: &mut PathBuilder, x: f32, y: f32, radius: f32) {
    // Distance of the control points for a quarter circle.
    let k = 0.552_284_8 * radius;
    builder.move_to(x + radius, y);
    builder.cubic_to(x + radius, y + k, x + k, y + radius, x, y + radius);
    builder.cubic_to(x - k, y + radius, x - radius, y + k, x - radius, y);
    builder.cubic_to(x - radius, y - k, x - k, y - radius, x, y - radius);
    builder.cubic_to(x + k, y - radius, x + radius, y - k, x + radius, y);
    builder.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PdfFile;
    use kritzel_core::{Background, Color};

    fn rgb_at(image: &crate::Image, x: u32, y: u32) -> (u8, u8, u8) {
        let start = ((y * image.width + x) * 4) as usize;
        let pixel = &image.pixels[start..start + 3];
        (pixel[0], pixel[1], pixel[2])
    }

    #[test]
    fn exports_pages_with_ink() {
        let mut document = Document::with_paper(
            PageSize {
                width: 100.0,
                height: 50.0,
            },
            Paper::Lined,
        );
        let mut stroke = Stroke::new(6.0, Color::rgb(0, 0, 255));
        for x in [10.0, 50.0, 90.0] {
            stroke.push(StrokePoint {
                x,
                y: 25.0,
                pressure: 1.0,
                time_ms: 0,
            });
        }
        document.add_stroke(0, stroke);
        document.add_page();

        let exported = PdfFile::open(&export(&document).unwrap()).unwrap();
        assert_eq!(exported.page_count(), 2);
        assert_eq!(
            exported.page_size(0),
            Some(PageSize {
                width: 100.0,
                height: 50.0
            })
        );
        let image = exported.render_page(0, 100, 50).unwrap();
        assert_eq!(rgb_at(&image, 50, 25), (0, 0, 255));
    }

    #[test]
    fn keeps_the_pdf_page_underneath() {
        let pdf: Arc<[u8]> = Arc::from(crate::tests::sample_pdf());
        let mut page = Page::new(PageSize {
            width: 200.0,
            height: 100.0,
        });
        page.background = Some(Background { pdf: 0, page: 0 });
        let document = Document::from_parts(vec![page], vec![pdf]).unwrap();

        let exported = PdfFile::open(&export(&document).unwrap()).unwrap();
        let image = exported.render_page(0, 200, 100).unwrap();
        assert_eq!(rgb_at(&image, 20, 50), (255, 0, 0));
        assert_eq!(rgb_at(&image, 180, 50), (255, 255, 255));
    }

    #[test]
    fn missing_pdf_pages_are_left_out() {
        let pdf: Arc<[u8]> = Arc::from(crate::tests::sample_pdf());
        let mut page = Page::new(PageSize::A4);
        page.background = Some(Background { pdf: 0, page: 9 });
        let document = Document::from_parts(vec![page], vec![pdf]).unwrap();
        assert!(export(&document).is_ok());
    }
}
