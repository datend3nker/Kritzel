//! Portable rendering: draws strokes into a pixel buffer that any frontend
//! can show on screen.
//!
//! Uses tiny-skia, a CPU renderer in pure Rust, so it runs on every platform
//! without GTK or a GPU. This is the first prototype of the pen spike
//! (roadmap E2.3); the backend is decided in ADR 0006
//! (`docs/decisions/0006-platforms-and-portable-rendering.md`).

use kritzel_core::{Stroke, StrokePoint};
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Transform};

/// Background color of the page.
const PAPER: Color = Color::WHITE;

/// A pixel buffer that strokes are drawn into.
///
/// Strokes are given in logical units (for GTK: logical pixels). The raster
/// multiplies them by `scale`, so lines stay sharp on HiDPI screens.
pub struct Raster {
    pixmap: Pixmap,
    scale: f32,
}

impl Raster {
    /// Creates a blank raster of `width` × `height` device pixels.
    ///
    /// Returns `None` if a side is zero, which happens while a window is
    /// still being laid out.
    pub fn new(width: u32, height: u32, scale: f32) -> Option<Self> {
        let mut raster = Self {
            pixmap: Pixmap::new(width, height)?,
            scale,
        };
        raster.clear();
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

    /// Erases everything drawn so far.
    pub fn clear(&mut self) {
        self.pixmap.fill(PAPER);
    }

    /// Draws a complete stroke.
    pub fn draw_stroke(&mut self, stroke: &Stroke) {
        if let Some(first) = stroke.points.first() {
            self.draw_dot(stroke, *first);
        }
        for pair in stroke.points.windows(2) {
            self.draw_segment(stroke, pair[0], pair[1]);
        }
    }

    /// Draws only the newest part of a stroke: the line to its last point.
    ///
    /// While writing, this is called after every new point, so each frame
    /// only draws what changed instead of the whole stroke.
    pub fn draw_stroke_end(&mut self, stroke: &Stroke) {
        match stroke.points.as_slice() {
            [] => {}
            [only] => self.draw_dot(stroke, *only),
            [.., previous, last] => self.draw_segment(stroke, *previous, *last),
        }
    }

    /// Draws a round dot, so a stroke is visible even before the pen moves.
    fn draw_dot(&mut self, stroke: &Stroke, point: StrokePoint) {
        let radius = kritzel_ink::width_at(stroke, point.pressure) / 2.0;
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

    /// Draws a straight line between two neighboring points.
    ///
    /// The width follows the mean pressure of both points. Round caps let
    /// consecutive segments overlap without gaps at the joints.
    fn draw_segment(&mut self, stroke: &Stroke, from: StrokePoint, to: StrokePoint) {
        let mut builder = PathBuilder::new();
        builder.move_to(from.x, from.y);
        builder.line_to(to.x, to.y);
        // `finish` gives `None` when both points are the same, which happens
        // when the pen rests in place. The dot drawn earlier covers that.
        let Some(line) = builder.finish() else {
            return;
        };

        let style = tiny_skia::Stroke {
            width: kritzel_ink::width_at(stroke, (from.pressure + to.pressure) / 2.0),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        self.pixmap
            .stroke_path(&line, &paint_for(stroke), &style, self.transform(), None);
    }

    /// Converts logical units to device pixels.
    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }
}

/// The paint that fills the line of `stroke`.
fn paint_for(stroke: &Stroke) -> Paint<'static> {
    let color = stroke.color;
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.red, color.green, color.blue, 255);
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32, pressure: f32) -> StrokePoint {
        StrokePoint { x, y, pressure }
    }

    /// Whether the pixel at (`x`, `y`) in device pixels has any ink on it.
    fn has_ink(raster: &Raster, x: u32, y: u32) -> bool {
        raster.pixmap.pixel(x, y).unwrap().red() < 255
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
}
