//! Exporting a notebook as PDF with krilla.
//!
//! Pages with a PDF background embed that page unchanged, so its text stays
//! sharp and selectable. Paper, ink and text boxes are drawn on top as
//! vectors, in the same order and with the same shapes as on screen. Text
//! boxes are glyph outlines, so their text cannot be selected (ADR 0010).

use std::collections::BTreeSet;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use krilla::blend::BlendMode;
use krilla::color::rgb;
use krilla::geom::{Path, PathBuilder, Size, Transform};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin};
use krilla::pdf::PdfDocument;
use krilla::surface::Surface;
use kritzel_core::{
    Brush, Color, Document, ImageBox, Layer, PAPER_DOT_RADIUS, PAPER_LINE_WIDTH,
    PAPER_PATTERN_COLOR, Page, PageSize, PaperPattern, Stroke, StrokePoint, TextBox,
};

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
        let (origin, size) = kritzel_ink::export_area(page, document.layers(), |text| {
            kritzel_text::box_height(&text.markdown, text.width, text.size)
        });
        let settings = PageSettings::from_wh(size.width, size.height)
            .ok_or_else(|| ExportError(format!("invalid page size {size:?}")))?;
        let mut pdf_page = output.start_page_with(settings);
        let mut surface = pdf_page.surface();
        // The exported part's corner becomes the PDF page's corner.
        surface.push_transform(&Transform::from_translate(-origin.0, -origin.1));
        draw_page(&mut surface, page, (origin, size), document.layers(), &pdfs);
        surface.pop();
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

/// Draws `page` with what lies on its shown `layers`, as on screen. Of an
/// endless page, the paper is drawn for `area`, its origin and size.
fn draw_page(
    surface: &mut Surface,
    page: &Page,
    area: ((f32, f32), PageSize),
    layers: &[Layer],
    pdfs: &[Option<Embedded>],
) {
    if let Some(background) = page.background
        && let Some(Some(pdf)) = pdfs.get(background.pdf)
        && background.page < pdf.page_count
        && let Some(size) = Size::from_wh(page.size.width, page.size.height)
    {
        surface.draw_pdf_page(&pdf.document, size, background.page);
    }
    let pattern = match page.endless {
        true => page.paper.endless_pattern(area.0, area.1),
        false => page.paper.pattern(page.size),
    };
    draw_paper(surface, &pattern);
    for image in &page.images {
        draw_image(surface, image);
    }

    // Layer by layer from the bottom, in the same order as `render`: in each
    // layer its strokes, then its text boxes.
    let in_use: BTreeSet<usize> = page
        .strokes
        .iter()
        .map(|stroke| stroke.layer)
        .chain(page.texts.iter().map(|text| text.layer))
        .collect();
    for layer in in_use {
        if !kritzel_core::shown(layers, layer) {
            continue;
        }
        draw_strokes(
            surface,
            page.strokes.iter().filter(|stroke| stroke.layer == layer),
        );
        for text in page.texts.iter().filter(|text| text.layer == layer) {
            draw_text(surface, text);
        }
    }
}

/// Draws a picture in its box. One that cannot be decoded is left out.
fn draw_image(surface: &mut Surface, image: &ImageBox) {
    let Ok(picture) = krilla::image::Image::from_png(
        (Arc::new(image.png.clone()) as Arc<dyn AsRef<[u8]> + Send + Sync>).into(),
        true,
    ) else {
        return;
    };
    let Some(size) = Size::from_wh(image.width, image.height) else {
        return;
    };
    let (center_x, center_y) = image.center();
    surface.push_transform(&Transform::from_rotate_at(
        image.angle.to_degrees(),
        center_x,
        center_y,
    ));
    surface.push_transform(&Transform::from_translate(image.x, image.y));
    surface.push_transform(&Transform::from_row(
        1.0,
        0.0,
        image.skew,
        1.0,
        -image.skew * image.height / 2.0,
        0.0,
    ));
    surface.draw_image(picture, size);
    surface.pop();
    surface.pop();
    surface.pop();
}

/// Draws `strokes` of one layer, highlighters first. Each run of
/// highlighters is multiplied with what lies below it, so it marks the ink
/// without covering it.
fn draw_strokes<'a>(surface: &mut Surface, strokes: impl IntoIterator<Item = &'a Stroke>) {
    let mut highlighting = false;
    for stroke in kritzel_ink::drawing_order(strokes) {
        let highlighter = stroke.brush == Brush::Highlighter;
        if highlighter != highlighting {
            if highlighter {
                surface.push_blend_mode(BlendMode::Multiply);
            } else {
                surface.pop();
            }
            highlighting = highlighter;
        }
        if highlighter {
            draw_highlighter(surface, stroke);
        } else {
            draw_pen_stroke(surface, stroke);
        }
    }
    if highlighting {
        surface.pop();
    }
}

/// Draws a text box by filling its glyph outlines, black or, for
/// highlighted code, in their color.
fn draw_text(surface: &mut Surface, text: &TextBox) {
    let layout = kritzel_text::layout(&text.markdown, text.width, text.size);
    let (left, top) = (text.x, text.y);
    if !layout.highlights.is_empty() {
        let usual = Color::TEXT_MARKER;
        surface.set_stroke(None);
        surface.push_blend_mode(BlendMode::Multiply);
        for kritzel_text::Highlight { area, color } in &layout.highlights {
            let (red, green, blue) = color.unwrap_or((usual.red, usual.green, usual.blue));
            surface.set_fill(Some(Fill {
                paint: rgb::Color::new(red, green, blue).into(),
                ..Default::default()
            }));
            let mut builder = PathBuilder::new();
            if let Some(rect) =
                krilla::geom::Rect::from_xywh(left + area.x, top + area.y, area.width, area.height)
            {
                builder.push_rect(rect);
            }
            if let Some(path) = builder.finish() {
                surface.draw_path(&path);
            }
        }
        surface.pop();
    }
    surface.set_stroke(None);
    let black = (layout.outline.as_slice(), (0, 0, 0));
    let inked = layout
        .inked
        .iter()
        .map(|(ink, outline)| (outline.as_slice(), ink.rgb()));
    for (outline, (red, green, blue)) in std::iter::once(black).chain(inked) {
        let Some(path) = text_path(outline, left, top) else {
            continue;
        };
        surface.set_fill(Some(Fill {
            paint: rgb::Color::new(red, green, blue).into(),
            ..Default::default()
        }));
        surface.draw_path(&path);
    }
}

/// A path from text outline commands, moved to (`left`, `top`).
fn text_path(outline: &[kritzel_text::PathCommand], left: f32, top: f32) -> Option<Path> {
    use kritzel_text::PathCommand;
    let mut builder = PathBuilder::new();
    for command in outline {
        match *command {
            PathCommand::MoveTo(x, y) => builder.move_to(left + x, top + y),
            PathCommand::LineTo(x, y) => builder.line_to(left + x, top + y),
            PathCommand::QuadTo(cx, cy, x, y) => {
                builder.quad_to(left + cx, top + cy, left + x, top + y)
            }
            PathCommand::CurveTo(ax, ay, bx, by, x, y) => {
                builder.cubic_to(left + ax, top + ay, left + bx, top + by, left + x, top + y)
            }
            PathCommand::Close => builder.close(),
        }
    }
    builder.finish()
}

/// Draws the pattern of the paper, as `kritzel_render` does on screen.
fn draw_paper(surface: &mut Surface, pattern: &PaperPattern) {
    let Color { red, green, blue } = PAPER_PATTERN_COLOR;
    let paint: krilla::paint::Paint = rgb::Color::new(red, green, blue).into();

    let mut lines = PathBuilder::new();
    for &(x1, y1, x2, y2) in &pattern.lines {
        lines.move_to(x1, y1);
        lines.line_to(x2, y2);
    }
    if let Some(path) = lines.finish() {
        surface.set_fill(None);
        surface.set_stroke(Some(krilla::paint::Stroke {
            paint: paint.clone(),
            width: PAPER_LINE_WIDTH,
            ..Default::default()
        }));
        surface.draw_path(&path);
    }

    let mut dots = PathBuilder::new();
    for &(x, y) in &pattern.dots {
        push_circle(&mut dots, x, y, PAPER_DOT_RADIUS);
    }
    if let Some(path) = dots.finish() {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint,
            ..Default::default()
        }));
        surface.draw_path(&path);
    }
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
        let curve = kritzel_ink::curve_to(points, index);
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
        width: kritzel_ink::width_between(stroke, &from, &to),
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
    let smoothed = kritzel_ink::smoothed(points);
    let (first, rest) = smoothed.split_first()?;
    let mut builder = PathBuilder::new();
    builder.move_to(first.x, first.y);
    for point in rest {
        builder.line_to(point.x, point.y);
    }
    builder.finish()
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
    use kritzel_core::{Background, Paper};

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
                tilt: None,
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
    fn exports_pictures() {
        let mut green = tiny_skia::Pixmap::new(2, 2).unwrap();
        green.fill(tiny_skia::Color::from_rgba8(0, 255, 0, 255));
        let mut document = Document::new(PageSize {
            width: 100.0,
            height: 50.0,
        });
        document.add_image(
            0,
            ImageBox {
                x: 20.0,
                y: 10.0,
                width: 40.0,
                height: 30.0,
                angle: 0.0,
                skew: 0.0,
                png: green.encode_png().unwrap().into(),
            },
        );
        let exported = PdfFile::open(&export(&document).unwrap()).unwrap();
        let image = exported.render_page(0, 100, 50).unwrap();
        assert_eq!(rgb_at(&image, 40, 25), (0, 255, 0));
        assert_eq!(rgb_at(&image, 80, 25), (255, 255, 255));
    }

    #[test]
    fn exports_an_endless_page_around_its_content() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        document.set_extent(
            0,
            (-3_000.0, -3_000.0),
            PageSize {
                width: 6_000.0,
                height: 6_000.0,
            },
        );
        let mut stroke = Stroke::new(10.0, Color::rgb(0, 0, 255));
        for x in [-500.0, -400.0] {
            stroke.push(StrokePoint {
                x,
                y: -300.0,
                pressure: 1.0,
                time_ms: 0,
                tilt: Some((0.0, 0.0)),
            });
        }
        document.add_stroke(0, stroke);

        let exported = PdfFile::open(&export(&document).unwrap()).unwrap();
        let size = exported.page_size(0).unwrap();
        assert!(size.width < 200.0 && size.height < 100.0, "{size:?}");
        let (width, height) = (size.width as u32, size.height as u32);
        let image = exported.render_page(0, width, height).unwrap();
        assert_eq!(rgb_at(&image, width / 2, height / 2), (0, 0, 255));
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

    #[test]
    fn exports_text_boxes() {
        let mut document = Document::new(PageSize {
            width: 200.0,
            height: 60.0,
        });
        document.add_text(
            0,
            TextBox {
                x: 10.0,
                y: 10.0,
                width: 180.0,
                size: TextBox::DEFAULT_SIZE,
                markdown: "# MMMMMMMM".to_owned(),
                layer: 0,
            },
        );
        let exported = PdfFile::open(&export(&document).unwrap()).unwrap();
        let image = exported.render_page(0, 200, 60).unwrap();
        let dark = (0..200)
            .flat_map(|x| (0..60).map(move |y| (x, y)))
            .filter(|&(x, y)| rgb_at(&image, x, y).0 < 128)
            .count();
        assert!(dark > 100, "only {dark} dark pixels");
    }
}
