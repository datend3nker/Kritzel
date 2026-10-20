//! Documents and their pages.
//!
//! Positions and sizes on a page are in points (1/72 inch), the unit PDF
//! uses, so imported PDF pages and exported files line up without
//! conversion. The origin is the top left corner of the page.

use crate::Stroke;

/// Width and height of a page, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl PageSize {
    /// ISO A4, 210 × 297 mm.
    pub const A4: PageSize = PageSize {
        width: 595.28,
        height: 841.89,
    };

    /// US Letter, 8.5 × 11 inch.
    pub const LETTER: PageSize = PageSize {
        width: 612.0,
        height: 792.0,
    };
}

/// One page of a document with everything written on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub size: PageSize,
    /// Strokes in the order they were drawn; later ones are on top.
    pub strokes: Vec<Stroke>,
}

impl Page {
    /// Creates an empty page.
    pub fn new(size: PageSize) -> Self {
        Self {
            size,
            strokes: Vec::new(),
        }
    }
}

/// A notebook: a list of pages.
///
/// A document always has at least one page, so there is always somewhere to
/// write.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pages: Vec<Page>,
}

impl Document {
    /// Creates a document with one empty page of the given size.
    pub fn new(page_size: PageSize) -> Self {
        Self {
            pages: vec![Page::new(page_size)],
        }
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// The page at `index`, or `None` if there is no such page.
    pub fn page_mut(&mut self, index: usize) -> Option<&mut Page> {
        self.pages.get_mut(index)
    }

    /// Adds an empty page at the end, with the size of the last page, and
    /// returns its index.
    pub fn add_page(&mut self) -> usize {
        let size = self.pages.last().expect("a document has a page").size;
        self.pages.push(Page::new(size));
        self.pages.len() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    #[test]
    fn new_document_has_one_empty_page() {
        let document = Document::new(PageSize::A4);
        assert_eq!(document.pages().len(), 1);
        assert!(document.pages()[0].strokes.is_empty());
    }

    #[test]
    fn added_page_comes_last_with_the_same_size() {
        let mut document = Document::new(PageSize::LETTER);
        let index = document.add_page();
        assert_eq!(index, 1);
        assert_eq!(document.pages()[1].size, PageSize::LETTER);
    }

    #[test]
    fn strokes_are_kept_on_their_page() {
        let mut document = Document::new(PageSize::A4);
        document.add_page();
        document
            .page_mut(1)
            .unwrap()
            .strokes
            .push(Stroke::new(2.0, Color::BLACK));
        assert!(document.pages()[0].strokes.is_empty());
        assert_eq!(document.pages()[1].strokes.len(), 1);
    }

    #[test]
    fn missing_page_is_none() {
        let mut document = Document::new(PageSize::A4);
        assert!(document.page_mut(1).is_none());
    }
}
