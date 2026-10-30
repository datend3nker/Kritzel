//! The document model of Kritzel: pages, layers, the objects on them, and
//! undo/redo.
//!
//! This crate depends on no other workspace crate and on no platform library,
//! so every frontend can use it and it can be tested without a UI.

mod document;
mod paper;
mod stroke;
mod transform;

pub use document::{
    Background, Change, Changed, Document, ImageBox, Layer, MAX_TAG_LENGTH, MAX_TAGS, Page,
    PageSize, Step, StepDoesNotFit, TextBox, clean_tags, new_page_id, shown,
};
pub use paper::{PAPER_DOT_RADIUS, PAPER_LINE_WIDTH, PAPER_PATTERN_COLOR, Paper, PaperPattern};
pub use stroke::{Brush, Color, Shape, ShapeKind, Stroke, StrokePoint};
pub use transform::Transform;
