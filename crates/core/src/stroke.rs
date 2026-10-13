//! Strokes: the lines a pen leaves on a page.
//!
//! Only the data lives here. How a stroke's width follows the pressure is
//! ink logic and belongs to the `ink` crate.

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
}
