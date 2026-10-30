//! Strokes: the lines a pen leaves on a page.
//!
//! Only the data lives here. How a stroke's width follows the pressure is
//! ink logic and belongs to the `ink` crate.

/// An opaque color in sRGB, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);

    /// The yellow of `==highlighted==` text in text boxes, multiplied with
    /// the page like a highlighter.
    pub const TEXT_MARKER: Color = Color::rgb(0xf8, 0xe4, 0x5c);

    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

/// How a stroke is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brush {
    /// Ink whose width follows the pressure.
    Pen,
    /// A see-through marker of constant width, drawn behind the ink.
    Highlighter,
    /// Ink from a broad nib, like a fountain pen's: wide where the line
    /// runs along the pen's lean, thin across it. The pen's tilt turns the
    /// nib.
    Fountain,
}

/// One sampled position of the pen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    /// Pen pressure from 0.0 (barely touching) to 1.0 (full pressure).
    pub pressure: f32,
    /// When the point was sampled, in milliseconds after the stroke
    /// started. Lets the ink be replayed as it was written.
    pub time_ms: u32,
    /// How far the pen leans along x and y, each from -1.0 to 1.0; `None`
    /// if the pen does not report it. Kept for tools that will shape their
    /// line with it, like a fountain pen (roadmap E15.5); a fineliner
    /// ignores it.
    pub tilt: Option<(f32, f32)>,
}

/// What a shape is: the lines `Shape::kind` stands for, see
/// `kritzel_ink::shape_points`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Line,
    Arrow,
    /// A rectangle with `from` and `to` as opposite corners.
    Rectangle,
    /// An ellipse inside the rectangle from `from` to `to`.
    Ellipse,
}

/// How a stroke was made by the shape tool, so that it can be adjusted
/// afterwards: the stroke's points are drawn from this again when `from`
/// or `to` move. The points stay the stroke's content for everything else
/// (drawing, erasing, export), so a stroke with a shape needs no special
/// handling there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Where the pen went down, in points on the page.
    pub from: (f32, f32),
    /// Where the pen was lifted, in points on the page.
    pub to: (f32, f32),
}

/// A line drawn in one go, from putting the pen down to lifting it.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Width of the line at full pressure.
    pub width: f32,
    pub color: Color,
    pub brush: Brush,
    /// When the stroke was started, in milliseconds since 1970-01-01 UTC.
    /// Zero if unknown.
    pub started_at_ms: u64,
    pub points: Vec<StrokePoint>,
    /// Index of the layer the stroke is on, see `Document::layers`.
    pub layer: usize,
    /// Set if the stroke is a shape that can be adjusted.
    pub shape: Option<Shape>,
}

impl Stroke {
    /// Creates an empty pen stroke that is `width` wide at full pressure.
    /// Set `brush` afterwards for another kind of stroke.
    pub fn new(width: f32, color: Color) -> Self {
        Self {
            width,
            color,
            brush: Brush::Pen,
            started_at_ms: 0,
            layer: 0,
            shape: None,
            points: Vec::new(),
        }
    }

    /// Adds the next point of the stroke.
    pub fn push(&mut self, point: StrokePoint) {
        self.points.push(point);
    }
}
