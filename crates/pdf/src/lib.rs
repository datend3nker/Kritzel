//! PDF files: reading pages to write on, and exporting notebooks as PDF.
//! See ADR 0009 (`docs/decisions/0009-pdf-with-hayro-and-krilla.md`).
//!
//! PDF files come from anywhere and are untrusted. The libraries used here
//! are written in safe Rust; errors are returned, never shown, since only
//! `app-gtk` produces text for the user.

mod export;

pub use export::{ExportError, export};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use kritzel_core::PageSize;

/// Largest side of a rendered page, in pixels. hayro's pixmaps cannot be
/// larger, and it keeps a single page from using too much memory.
const MAX_PIXELS_PER_SIDE: u32 = 8192;

/// Why a PDF could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// The file is not a PDF, or too broken to read.
    Invalid,
    /// The PDF is encrypted and cannot be read without a password, or with
    /// a method hayro does not support.
    Encrypted,
    /// The PDF has no pages.
    Empty,
}

/// A PDF file that was read successfully.
pub struct PdfFile {
    pdf: Pdf,
}

impl std::fmt::Debug for PdfFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfFile")
            .field("pages", &self.page_count())
            .finish()
    }
}

/// A rendered page: premultiplied RGBA, 4 bytes per pixel, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl PdfFile {
    /// Reads the PDF in `bytes`.
    pub fn open(bytes: &[u8]) -> Result<Self, OpenError> {
        let pdf = Pdf::new(bytes.to_vec()).map_err(|error| match error {
            hayro::hayro_syntax::LoadPdfError::Decryption(_) => OpenError::Encrypted,
            _ => OpenError::Invalid,
        })?;
        if pdf.pages().is_empty() {
            return Err(OpenError::Empty);
        }
        Ok(Self { pdf })
    }

    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// The size of the page at `index` in points, as it is shown (with its
    /// rotation applied). A page longer than `PageSize::MAX_SIDE` is shrunk
    /// to fit, keeping its shape. `None` if there is no such page, or its
    /// size is not usable, such as a side of zero.
    pub fn page_size(&self, index: usize) -> Option<PageSize> {
        let (width, height) = self.pdf.pages().get(index)?.render_dimensions();
        let longest = width.max(height);
        // The longest side becomes exactly the largest, so rounding cannot
        // take it past.
        let fit = |side: f32| match side == longest {
            true => side.min(PageSize::MAX_SIDE),
            false => side * (PageSize::MAX_SIDE / longest).min(1.0),
        };
        let size = PageSize {
            width: fit(width),
            height: fit(height),
        };
        size.is_valid().then_some(size)
    }

    /// Renders the page at `index` into about `width` × `height` pixels on white.
    /// `None` if there is no such page or the size is zero.
    pub fn render_page(&self, index: usize, width: u32, height: u32) -> Option<Image> {
        let page = self.pdf.pages().get(index)?;
        let width = width.min(MAX_PIXELS_PER_SIDE);
        let height = height.min(MAX_PIXELS_PER_SIDE);
        if width == 0 || height == 0 {
            return None;
        }
        let (page_width, page_height) = page.render_dimensions();
        let pixmap_settings = PixmapSettings {
            x_scale: width as f32 / page_width,
            y_scale: height as f32 / page_height,
            bg_color: WHITE,
        };
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &pixmap_settings,
        );
        // hayro sizes the pixmap by truncating `page size * scale`, which can
        // come out one pixel short; the image reports what it really holds.
        Some(Image {
            width: u32::from(pixmap.width()),
            height: u32::from(pixmap.height()),
            pixels: pixmap.data_as_u8_slice().to_vec(),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use krilla::color::rgb;
    use krilla::geom::{PathBuilder, Rect};
    use krilla::page::PageSettings;
    use krilla::paint::Fill;

    /// A PDF with two pages: 200 × 100 points with the left half red, and
    /// 100 × 100 points, empty.
    pub(crate) fn sample_pdf() -> Vec<u8> {
        let mut document = krilla::Document::new();
        {
            let mut page = document.start_page_with(PageSettings::from_wh(200.0, 100.0).unwrap());
            let mut surface = page.surface();
            let mut path = PathBuilder::new();
            path.push_rect(Rect::from_xywh(0.0, 0.0, 100.0, 100.0).unwrap());
            surface.set_fill(Some(Fill {
                paint: rgb::Color::new(255, 0, 0).into(),
                ..Default::default()
            }));
            surface.draw_path(&path.finish().unwrap());
            surface.finish();
            page.finish();
        }
        document
            .start_page_with(PageSettings::from_wh(100.0, 100.0).unwrap())
            .finish();
        document.finish().unwrap()
    }

    /// The red, green and blue of a pixel of `image`.
    fn rgb_at(image: &Image, x: u32, y: u32) -> (u8, u8, u8) {
        let start = ((y * image.width + x) * 4) as usize;
        let pixel = &image.pixels[start..start + 3];
        (pixel[0], pixel[1], pixel[2])
    }

    #[test]
    fn reads_pages_and_their_sizes() {
        let pdf = PdfFile::open(&sample_pdf()).unwrap();
        assert_eq!(pdf.page_count(), 2);
        assert_eq!(
            pdf.page_size(0),
            Some(PageSize {
                width: 200.0,
                height: 100.0
            })
        );
        assert_eq!(pdf.page_size(2), None);
    }

    #[test]
    fn pages_longer_than_kritzel_allows_are_shrunk() {
        let mut document = krilla::Document::new();
        document
            .start_page_with(PageSettings::from_wh(28_800.0, 100.0).unwrap())
            .finish();
        let pdf = PdfFile::open(&document.finish().unwrap()).unwrap();
        assert_eq!(
            pdf.page_size(0),
            Some(PageSize {
                width: PageSize::MAX_SIDE,
                height: 50.0
            })
        );
    }

    #[test]
    fn renders_a_page() {
        let pdf = PdfFile::open(&sample_pdf()).unwrap();
        let image = pdf.render_page(0, 40, 20).unwrap();
        assert_eq!(
            (image.width, image.height, image.pixels.len()),
            (40, 20, 40 * 20 * 4)
        );
        assert_eq!(rgb_at(&image, 5, 10), (255, 0, 0));
        assert_eq!(rgb_at(&image, 35, 10), (255, 255, 255));
    }

    #[test]
    fn other_files_are_invalid() {
        assert_eq!(PdfFile::open(b"hello").unwrap_err(), OpenError::Invalid);
    }

    /// A small random number generator (xorshift), so the test below is the
    /// same on every run and needs no extra crate.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, limit: usize) -> usize {
            (self.next() % limit.max(1) as u64) as usize
        }
    }

    /// Randomly broken PDFs must give an error or a page, never a crash.
    /// A cheap stand-in for real fuzzing (roadmap E6.5).
    #[test]
    fn broken_pdfs_never_crash() {
        let original = sample_pdf();
        let mut random = Random(0x6b72_6974_7a65_6c50);
        for _ in 0..1_000 {
            let mut bytes = original.clone();
            for _ in 0..1 + random.below(4) {
                let position = random.below(bytes.len());
                match random.below(3) {
                    0 => bytes[position] = random.next() as u8,
                    1 => bytes.truncate(position.max(1)),
                    _ => bytes.insert(position, random.next() as u8),
                }
            }
            if let Ok(pdf) = PdfFile::open(&bytes) {
                for index in 0..pdf.page_count() {
                    let _ = pdf.page_size(index);
                    let _ = pdf.render_page(index, 20, 20);
                }
            }
        }
    }
}
