//! Stroke model of Kritzel: the points a pen leaves behind and how wide the
//! line is at each of them.
//!
//! Like every crate except `app-gtk`, this one knows nothing about GTK or the
//! platform. Coordinates are plain numbers; which unit they use is up to the
//! caller.

/// Share of the full stroke width that is left at zero pressure.
///
/// Without a minimum, a very light touch would draw an invisible line.
/// The value is a first guess for the pen spike and still has to be tuned on
/// real devices.
const MIN_WIDTH_FACTOR: f32 = 0.3;

/// One sampled position of the pen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    /// Pen pressure from 0.0 (barely touching) to 1.0 (full pressure).
    pub pressure: f32,
}

/// A line drawn in one go, from putting the pen down to lifting it.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Width of the line at full pressure.
    pub width: f32,
    pub points: Vec<StrokePoint>,
}

impl Stroke {
    /// Creates an empty stroke that is `width` wide at full pressure.
    pub fn new(width: f32) -> Self {
        Self {
            width,
            points: Vec::new(),
        }
    }

    /// Adds the next point of the stroke.
    pub fn push(&mut self, point: StrokePoint) {
        self.points.push(point);
    }

    /// Width of the line at the given pressure.
    ///
    /// Grows linearly from `MIN_WIDTH_FACTOR * width` at no pressure to the
    /// full width at full pressure. Pressure outside 0.0..=1.0 is clamped.
    pub fn width_at(&self, pressure: f32) -> f32 {
        let pressure = pressure.clamp(0.0, 1.0);
        self.width * (MIN_WIDTH_FACTOR + (1.0 - MIN_WIDTH_FACTOR) * pressure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pressure_gives_full_width() {
        let stroke = Stroke::new(4.0);
        assert_eq!(stroke.width_at(1.0), 4.0);
    }

    #[test]
    fn harder_pressure_gives_wider_line() {
        let stroke = Stroke::new(4.0);
        assert!(stroke.width_at(0.8) > stroke.width_at(0.2));
    }

    #[test]
    fn no_pressure_still_gives_visible_line() {
        let stroke = Stroke::new(4.0);
        assert_eq!(stroke.width_at(0.0), 4.0 * MIN_WIDTH_FACTOR);
    }

    #[test]
    fn pressure_out_of_range_is_clamped() {
        let stroke = Stroke::new(4.0);
        assert_eq!(stroke.width_at(1.5), stroke.width_at(1.0));
        assert_eq!(stroke.width_at(-0.5), stroke.width_at(0.0));
    }
}
