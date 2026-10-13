//! Ink logic of Kritzel: how strokes look and behave. The stroke data itself
//! is part of the document model in `kritzel-core`.
//!
//! Like every crate except `app-gtk`, this one knows nothing about GTK or the
//! platform. Coordinates are plain numbers; which unit they use is up to the
//! caller.

use kritzel_core::{Brush, Stroke, StrokePoint};

/// Share of the full stroke width that is left at zero pressure.
///
/// Without a minimum, a very light touch would draw an invisible line.
/// The value is a first guess for the pen spike and still has to be tuned on
/// real devices.
const MIN_WIDTH_FACTOR: f32 = 0.3;

/// Width of `stroke` at the given pressure.
///
/// A pen stroke grows linearly from `MIN_WIDTH_FACTOR * stroke.width` at no
/// pressure to the full width at full pressure; pressure outside 0.0..=1.0
/// is clamped. A highlighter, like a real marker, is always full width.
pub fn width_at(stroke: &Stroke, pressure: f32) -> f32 {
    if stroke.brush == Brush::Highlighter {
        return stroke.width;
    }
    let pressure = pressure.clamp(0.0, 1.0);
    stroke.width * (MIN_WIDTH_FACTOR + (1.0 - MIN_WIDTH_FACTOR) * pressure)
}

/// Whether a circle at (`x`, `y`) with `radius` touches the line of
/// `stroke`, including the line's width. Used by the eraser.
pub fn hits(stroke: &Stroke, x: f32, y: f32, radius: f32) -> bool {
    let touches = |a: StrokePoint, b: StrokePoint| {
        let half_width = width_at(stroke, (a.pressure + b.pressure) / 2.0) / 2.0;
        distance_to_segment(x, y, a, b) <= radius + half_width
    };
    match stroke.points.as_slice() {
        [] => false,
        [only] => touches(*only, *only),
        points => points.windows(2).any(|pair| touches(pair[0], pair[1])),
    }
}

/// Distance from (`x`, `y`) to the straight line between `a` and `b`.
fn distance_to_segment(x: f32, y: f32, a: StrokePoint, b: StrokePoint) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_squared = dx * dx + dy * dy;
    // How far along the segment the closest point lies, from 0.0 at `a` to
    // 1.0 at `b`. A segment of length zero is just the point `a`.
    let t = if length_squared == 0.0 {
        0.0
    } else {
        (((x - a.x) * dx + (y - a.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    let (closest_x, closest_y) = (a.x + t * dx, a.y + t * dy);
    ((x - closest_x).powi(2) + (y - closest_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::Color;

    #[test]
    fn full_pressure_gives_full_width() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(width_at(&stroke, 1.0), 4.0);
    }

    #[test]
    fn harder_pressure_gives_wider_line() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert!(width_at(&stroke, 0.8) > width_at(&stroke, 0.2));
    }

    #[test]
    fn no_pressure_still_gives_visible_line() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(width_at(&stroke, 0.0), 4.0 * MIN_WIDTH_FACTOR);
    }

    #[test]
    fn pressure_out_of_range_is_clamped() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(width_at(&stroke, 1.5), width_at(&stroke, 1.0));
        assert_eq!(width_at(&stroke, -0.5), width_at(&stroke, 0.0));
    }

    /// A horizontal stroke from (0, 0) to (10, 0), 2 wide at full pressure.
    fn line() -> Stroke {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for x in [0.0, 10.0] {
            stroke.push(StrokePoint {
                x,
                y: 0.0,
                pressure: 1.0,
            });
        }
        stroke
    }

    #[test]
    fn eraser_on_the_line_hits() {
        assert!(hits(&line(), 5.0, 0.0, 0.5));
    }

    #[test]
    fn line_width_counts() {
        // 1.0 is half the line width, 0.5 the eraser radius.
        assert!(hits(&line(), 5.0, 1.4, 0.5));
        assert!(!hits(&line(), 5.0, 1.6, 0.5));
    }

    #[test]
    fn beyond_the_end_is_measured_to_the_end_point() {
        assert!(hits(&line(), 11.0, 0.0, 0.5));
        assert!(!hits(&line(), 12.0, 0.0, 0.5));
    }

    #[test]
    fn single_point_stroke_can_be_hit() {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        stroke.push(StrokePoint {
            x: 3.0,
            y: 3.0,
            pressure: 1.0,
        });
        assert!(hits(&stroke, 3.0, 4.0, 0.5));
        assert!(!hits(&stroke, 3.0, 5.0, 0.5));
    }

    #[test]
    fn empty_stroke_is_never_hit() {
        assert!(!hits(&Stroke::new(2.0, Color::BLACK), 0.0, 0.0, 10.0));
    }

    #[test]
    fn highlighter_ignores_pressure() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Highlighter;
        assert_eq!(width_at(&stroke, 0.1), 10.0);
    }
}
