//! Portable rendering: draws strokes into a pixel buffer that any frontend
//! can show on screen.
//!
//! Uses tiny-skia, a CPU renderer in pure Rust, so it runs on every platform
//! without GTK or a GPU. This is the first prototype of the pen spike
//! (roadmap E2.3); the backend is decided in ADR 0006
//! (`docs/decisions/0006-platforms-and-portable-rendering.md`).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use kritzel_core::{
    Brush, Color as PageColor, ImageBox, Layer, PAPER_DOT_RADIUS, PAPER_LINE_WIDTH,
    PAPER_PATTERN_COLOR, Page, PageSize, Stroke, StrokePoint, TextBox,
};
use kritzel_text::{Highlight, PathCommand};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap,
    PixmapPaint, PixmapRef, Transform,
};

/// A path from text outline commands, moved to (`left`, `top`).
fn text_path(outline: &[PathCommand], left: f32, top: f32) -> Option<tiny_skia::Path> {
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

/// How many decoded pictures `decoded` keeps.
const DECODED_PICTURES: usize = 8;

/// Pictures decoded lately, newest last, each with the PNG it came from.
/// Decoding is slow next to drawing, and the same pictures are drawn again
/// at every scroll and zoom.
static DECODED: Mutex<Vec<DecodedPicture>> = Mutex::new(Vec::new());

/// A PNG and its pixels, `None` if it cannot be decoded.
type DecodedPicture = (Arc<[u8]>, Option<Arc<Pixmap>>);

/// The pixels of `png`, or `None` if it cannot be decoded. Pictures are
/// recognized by the allocation of their PNG, which the document shares
/// between a picture and its undo history; the cache holds a clone, so the
/// allocation cannot be reused for another picture while it is cached.
fn decoded(png: &Arc<[u8]>) -> Option<Arc<Pixmap>> {
    let mut cache = DECODED.lock().ok()?;
    if let Some(at) = cache.iter().position(|(key, _)| Arc::ptr_eq(key, png)) {
        let entry = cache.remove(at);
        let pixmap = entry.1.clone();
        cache.push(entry);
        return pixmap;
    }
    let pixmap = Pixmap::decode_png(png).ok().map(Arc::new);
    if cache.len() == DECODED_PICTURES {
        cache.remove(0);
    }
    cache.push((png.clone(), pixmap.clone()));
    pixmap
}

/// Background color of the page.
const PAPER: Color = Color::WHITE;

/// A pixel buffer that strokes are drawn into.
///
/// Strokes are given in logical units (for GTK: logical pixels). The raster
/// multiplies them by `scale`, so lines stay sharp on HiDPI screens.
///
/// A raster may hold only part of a page, starting at `origin`, so a long
/// page needs only pixels for what is in view (roadmap E19.1).
pub struct Raster {
    pixmap: Pixmap,
    scale: f32,
    /// The point of the page at the raster's top left corner.
    origin: (f32, f32),
}

impl Raster {
    /// Creates a blank raster of `width` × `height` device pixels.
    ///
    /// Returns `None` if a side is zero, which happens while a window is
    /// still being laid out.
    pub fn new(width: u32, height: u32, scale: f32) -> Option<Self> {
        Self::for_area(width, height, scale, (0.0, 0.0))
    }

    /// Creates a blank raster of `width` × `height` device pixels that
    /// shows the part of a page starting at `origin`, in page units.
    pub fn for_area(width: u32, height: u32, scale: f32, origin: (f32, f32)) -> Option<Self> {
        let mut raster = Self {
            pixmap: Pixmap::new(width, height)?,
            scale,
            origin,
        };
        raster.clear();
        Some(raster)
    }

    /// `page` with everything on it, drawn `width` pixels wide and as high
    /// as its proportions ask (see `height_for`). For previews of a page.
    ///
    /// `background` is the page's PDF background, already rendered, as for
    /// `draw_background`: pixels, width and height.
    /// Only what lies on shown `layers` is drawn.
    pub fn for_page(
        page: &Page,
        layers: &[Layer],
        width: u32,
        background: Option<(&[u8], u32, u32)>,
    ) -> Option<Self> {
        // An endless page around its content, as it is exported.
        let (origin, size) = kritzel_ink::export_area(page, layers, |text| {
            kritzel_text::box_height(&text.markdown, text.width, text.size)
        });
        let height = height_for(size, width);
        let scale = width as f32 / size.width;
        let mut raster = Self::for_area(width, height, scale, origin)?;
        if let Some((pixels, width, height)) = background {
            raster.draw_background(pixels, width, height, page.size);
        }
        raster.draw_paper(page);
        raster.draw_images(&page.images);
        raster.draw_layers(layers, &page.strokes, &page.texts);
        Some(raster)
    }

    /// Width in device pixels.
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    /// Height in device pixels.
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// The pixels, row by row, as RGBA with premultiplied alpha, 4 bytes per
    /// pixel and no padding between rows.
    pub fn data(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// The pixels as a PNG image, for example to store a page preview.
    pub fn encode_png(&self) -> Vec<u8> {
        self.pixmap
            .encode_png()
            .expect("encoding an in-memory pixmap as PNG does not fail")
    }

    /// Creates a see-through raster of `width` × `height` device pixels
    /// that shows the part of a page starting at `origin`, for what is
    /// shown laid over another raster. `None` if a side is zero.
    pub fn see_through(width: u32, height: u32, scale: f32, origin: (f32, f32)) -> Option<Self> {
        Some(Self {
            pixmap: Pixmap::new(width, height)?,
            scale,
            origin,
        })
    }

    /// Device pixels per point of the page.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The part of the page this raster shows: its top left corner and its
    /// size, in points.
    pub fn page_area(&self) -> ((f32, f32), (f32, f32)) {
        (
            self.origin,
            (
                self.width() as f32 / self.scale,
                self.height() as f32 / self.scale,
            ),
        )
    }

    /// A raster of the same size, scale and part of the page, with nothing
    /// on it, not even paper: for what is shown laid over this one.
    pub fn blank_like(&self) -> Self {
        Self {
            pixmap: Pixmap::new(self.width(), self.height())
                .expect("a raster that exists has sides of at least one pixel"),
            scale: self.scale,
            origin: self.origin,
        }
    }

    /// Erases everything drawn so far.
    pub fn clear(&mut self) {
        self.pixmap.fill(PAPER);
    }

    /// Draws an image over the whole page of `size`, stretched to fit, for
    /// example a rendered PDF page as background. `pixels` are
    /// premultiplied RGBA, 4 bytes per pixel, row by row. Does nothing if
    /// they do not match `width` × `height`. Call right after `clear`,
    /// before paper and strokes.
    pub fn draw_background(&mut self, pixels: &[u8], width: u32, height: u32, size: PageSize) {
        let Some(image) = PixmapRef::from_bytes(pixels, width, height) else {
            return;
        };
        // Image pixels to page units, then to the raster.
        let transform =
            Transform::from_scale(size.width / width as f32, size.height / height as f32)
                .post_concat(self.transform());
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        self.pixmap
            .draw_pixmap(0, 0, image, &paint, transform, None);
    }

    /// Draws the pictures stretched to their boxes. Call after
    /// `draw_paper`, before the strokes.
    pub fn draw_images<'a>(&mut self, images: impl IntoIterator<Item = &'a ImageBox>) {
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        };
        for image in images {
            let Some(pixmap) = decoded(&image.png) else {
                continue;
            };
            let transform = Transform::from_scale(
                image.width / pixmap.width() as f32,
                image.height / pixmap.height() as f32,
            )
            .post_concat(Transform::from_row(
                1.0,
                0.0,
                image.skew,
                1.0,
                -image.skew * image.height / 2.0,
                0.0,
            ))
            .post_translate(image.x, image.y)
            .post_rotate_at(image.angle.to_degrees(), image.center().0, image.center().1)
            .post_concat(self.transform());
            self.pixmap
                .draw_pixmap(0, 0, pixmap.as_ref().as_ref(), &paint, transform, None);
        }
    }

    /// Draws the paper pattern of `page`; of an endless page only the part
    /// this raster shows. Call right after `clear`, before the strokes.
    pub fn draw_paper(&mut self, page: &Page) {
        let pattern = match page.endless {
            true => {
                let size = PageSize {
                    width: self.width() as f32 / self.scale,
                    height: self.height() as f32 / self.scale,
                };
                page.paper.endless_pattern(self.origin, size)
            }
            false => page.paper.pattern(page.size),
        };
        let PageColor { red, green, blue } = PAPER_PATTERN_COLOR;
        let mut paint = Paint::default();
        paint.set_color_rgba8(red, green, blue, 255);

        let mut lines = PathBuilder::new();
        for &(x1, y1, x2, y2) in &pattern.lines {
            lines.move_to(x1, y1);
            lines.line_to(x2, y2);
        }
        if let Some(path) = lines.finish() {
            let style = tiny_skia::Stroke {
                width: PAPER_LINE_WIDTH,
                ..Default::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &style, self.transform(), None);
        }

        let mut dots = PathBuilder::new();
        for &(x, y) in &pattern.dots {
            dots.push_circle(x, y, PAPER_DOT_RADIUS);
        }
        if let Some(path) = dots.finish() {
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, self.transform(), None);
        }
    }

    /// Draws the strokes and text boxes that lie on shown `layers`, layer by
    /// layer from the bottom: in each layer first its strokes, then its text
    /// boxes. So a text box covers the ink of lower layers, and the ink of
    /// upper layers covers it.
    pub fn draw_layers<'a>(
        &mut self,
        layers: &[Layer],
        strokes: impl IntoIterator<Item = &'a Stroke>,
        texts: impl IntoIterator<Item = &'a TextBox>,
    ) {
        let strokes: Vec<&Stroke> = strokes.into_iter().collect();
        let texts: Vec<&TextBox> = texts.into_iter().collect();
        let in_use: BTreeSet<usize> = strokes
            .iter()
            .map(|stroke| stroke.layer)
            .chain(texts.iter().map(|text| text.layer))
            .collect();
        for layer in in_use {
            if !kritzel_core::shown(layers, layer) {
                continue;
            }
            self.draw_strokes(
                strokes
                    .iter()
                    .copied()
                    .filter(|stroke| stroke.layer == layer),
            );
            self.draw_texts(texts.iter().copied().filter(|text| text.layer == layer));
        }
    }

    /// Draws text boxes in ink black, on top of everything drawn so far.
    pub fn draw_texts<'a>(&mut self, texts: impl IntoIterator<Item = &'a TextBox>) {
        let mut paint = Paint::default();
        paint.set_color(Color::BLACK);
        let mut marker = Paint::default();
        let usual = PageColor::TEXT_MARKER;
        marker.blend_mode = BlendMode::Multiply;
        for text in texts {
            let layout = kritzel_text::layout(&text.markdown, text.width, text.size);
            for Highlight { area, color } in &layout.highlights {
                let (red, green, blue) = color.unwrap_or((usual.red, usual.green, usual.blue));
                marker.set_color_rgba8(red, green, blue, 255);
                if let Some(rect) = tiny_skia::Rect::from_xywh(
                    text.x + area.x,
                    text.y + area.y,
                    area.width,
                    area.height,
                ) {
                    self.pixmap.fill_rect(rect, &marker, self.transform(), None);
                }
            }
            let black = (layout.outline.as_slice(), (0, 0, 0));
            let inked = layout
                .inked
                .iter()
                .map(|(ink, outline)| (outline.as_slice(), ink.rgb()));
            for (outline, (red, green, blue)) in std::iter::once(black).chain(inked) {
                paint.set_color_rgba8(red, green, blue, 255);
                if let Some(path) = text_path(outline, text.x, text.y) {
                    self.pixmap
                        .fill_path(&path, &paint, FillRule::Winding, self.transform(), None);
                }
            }
        }
    }

    /// Draws the strokes of a page in `kritzel_ink::drawing_order`.
    ///
    /// Strokes that lie outside the part of the page this raster shows are
    /// skipped; on a page with much ink and a raster of a part of it, that
    /// is most of them.
    pub fn draw_strokes<'a>(&mut self, strokes: impl IntoIterator<Item = &'a Stroke>) {
        let (left, top) = self.origin;
        let (right, bottom) = (
            left + self.width() as f32 / self.scale,
            top + self.height() as f32 / self.scale,
        );
        for stroke in kritzel_ink::drawing_order(strokes) {
            // A line can be wider than the stroke's width, for example when
            // the pen leans; this much room around it is plenty.
            let room = stroke.width * 4.0;
            let outside = kritzel_ink::bounds([stroke]).is_some_and(|bounds| {
                bounds.max_x + room < left
                    || bounds.min_x - room > right
                    || bounds.max_y + room < top
                    || bounds.min_y - room > bottom
            });
            if !outside {
                self.draw_stroke(stroke);
            }
        }
    }

    /// Draws a complete stroke on top of everything drawn so far.
    pub fn draw_stroke(&mut self, stroke: &Stroke) {
        if stroke.brush == Brush::Highlighter {
            self.draw_highlighter(stroke);
            return;
        }
        if let Some(first) = stroke.points.first() {
            self.draw_dot(stroke, *first);
        }
        for index in 1..stroke.points.len() {
            self.draw_segment(stroke, index);
        }
    }

    /// Draws only the newest part of a stroke: the line to its last point.
    ///
    /// While writing, this is called after every new point, so each frame
    /// only draws what changed instead of the whole stroke.
    ///
    /// Only for pen and fountain pen strokes: a highlighter lies behind the
    /// ink, so the page has to be drawn again with `draw_strokes`.
    pub fn draw_stroke_end(&mut self, stroke: &Stroke) {
        debug_assert_ne!(
            stroke.brush,
            Brush::Highlighter,
            "highlighters are drawn whole"
        );
        match stroke.points.as_slice() {
            [] => {}
            [only] => self.draw_dot(stroke, *only),
            [.., _, _] => self.draw_segment(stroke, stroke.points.len() - 1),
        }
    }

    /// Draws a round dot, so a stroke is visible even before the pen moves.
    fn draw_dot(&mut self, stroke: &Stroke, point: StrokePoint) {
        let radius = kritzel_ink::dot_width(stroke, &point) / 2.0;
        let Some(circle) = PathBuilder::from_circle(point.x, point.y, radius) else {
            return;
        };
        self.pixmap.fill_path(
            &circle,
            &paint_for(stroke),
            FillRule::Winding,
            self.transform(),
            None,
        );
    }

    /// Draws the piece of `stroke` that ends at the point at `index`, as a
    /// smooth curve through the samples (see `kritzel_ink::curve`).
    fn draw_segment(&mut self, stroke: &Stroke, index: usize) {
        // While writing, the next sample is not known yet; the curve then
        // ends straight. Drawing the page again later uses the real
        // neighbor, which may differ a tiny bit.
        let curve = kritzel_ink::curve_to(&stroke.points, index);

        let paint = paint_for(stroke);
        for piece in curve.windows(2) {
            self.draw_line(stroke, piece[0], piece[1], &paint);
        }
    }

    /// Draws a straight line between two points of a curve.
    ///
    /// The width follows the mean pressure of both points. Round caps let
    /// consecutive lines overlap without gaps at the joints.
    fn draw_line(&mut self, stroke: &Stroke, from: StrokePoint, to: StrokePoint, paint: &Paint) {
        let mut builder = PathBuilder::new();
        builder.move_to(from.x, from.y);
        builder.line_to(to.x, to.y);
        // `finish` gives `None` when both points are the same, which happens
        // when the pen rests in place. The dot drawn earlier covers that.
        let Some(line) = builder.finish() else {
            return;
        };

        let style = tiny_skia::Stroke {
            width: kritzel_ink::width_between(stroke, &from, &to),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        self.pixmap
            .stroke_path(&line, paint, &style, self.transform(), None);
    }

    /// Draws a highlighter as one smooth path of constant width. Drawn piece
    /// by piece, the see-through pieces would darken where they overlap.
    fn draw_highlighter(&mut self, stroke: &Stroke) {
        let smoothed = kritzel_ink::smoothed(&stroke.points);
        let Some((first, rest)) = smoothed.split_first() else {
            return;
        };
        let mut builder = PathBuilder::new();
        builder.move_to(first.x, first.y);
        for point in rest {
            builder.line_to(point.x, point.y);
        }
        let Some(path) = builder.finish() else {
            // A single point, or all points in one place.
            self.draw_dot(stroke, *first);
            return;
        };
        let style = tiny_skia::Stroke {
            width: stroke.width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pixmap
            .stroke_path(&path, &paint_for(stroke), &style, self.transform(), None);
    }

    /// Converts logical units to device pixels.
    fn transform(&self) -> Transform {
        let (x, y) = self.origin;
        Transform::from_row(
            self.scale,
            0.0,
            0.0,
            self.scale,
            -x * self.scale,
            -y * self.scale,
        )
    }
}

/// `formula` alone on a see-through raster, filled with `color` (red,
/// green, blue), at `scale` device pixels per point. Its baseline lies
/// `formula.ascent * scale` pixels below the top. For showing a formula
/// outside a page, such as in a text field. `None` for an empty formula.
pub fn formula_raster(
    formula: &kritzel_text::Formula,
    scale: f32,
    color: (u8, u8, u8),
) -> Option<Raster> {
    let width = (formula.width * scale).ceil() as u32;
    let height = ((formula.ascent + formula.descent) * scale).ceil() as u32;
    let mut raster = Raster {
        pixmap: Pixmap::new(width, height)?,
        scale,
        origin: (0.0, 0.0),
    };
    let path = text_path(&formula.outline, 0.0, formula.ascent)?;
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.0, color.1, color.2, 255);
    let transform = raster.transform();
    raster
        .pixmap
        .fill_path(&path, &paint, FillRule::Winding, transform, None);
    Some(raster)
}

/// How many pixels high a page of `size` is when drawn `width` pixels wide.
pub fn height_for(size: PageSize, width: u32) -> u32 {
    (size.height * width as f32 / size.width).round() as u32
}

/// The paint that fills the line of `stroke`.
///
/// A highlighter multiplies its color with what lies below, like a marker
/// on paper: white turns into the marker color, and overlapping strokes get
/// darker.
fn paint_for(stroke: &Stroke) -> Paint<'static> {
    let color = stroke.color;
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.red, color.green, color.blue, 255);
    if stroke.brush == Brush::Highlighter {
        paint.blend_mode = BlendMode::Multiply;
    }
    paint
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::Paper;

    fn point(x: f32, y: f32, pressure: f32) -> StrokePoint {
        StrokePoint {
            x,
            y,
            pressure,
            time_ms: 0,
            tilt: None,
        }
    }

    fn page_of(size: PageSize, paper: Paper) -> Page {
        let mut page = Page::new(size);
        page.paper = paper;
        page
    }

    #[test]
    fn an_endless_page_shows_its_paper_where_the_raster_is() {
        let mut page = page_of(PageSize::A4, Paper::Lined);
        page.endless = true;
        page.origin = (-500.0, -500.0);
        let line_y = Paper::Lined
            .endless_pattern((0.0, -100.0), PageSize::A4)
            .lines[0]
            .1;
        // A raster of the area from 100 points above the page's (0, 0).
        let mut raster = Raster::for_area(20, 100, 1.0, (0.0, -100.0)).unwrap();
        raster.draw_paper(&page);
        assert!(has_ink(&raster, 10, (line_y + 100.0).round() as u32));
    }

    /// Whether the pixel at (`x`, `y`) in device pixels has any ink on it.
    fn has_ink(raster: &Raster, x: u32, y: u32) -> bool {
        raster.pixmap.pixel(x, y).unwrap().red() < 255
    }

    #[test]
    fn a_raster_of_part_of_a_page_draws_that_part() {
        // A dot at (60, 60) on the page lands at (10, 10) in a raster of
        // the area from (50, 50).
        let mut stroke = Stroke::new(4.0, PageColor::BLACK);
        stroke.push(point(60.0, 60.0, 1.0));
        let mut raster = Raster::for_area(20, 20, 1.0, (50.0, 50.0)).unwrap();
        raster.draw_stroke(&stroke);
        let pixel = |x: u32, y: u32| raster.pixmap.pixel(x, y).unwrap().red();
        assert_eq!(pixel(10, 10), 0);
        assert_eq!(pixel(2, 2), 255);
    }

    #[test]
    fn a_blank_raster_like_another_is_see_through_and_shows_the_same_part() {
        let mut stroke = Stroke::new(4.0, PageColor::BLACK);
        stroke.push(point(60.0, 60.0, 1.0));
        let mut raster = Raster::for_area(20, 20, 1.0, (50.0, 50.0))
            .unwrap()
            .blank_like();
        assert_eq!(raster.pixmap.pixel(2, 2).unwrap().alpha(), 0);
        raster.draw_stroke(&stroke);
        assert_eq!(raster.pixmap.pixel(10, 10).unwrap().alpha(), 255);
    }

    #[test]
    fn strokes_outside_the_raster_are_skipped_and_the_others_drawn() {
        let mut far = Stroke::new(4.0, PageColor::BLACK);
        far.push(point(500.0, 500.0, 1.0));
        let mut near = Stroke::new(4.0, PageColor::BLACK);
        near.push(point(60.0, 60.0, 1.0));
        let mut raster = Raster::for_area(20, 20, 1.0, (50.0, 50.0)).unwrap();
        raster.draw_strokes([&far, &near]);
        assert_eq!(raster.pixmap.pixel(10, 10).unwrap().red(), 0);
        let dark = raster
            .pixmap
            .pixels()
            .iter()
            .filter(|p| p.red() < 255)
            .count();
        assert!(dark > 0 && dark < 40, "{dark}");
    }

    #[test]
    fn a_picture_is_stretched_to_its_box() {
        // A 2 × 2 red picture shown as 10 × 10 points at (5, 5).
        let mut red = Pixmap::new(2, 2).unwrap();
        red.fill(Color::from_rgba8(255, 0, 0, 255));
        let image = ImageBox {
            x: 5.0,
            y: 5.0,
            width: 10.0,
            height: 10.0,
            angle: 0.0,
            skew: 0.0,
            png: red.encode_png().unwrap().into(),
        };
        let mut raster = Raster::new(20, 20, 1.0).unwrap();
        raster.draw_images([&image]);
        let green = |x: u32, y: u32| raster.pixmap.pixel(x, y).unwrap().green();
        assert_eq!(green(10, 10), 0);
        assert_eq!(raster.pixmap.pixel(10, 10).unwrap().red(), 255);
        // Outside the box the paper stays white.
        assert_eq!(green(2, 2), 255);
        assert_eq!(green(16, 16), 255);
    }

    #[test]
    fn a_formula_is_drawn_alone_in_its_color() {
        let formula = kritzel_text::typeset_formula("x^2", 12.0, false).unwrap();
        let raster = formula_raster(&formula, 2.0, (255, 0, 0)).unwrap();
        assert_eq!(raster.width(), (formula.width * 2.0).ceil() as u32);
        let pixels: Vec<_> = raster.pixmap.pixels().to_vec();
        assert!(pixels.iter().any(|pixel| pixel.alpha() == 0));
        assert!(
            pixels
                .iter()
                .any(|pixel| pixel.alpha() == 255 && pixel.red() == 255 && pixel.green() == 0)
        );
    }

    #[test]
    fn new_raster_is_blank_paper() {
        let raster = Raster::new(10, 10, 1.0).unwrap();
        assert!(!has_ink(&raster, 5, 5));
    }

    #[test]
    fn zero_size_gives_no_raster() {
        assert!(Raster::new(0, 10, 1.0).is_none());
    }

    #[test]
    fn stroke_leaves_ink_along_its_line() {
        let mut raster = Raster::new(100, 20, 1.0).unwrap();
        let mut stroke = Stroke::new(4.0, kritzel_core::Color::BLACK);
        stroke.push(point(10.0, 10.0, 1.0));
        stroke.push(point(90.0, 10.0, 1.0));

        raster.draw_stroke(&stroke);

        assert!(has_ink(&raster, 50, 10));
        assert!(!has_ink(&raster, 50, 2));
    }

    #[test]
    fn harder_pressure_draws_wider_line() {
        let mut raster = Raster::new(100, 40, 1.0).unwrap();
        let mut light = Stroke::new(10.0, kritzel_core::Color::BLACK);
        light.push(point(10.0, 10.0, 0.0));
        light.push(point(90.0, 10.0, 0.0));
        let mut hard = Stroke::new(10.0, kritzel_core::Color::BLACK);
        hard.push(point(10.0, 30.0, 1.0));
        hard.push(point(90.0, 30.0, 1.0));

        raster.draw_stroke(&light);
        raster.draw_stroke(&hard);

        // 4 pixels off the center line: only the hard stroke reaches that far.
        assert!(!has_ink(&raster, 50, 14));
        assert!(has_ink(&raster, 50, 34));
    }

    #[test]
    fn scale_maps_logical_units_to_device_pixels() {
        let mut raster = Raster::new(200, 40, 2.0).unwrap();
        let mut stroke = Stroke::new(2.0, kritzel_core::Color::BLACK);
        stroke.push(point(10.0, 10.0, 1.0));
        stroke.push(point(90.0, 10.0, 1.0));

        raster.draw_stroke(&stroke);

        assert!(has_ink(&raster, 100, 20));
    }

    #[test]
    fn single_point_draws_a_dot() {
        let mut raster = Raster::new(20, 20, 1.0).unwrap();
        let mut stroke = Stroke::new(4.0, kritzel_core::Color::BLACK);
        stroke.push(point(10.0, 10.0, 1.0));

        raster.draw_stroke_end(&stroke);

        assert!(has_ink(&raster, 10, 10));
    }

    #[test]
    fn stroke_is_drawn_in_its_color() {
        let mut raster = Raster::new(20, 20, 1.0).unwrap();
        let mut stroke = Stroke::new(6.0, kritzel_core::Color::rgb(255, 0, 0));
        stroke.push(point(2.0, 10.0, 1.0));
        stroke.push(point(18.0, 10.0, 1.0));
        raster.draw_stroke(&stroke);

        let pixel = raster.pixmap.pixel(10, 10).unwrap();
        assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (255, 0, 0));
    }

    #[test]
    fn highlighter_lies_behind_the_ink() {
        let blue = kritzel_core::Color::rgb(0, 0, 255);
        let mut ink = Stroke::new(4.0, blue);
        ink.push(point(10.0, 2.0, 1.0));
        ink.push(point(10.0, 18.0, 1.0));
        let mut highlighter = Stroke::new(8.0, kritzel_core::Color::rgb(255, 255, 0));
        highlighter.brush = Brush::Highlighter;
        highlighter.push(point(2.0, 10.0, 1.0));
        highlighter.push(point(18.0, 10.0, 1.0));

        let mut raster = Raster::new(20, 20, 1.0).unwrap();
        // The highlighter comes last but must still end up below the ink.
        raster.draw_strokes([&ink, &highlighter]);

        let crossing = raster.pixmap.pixel(10, 10).unwrap();
        assert_eq!(
            (crossing.red(), crossing.green(), crossing.blue()),
            (0, 0, 255)
        );
        let marked = raster.pixmap.pixel(4, 10).unwrap();
        assert_eq!((marked.red(), marked.green(), marked.blue()), (255, 255, 0));
    }

    #[test]
    fn encodes_as_png() {
        let raster = Raster::new(4, 4, 1.0).unwrap();
        let png = raster.encode_png();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn page_is_drawn_to_the_given_width() {
        let mut page = Page::new(kritzel_core::PageSize {
            width: 100.0,
            height: 200.0,
        });
        let mut stroke = Stroke::new(10.0, kritzel_core::Color::BLACK);
        stroke.push(point(50.0, 100.0, 1.0));
        page.strokes.push(stroke);

        let raster = Raster::for_page(&page, &[], 50, None).unwrap();
        assert_eq!((raster.width(), raster.height()), (50, 100));
        assert!(has_ink(&raster, 25, 50));
    }

    #[test]
    fn hidden_layers_are_not_drawn() {
        let mut page = Page::new(kritzel_core::PageSize {
            width: 100.0,
            height: 100.0,
        });
        let mut stroke = Stroke::new(10.0, kritzel_core::Color::BLACK);
        stroke.layer = 1;
        stroke.push(point(50.0, 50.0, 1.0));
        page.strokes.push(stroke);
        let shown = Layer {
            name: None,
            visible: true,
        };
        let hidden = Layer {
            visible: false,
            ..shown.clone()
        };

        let raster = Raster::for_page(&page, &[shown.clone(), hidden], 100, None).unwrap();
        assert!(!has_ink(&raster, 50, 50));
        let raster = Raster::for_page(&page, &[shown.clone(), shown], 100, None).unwrap();
        assert!(has_ink(&raster, 50, 50));
    }

    #[test]
    fn text_boxes_lie_between_the_ink_of_lower_and_upper_layers() {
        let mut page = Page::new(kritzel_core::PageSize {
            width: 200.0,
            height: 60.0,
        });
        // A wide stroke right through the text, once below and once above.
        let stroke_on = |layer| {
            let mut stroke = Stroke::new(40.0, kritzel_core::Color::rgb(0, 0, 255));
            stroke.layer = layer;
            stroke.push(point(0.0, 30.0, 1.0));
            stroke.push(point(200.0, 30.0, 1.0));
            stroke
        };
        page.texts.push(TextBox {
            x: 10.0,
            y: 10.0,
            width: 180.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: "# MMMM".to_owned(),
            layer: 1,
        });
        let layers = [Layer::default(), Layer::default(), Layer::default()];
        // Black text shows as pixels without any blue.
        let has_black = |raster: &Raster| {
            (0..200)
                .flat_map(|x| (0..60).map(move |y| (x, y)))
                .any(|(x, y)| {
                    let pixel = raster.pixmap.pixel(x, y).unwrap();
                    pixel.blue() < 100
                })
        };

        page.strokes = vec![stroke_on(0)];
        assert!(has_black(
            &Raster::for_page(&page, &layers, 200, None).unwrap()
        ));
        page.strokes = vec![stroke_on(2)];
        assert!(!has_black(
            &Raster::for_page(&page, &layers, 200, None).unwrap()
        ));
    }

    #[test]
    fn lined_paper_has_lines_and_blank_paper_has_none() {
        let size = PageSize {
            width: 100.0,
            height: 100.0,
        };
        let line_y = Paper::Lined.pattern(size).lines[0].1.round() as u32;

        let mut lined = Raster::new(100, 100, 1.0).unwrap();
        lined.draw_paper(&page_of(size, Paper::Lined));
        assert!(has_ink(&lined, 50, line_y));
        assert!(!has_ink(&lined, 50, 5));

        let mut blank = Raster::new(100, 100, 1.0).unwrap();
        blank.draw_paper(&page_of(size, Paper::Blank));
        assert!(!has_ink(&blank, 50, line_y));
    }

    #[test]
    fn dotted_paper_has_dots_at_the_grid() {
        let mut raster = Raster::new(40, 40, 1.0).unwrap();
        raster.draw_paper(&page_of(
            PageSize {
                width: 40.0,
                height: 40.0,
            },
            Paper::Dotted,
        ));
        let (dot_x, dot_y) = Paper::Dotted
            .pattern(PageSize {
                width: 40.0,
                height: 40.0,
            })
            .dots[0];
        let grid = dot_x.round() as u32;
        assert_eq!(dot_x, dot_y);
        assert!(has_ink(&raster, grid, grid));
        assert!(!has_ink(&raster, grid + 6, grid + 6));
    }

    #[test]
    fn background_is_stretched_over_the_page() {
        // A 2 × 1 image: red on the left, blue on the right.
        let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
        let mut raster = Raster::new(20, 10, 1.0).unwrap();
        let page = PageSize {
            width: 20.0,
            height: 10.0,
        };
        raster.draw_background(&pixels, 2, 1, page);
        let left = raster.pixmap.pixel(2, 5).unwrap();
        let right = raster.pixmap.pixel(17, 5).unwrap();
        assert_eq!((left.red(), left.blue()), (255, 0));
        assert_eq!((right.red(), right.blue()), (0, 255));
    }

    #[test]
    fn background_of_the_wrong_size_is_ignored() {
        let mut raster = Raster::new(4, 4, 1.0).unwrap();
        raster.draw_background(&[0; 7], 2, 1, PageSize::A4);
        assert!(!has_ink(&raster, 1, 1));
    }

    #[test]
    fn text_boxes_are_drawn() {
        let mut raster = Raster::new(200, 60, 1.0).unwrap();
        raster.draw_texts(&[TextBox {
            x: 10.0,
            y: 10.0,
            width: 180.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: "# MMMM".to_owned(),
            layer: 0,
        }]);
        let inked = (0..200)
            .flat_map(|x| (0..60).map(move |y| (x, y)))
            .filter(|&(x, y)| has_ink(&raster, x, y))
            .count();
        assert!(inked > 50, "only {inked} pixels inked");
        assert!(!has_ink(&raster, 5, 5));
    }
}
