//! Ink logic of Kritzel: how strokes look and behave. The stroke data itself
//! is part of the document model in `kritzel-core`.
//!
//! Like every crate except `app-gtk`, this one knows nothing about GTK or the
//! platform. Coordinates are plain numbers; which unit they use is up to the
//! caller.

use kritzel_core::Stroke;

/// Share of the full stroke width that is left at zero pressure.
///
/// Without a minimum, a very light touch would draw an invisible line.
/// The value is a first guess for the pen spike and still has to be tuned on
/// real devices.
const MIN_WIDTH_FACTOR: f32 = 0.3;

/// Width of `stroke` at the given pressure.
///
/// Grows linearly from `MIN_WIDTH_FACTOR * stroke.width` at no pressure to
/// the full width at full pressure. Pressure outside 0.0..=1.0 is clamped.
pub fn width_at(stroke: &Stroke, pressure: f32) -> f32 {
    let pressure = pressure.clamp(0.0, 1.0);
    stroke.width * (MIN_WIDTH_FACTOR + (1.0 - MIN_WIDTH_FACTOR) * pressure)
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
}
