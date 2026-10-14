//! Saving notebooks without blocking the interface.
//!
//! Saving takes a snapshot of the document on the main thread, which only
//! copies the pages (attached PDFs are shared, not copied), and writes it
//! to disk on another thread. So writing never stalls while a notebook is
//! saved, even when it holds large PDFs.
//!
//! Two saves of the same notebook can overlap, for example a save in the
//! background and the last save when the notebook closes. Every snapshot
//! carries a version that grows with each one. Writes of one file take
//! turns, and a snapshot that is older than what was written last is
//! dropped, so an older state never replaces a newer one.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use adw::gtk::glib;
use kritzel_core::Document;

use crate::notebook::{FILE_PREVIEW_WIDTH, draw_page};

/// The version last written to one notebook file. Shared by every save of
/// that file; holding the lock while writing makes saves take turns.
#[derive(Debug, Clone, Default)]
pub struct Written(Arc<Mutex<u64>>);

/// The state of a notebook to be written to its file.
pub struct Snapshot {
    document: Document,
    preview: Option<Vec<u8>>,
    path: PathBuf,
    version: u64,
    written: Written,
}

impl Snapshot {
    /// Takes the pages and attached PDFs of `document`, without its undo
    /// history, and draws the preview of its first page for the library.
    ///
    /// `version` must be larger than that of every earlier snapshot of the
    /// same file that shares `written`.
    pub fn new(
        document: &Document,
        pdfs: &[Option<kritzel_pdf::PdfFile>],
        path: PathBuf,
        version: u64,
        written: Written,
    ) -> Self {
        let preview =
            draw_page(document, pdfs, 0, FILE_PREVIEW_WIDTH).map(|raster| raster.encode_png());
        let document = Document::from_parts(document.pages().to_vec(), document.pdfs().to_vec())
            .expect("a document's own pages and PDFs fit together");
        Self {
            document,
            preview,
            path,
            version,
            written,
        }
    }

    /// Writes the snapshot to its file, unless a newer one was written
    /// already. Waits while another save of the same file is writing. May
    /// run on any thread.
    pub fn write(self) -> io::Result<()> {
        // A save that panicked left the version as it was; the next save
        // can still write.
        let mut written = self
            .written
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *written >= self.version {
            return Ok(());
        }
        let started = Instant::now();
        kritzel_io::native::save(
            &self.document,
            self.version,
            self.preview.as_deref(),
            &self.path,
        )?;
        *written = self.version;
        // The file holds every step of the older journals now.
        kritzel_io::journal::remove_journals_before(&self.path, self.version);
        glib::g_info!(
            "kritzel",
            "Saved {} in {} ms",
            self.path.display(),
            started.elapsed().as_millis()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::{Document, PageSize};

    #[test]
    fn older_snapshot_does_not_replace_a_newer_one() {
        let dir = std::env::temp_dir().join(format!("kritzel-saving-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notebook.kritzel");
        let written = Written::default();

        let mut document = Document::new(PageSize::A4);
        let older = Snapshot::new(&document, &[], path.clone(), 1, written.clone());
        document.add_page();
        let newer = Snapshot::new(&document, &[], path.clone(), 2, written.clone());

        newer.write().unwrap();
        older.write().unwrap();
        let saved = kritzel_io::native::load(&path).unwrap();
        assert_eq!(saved.pages().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
