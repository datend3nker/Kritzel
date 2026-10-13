//! The document model of Kritzel: pages, layers, the objects on them, and
//! undo/redo.
//!
//! This crate depends on no other workspace crate and on no platform library,
//! so every frontend can use it and it can be tested without a UI.

mod document;
mod stroke;

pub use document::{Background, Changed, Document, Page, PageSize, Paper};
pub use stroke::{Brush, Color, Stroke, StrokePoint};
