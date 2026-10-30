//! The journal of a notebook: every step since the last save, appended to
//! a small file next to the notebook as it happens (ADR 0012,
//! `docs/decisions/0012-journal-between-saves.md`).
//!
//! Writing the whole notebook takes time once it holds large PDFs, so it
//! is saved only now and then. In between, each change costs only its own
//! few bytes in the journal. After a crash, opening the notebook replays
//! the journal, which brings back the changes and their undo history.
//!
//! Each save of the notebook has a number, its generation. A journal
//! continues one generation and is named after it:
//! `.Name.kritzel.journal-7` holds the steps made on generation 7. When
//! the app saves, it starts the next journal at once and removes the older
//! journals once the save is on disk. After a crash in between, the
//! journals are replayed one after the other, starting at the generation
//! of the notebook file.
//!
//! The file starts with a header: `MAGIC`, the format version and the
//! generation, little-endian. Then come records: the length and CRC-32 of
//! the content, then the content, one step as CBOR. A crash while writing
//! leaves a broken last record; reading stops there.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use kritzel_core::{Change, Document, PageSize, Step, Transform, new_page_id};
use serde::{Deserialize, Serialize};

use crate::native::{
    self, FilePage, FileStroke, FileText, LoadError, image_from_file, image_to_file,
    page_from_file, page_to_file, stroke_from_file, stroke_to_file, text_from_file, text_to_file,
};

/// First bytes of every journal.
const MAGIC: &[u8; 16] = b"KRITZEL-JOURNAL\0";

/// The format version this code writes and the newest it reads.
const FORMAT_VERSION: u32 = 1;

/// Largest record that is read. A step holds at most a page, for example
/// a removed one; this keeps a broken length from filling the memory.
const MAX_RECORD_SIZE: u32 = 64 * 1024 * 1024;

/// The path of the journal that continues generation `generation` of the
/// notebook at `notebook`. Hidden, so the library does not list it.
pub fn journal_path(notebook: &Path, generation: u64) -> PathBuf {
    let name = notebook.file_name().unwrap_or_default().to_string_lossy();
    notebook.with_file_name(format!(".{name}.journal-{generation}"))
}

/// All journals of the notebook at `notebook`, with their generations.
pub fn journals(notebook: &Path) -> Vec<(u64, PathBuf)> {
    let name = notebook.file_name().unwrap_or_default().to_string_lossy();
    let prefix = format!(".{name}.journal-");
    let Some(dir) = notebook.parent() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let file_name = path.file_name()?.to_str()?;
            let generation = file_name.strip_prefix(&prefix)?.parse().ok()?;
            Some((generation, path))
        })
        .collect()
}

/// Removes the journals of the notebook at `notebook` that continue a
/// generation older than `generation`: a save of `generation` holds all
/// their steps. Failures are ignored; a journal left over is never
/// replayed, since it continues a generation older than the file.
pub fn remove_journals_before(notebook: &Path, generation: u64) {
    for (journal_generation, path) in journals(notebook) {
        if journal_generation < generation {
            let _ = fs::remove_file(path);
        }
    }
}

/// A journal open for appending steps.
#[derive(Debug)]
pub struct Journal {
    file: File,
}

impl Journal {
    /// Starts the journal that continues generation `generation` of the
    /// notebook at `notebook`, replacing one that is there.
    pub fn create(notebook: &Path, generation: u64) -> io::Result<Self> {
        let mut file = File::create(journal_path(notebook, generation))?;
        let mut header = Vec::with_capacity(28);
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        header.extend_from_slice(&generation.to_le_bytes());
        file.write_all(&header)?;
        Ok(Self { file })
    }

    /// Appends `steps`, each as one record.
    ///
    /// The data goes to the operating system at once, which keeps it when
    /// Kritzel crashes. It is not forced onto the disk, which would cost
    /// milliseconds per stroke; a power cut may lose the last seconds.
    pub fn append(&mut self, steps: &[Step]) -> io::Result<()> {
        let mut records = Vec::new();
        for step in steps {
            let mut content = Vec::new();
            ciborium::into_writer(&step_to_file(step), &mut content).map_err(io::Error::other)?;
            let length = u32::try_from(content.len())
                .ok()
                .filter(|length| *length <= MAX_RECORD_SIZE)
                .ok_or_else(|| io::Error::other("step too large for the journal"))?;
            records.extend_from_slice(&length.to_le_bytes());
            records.extend_from_slice(&crc32fast::hash(&content).to_le_bytes());
            records.extend_from_slice(&content);
        }
        // One write per call, so a crash leaves at most one broken record.
        self.file.write_all(&records)
    }
}

/// A notebook as opened: its file, plus whatever its journals added.
#[derive(Debug)]
pub struct Opened {
    pub document: Document,
    /// The generation the document is at now: the next save must use a
    /// larger one, and the next journal continues this one.
    pub generation: u64,
    /// How many steps came from journals, after a crash.
    pub replayed: usize,
    /// Why replaying stopped early, if it did, for the log. Steps up to
    /// there are in the document.
    pub problem: Option<String>,
}

/// Opens the notebook at `path` and replays its journals, see the module
/// documentation.
pub fn open(path: &Path) -> Result<Opened, LoadError> {
    let (mut document, mut generation) = native::load_with_generation(path)?;
    let mut replayed = 0;
    let mut problem = None;
    loop {
        let journal = journal_path(path, generation);
        if !journal.exists() {
            break;
        }
        match replay(&journal, generation, &mut document) {
            Ok(steps) => replayed += steps,
            Err((steps, reason)) => {
                replayed += steps;
                problem = Some(format!("{}: {reason}", journal.display()));
                // Later journals continue from the end of this one, which
                // was not reached.
                generation += 1;
                break;
            }
        }
        generation += 1;
    }
    // The journal last replayed continues `generation - 1`. Journals left
    // over from an older crash may continue later generations; the next
    // journal and save must come after them, or they would be replayed
    // the next time.
    if let Some(newest) = journals(path)
        .iter()
        .map(|(generation, _)| *generation)
        .max()
    {
        generation = generation.max(newest + 1);
    }
    Ok(Opened {
        document,
        generation,
        replayed,
        problem,
    })
}

/// Replays the journal at `path`, which must continue `generation`, on
/// `document`. Returns how many steps it replayed, and on error also why
/// it stopped. A broken last record is the normal result of a crash and
/// not an error.
fn replay(path: &Path, generation: u64, document: &mut Document) -> Result<usize, (usize, String)> {
    let mut reader = BufReader::new(File::open(path).map_err(|error| (0, error.to_string()))?);
    let mut header = [0; 28];
    reader
        .read_exact(&mut header)
        .map_err(|_| (0, "no header".to_owned()))?;
    let version = u32::from_le_bytes(header[16..20].try_into().expect("4 bytes"));
    let header_generation = u64::from_le_bytes(header[20..28].try_into().expect("8 bytes"));
    if &header[..16] != MAGIC || version > FORMAT_VERSION || header_generation != generation {
        return Err((0, "not a journal of this generation".to_owned()));
    }

    let mut steps = 0;
    loop {
        let mut prefix = [0; 8];
        if reader.read_exact(&mut prefix).is_err() {
            return Ok(steps);
        }
        let length = u32::from_le_bytes(prefix[..4].try_into().expect("4 bytes"));
        let checksum = u32::from_le_bytes(prefix[4..].try_into().expect("4 bytes"));
        if length > MAX_RECORD_SIZE {
            return Err((steps, "record too large".to_owned()));
        }
        let mut content = vec![0; length as usize];
        if reader.read_exact(&mut content).is_err() || crc32fast::hash(&content) != checksum {
            // Cut off by a crash while writing.
            return Ok(steps);
        }
        let step = ciborium::from_reader::<FileStep, _>(&content[..])
            .ok()
            .and_then(step_from_file)
            .ok_or((steps, "a step cannot be read".to_owned()))?;
        document
            .replay(step)
            .map_err(|_| (steps, "a step does not fit the notebook".to_owned()))?;
        steps += 1;
    }
}

// How steps are written. Like the notebook file, separate from the model in
// `kritzel-core`, so changing the model cannot change the format by
// accident.

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FileStep {
    AddPage {
        width: f32,
        height: f32,
        paper: native::FilePaper,
        endless: bool,
        /// Missing in journals from before page ids; those pages get a
        /// new id.
        #[serde(default)]
        id: u64,
    },
    InsertPage {
        index: u32,
        page: FilePage,
    },
    SetTags {
        page: u32,
        before: Vec<String>,
        after: Vec<String>,
    },
    RemovePage {
        index: u32,
        page: FilePage,
    },
    AddStroke {
        page: u32,
        stroke: FileStroke,
    },
    EditStroke {
        page: u32,
        index: u32,
        before: FileStroke,
        after: FileStroke,
    },
    MoveItems {
        page: u32,
        strokes: Vec<u32>,
        #[serde(default)]
        images: Vec<u32>,
        texts: Vec<u32>,
        dx: f32,
        dy: f32,
    },
    ScaleItems {
        page: u32,
        strokes: Vec<(u32, FileStroke)>,
        #[serde(default)]
        images: Vec<(u32, native::FileImage)>,
        texts: Vec<(u32, FileText)>,
        about: (f32, f32),
        scale: f32,
        offset: (f32, f32),
    },
    RemoveItems {
        page: u32,
        strokes: Vec<(u32, FileStroke)>,
        #[serde(default)]
        images: Vec<(u32, native::FileImage)>,
        texts: Vec<(u32, FileText)>,
    },
    AddImage {
        page: u32,
        image: native::FileImage,
    },
    EditImage {
        page: u32,
        index: u32,
        before: native::FileImage,
        after: native::FileImage,
    },
    RemoveImage {
        page: u32,
        index: u32,
        image: native::FileImage,
    },
    AddText {
        page: u32,
        text: FileText,
    },
    EditText {
        page: u32,
        index: u32,
        before: FileText,
        after: FileText,
    },
    RemoveText {
        page: u32,
        index: u32,
        text: FileText,
    },
    SetBookmark {
        page: u32,
        bookmarked: bool,
    },
    AddLayer {
        layer: native::FileLayer,
    },
    RemoveLayer {
        index: u32,
        layer: native::FileLayer,
    },
    SetLayer {
        index: u32,
        before: native::FileLayer,
        after: native::FileLayer,
    },
    SwapLayers {
        lower: u32,
    },
    Undo,
    Redo,
}

fn step_to_file(step: &Step) -> FileStep {
    let index = |index: &usize| *index as u32;
    let change = match step {
        Step::Undo => return FileStep::Undo,
        Step::Redo => return FileStep::Redo,
        Step::Change(change) => change,
    };
    match change {
        Change::AddPage {
            size,
            paper,
            endless,
            id,
        } => FileStep::AddPage {
            width: size.width,
            height: size.height,
            paper: native::paper_to_file(*paper),
            endless: *endless,
            id: *id,
        },
        Change::InsertPage { index: at, page } => FileStep::InsertPage {
            index: index(at),
            page: page_to_file(page),
        },
        Change::SetTags {
            page,
            before,
            after,
        } => FileStep::SetTags {
            page: index(page),
            before: before.clone(),
            after: after.clone(),
        },
        Change::RemovePage { index: at, page } => FileStep::RemovePage {
            index: index(at),
            page: page_to_file(page),
        },
        Change::AddStroke { page, stroke } => FileStep::AddStroke {
            page: index(page),
            stroke: stroke_to_file(stroke),
        },
        Change::EditStroke {
            page,
            index: at,
            before,
            after,
        } => FileStep::EditStroke {
            page: index(page),
            index: index(at),
            before: stroke_to_file(before),
            after: stroke_to_file(after),
        },
        Change::MoveItems {
            page,
            strokes,
            images,
            texts,
            dx,
            dy,
        } => FileStep::MoveItems {
            page: index(page),
            strokes: strokes.iter().map(index).collect(),
            images: images.iter().map(index).collect(),
            texts: texts.iter().map(index).collect(),
            dx: *dx,
            dy: *dy,
        },
        Change::ScaleItems {
            page,
            strokes,
            images,
            texts,
            transform,
        } => FileStep::ScaleItems {
            page: index(page),
            strokes: strokes
                .iter()
                .map(|(at, stroke)| (index(at), stroke_to_file(stroke)))
                .collect(),
            images: images
                .iter()
                .map(|(at, image)| (index(at), image_to_file(image)))
                .collect(),
            texts: texts
                .iter()
                .map(|(at, text)| (index(at), text_to_file(text)))
                .collect(),
            about: transform.about,
            scale: transform.scale,
            offset: transform.offset,
        },
        Change::RemoveItems {
            page,
            strokes,
            images,
            texts,
        } => FileStep::RemoveItems {
            page: index(page),
            strokes: strokes
                .iter()
                .map(|(at, stroke)| (index(at), stroke_to_file(stroke)))
                .collect(),
            images: images
                .iter()
                .map(|(at, image)| (index(at), image_to_file(image)))
                .collect(),
            texts: texts
                .iter()
                .map(|(at, text)| (index(at), text_to_file(text)))
                .collect(),
        },
        Change::AddImage { page, image } => FileStep::AddImage {
            page: index(page),
            image: image_to_file(image),
        },
        Change::EditImage {
            page,
            index: at,
            before,
            after,
        } => FileStep::EditImage {
            page: index(page),
            index: index(at),
            before: image_to_file(before),
            after: image_to_file(after),
        },
        Change::RemoveImage {
            page,
            index: at,
            image,
        } => FileStep::RemoveImage {
            page: index(page),
            index: index(at),
            image: image_to_file(image),
        },
        Change::AddText { page, text } => FileStep::AddText {
            page: index(page),
            text: text_to_file(text),
        },
        Change::EditText {
            page,
            index: at,
            before,
            after,
        } => FileStep::EditText {
            page: index(page),
            index: index(at),
            before: text_to_file(before),
            after: text_to_file(after),
        },
        Change::RemoveText {
            page,
            index: at,
            text,
        } => FileStep::RemoveText {
            page: index(page),
            index: index(at),
            text: text_to_file(text),
        },
        Change::SetBookmark { page, bookmarked } => FileStep::SetBookmark {
            page: index(page),
            bookmarked: *bookmarked,
        },
        Change::AddLayer { layer } => FileStep::AddLayer {
            layer: native::layer_to_file(layer),
        },
        Change::RemoveLayer { index: at, layer } => FileStep::RemoveLayer {
            index: index(at),
            layer: native::layer_to_file(layer),
        },
        Change::SetLayer {
            index: at,
            before,
            after,
        } => FileStep::SetLayer {
            index: index(at),
            before: native::layer_to_file(before),
            after: native::layer_to_file(after),
        },
        Change::SwapLayers { lower } => FileStep::SwapLayers {
            lower: index(lower),
        },
    }
}

/// The step, or `None` if a value in it is invalid. Whether it fits the
/// document is checked when it is replayed.
fn step_from_file(file: FileStep) -> Option<Step> {
    let index = |index: u32| index as usize;
    let change = match file {
        FileStep::Undo => return Some(Step::Undo),
        FileStep::Redo => return Some(Step::Redo),
        FileStep::AddPage {
            width,
            height,
            paper,
            endless,
            id,
        } => {
            let size = PageSize { width, height };
            if !size.is_valid() {
                return None;
            }
            Change::AddPage {
                size,
                paper: native::paper_from_file(paper),
                endless,
                id: if id == 0 { new_page_id() } else { id },
            }
        }
        FileStep::InsertPage { index: at, page } => Change::InsertPage {
            index: index(at),
            page: page_from_file(page)?,
        },
        FileStep::SetTags {
            page,
            before,
            after,
        } => Change::SetTags {
            page: index(page),
            before,
            after,
        },
        FileStep::RemovePage { index: at, page } => Change::RemovePage {
            index: index(at),
            page: page_from_file(page)?,
        },
        FileStep::AddStroke { page, stroke } => Change::AddStroke {
            page: index(page),
            stroke: stroke_from_file(stroke)?,
        },
        FileStep::EditStroke {
            page,
            index: at,
            before,
            after,
        } => Change::EditStroke {
            page: index(page),
            index: index(at),
            before: stroke_from_file(before)?,
            after: stroke_from_file(after)?,
        },
        FileStep::MoveItems {
            page,
            strokes,
            images,
            texts,
            dx,
            dy,
        } => Change::MoveItems {
            page: index(page),
            strokes: strokes.into_iter().map(index).collect(),
            images: images.into_iter().map(index).collect(),
            texts: texts.into_iter().map(index).collect(),
            dx,
            dy,
        },
        FileStep::ScaleItems {
            page,
            strokes,
            images,
            texts,
            about,
            scale,
            offset,
        } => Change::ScaleItems {
            page: index(page),
            strokes: strokes
                .into_iter()
                .map(|(at, stroke)| Some((index(at), stroke_from_file(stroke)?)))
                .collect::<Option<_>>()?,
            images: images
                .into_iter()
                .map(|(at, image)| Some((index(at), image_from_file(image)?)))
                .collect::<Option<_>>()?,
            texts: texts
                .into_iter()
                .map(|(at, text)| Some((index(at), text_from_file(text)?)))
                .collect::<Option<_>>()?,
            transform: Transform {
                about,
                scale,
                offset,
            },
        },
        FileStep::RemoveItems {
            page,
            strokes,
            images,
            texts,
        } => Change::RemoveItems {
            page: index(page),
            strokes: strokes
                .into_iter()
                .map(|(at, stroke)| Some((index(at), stroke_from_file(stroke)?)))
                .collect::<Option<_>>()?,
            images: images
                .into_iter()
                .map(|(at, image)| Some((index(at), image_from_file(image)?)))
                .collect::<Option<_>>()?,
            texts: texts
                .into_iter()
                .map(|(at, text)| Some((index(at), text_from_file(text)?)))
                .collect::<Option<_>>()?,
        },
        FileStep::AddImage { page, image } => Change::AddImage {
            page: index(page),
            image: image_from_file(image)?,
        },
        FileStep::EditImage {
            page,
            index: at,
            before,
            after,
        } => Change::EditImage {
            page: index(page),
            index: index(at),
            before: image_from_file(before)?,
            after: image_from_file(after)?,
        },
        FileStep::RemoveImage {
            page,
            index: at,
            image,
        } => Change::RemoveImage {
            page: index(page),
            index: index(at),
            image: image_from_file(image)?,
        },
        FileStep::AddText { page, text } => Change::AddText {
            page: index(page),
            text: text_from_file(text)?,
        },
        FileStep::EditText {
            page,
            index: at,
            before,
            after,
        } => Change::EditText {
            page: index(page),
            index: index(at),
            before: text_from_file(before)?,
            after: text_from_file(after)?,
        },
        FileStep::RemoveText {
            page,
            index: at,
            text,
        } => Change::RemoveText {
            page: index(page),
            index: index(at),
            text: text_from_file(text)?,
        },
        FileStep::SetBookmark { page, bookmarked } => Change::SetBookmark {
            page: index(page),
            bookmarked,
        },
        FileStep::AddLayer { layer } => Change::AddLayer {
            layer: native::layer_from_file(layer)?,
        },
        FileStep::RemoveLayer { index: at, layer } => Change::RemoveLayer {
            index: index(at),
            layer: native::layer_from_file(layer)?,
        },
        FileStep::SetLayer {
            index: at,
            before,
            after,
        } => Change::SetLayer {
            index: index(at),
            before: native::layer_from_file(before)?,
            after: native::layer_from_file(after)?,
        },
        FileStep::SwapLayers { lower } => Change::SwapLayers {
            lower: index(lower),
        },
    };
    Some(Step::Change(change))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use kritzel_core::{Color, Paper, Shape, ShapeKind, Stroke, StrokePoint, TextBox};

    fn stroke(y: f32) -> Stroke {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for x in [10.0, 20.0] {
            stroke.push(StrokePoint {
                x,
                y,
                pressure: 0.5,
                time_ms: 0,
                tilt: None,
            });
        }
        stroke
    }

    /// A saved notebook and a document with every kind of step after it,
    /// recorded.
    fn notebook_with_steps(dir: &TestDir) -> (PathBuf, Document, Vec<Step>) {
        let path = dir.0.join("notes.kritzel");
        let mut document = Document::with_paper(PageSize::A4, Paper::Lined);
        native::save(&document, 3, None, &path).unwrap();
        document.record_steps();
        document.add_stroke(0, stroke(100.0));
        document.add_stroke(0, stroke(200.0));
        document.move_items(0, &[1], &[], &[], 5.0, 0.0);
        let mut shape = stroke(300.0);
        shape.shape = Some(Shape {
            kind: ShapeKind::Arrow,
            from: (10.0, 300.0),
            to: (20.0, 300.0),
        });
        document.add_stroke(0, shape.clone());
        shape.shape = Some(Shape {
            to: (40.0, 300.0),
            ..shape.shape.unwrap()
        });
        document.set_stroke(0, 2, shape);
        document.undo();
        document.redo();
        document.remove_items(0, &[0], &[], &[]);
        document.undo();
        document.redo();
        document.undo();
        let text = TextBox {
            x: 1.0,
            y: 2.0,
            width: 100.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: "# Hi".to_owned(),
            layer: 0,
        };
        let index = document.add_text(0, text.clone());
        document.set_text(
            0,
            index,
            TextBox {
                markdown: "# Hello".to_owned(),
                ..text.clone()
            },
        );
        document.set_tags(0, ["journal"]);
        document.add_page();
        let template = document.pages()[0].clone();
        document.insert_page_from(1, &template);
        document.move_items(0, &[0], &[], &[index], 0.0, 3.0);
        document.scale_items(
            0,
            &[0],
            &[],
            &[index],
            Transform {
                about: (0.0, 0.0),
                scale: 1.5,
                offset: (0.0, 0.0),
            },
        );
        document.remove_items(0, &[1], &[], &[index]);
        document.undo();
        document.add_page();
        document.add_page();
        document.remove_page(1);
        document.remove_text(0, 0);
        document.set_bookmark(0, true);
        let layer = document.add_layer().unwrap();
        document.set_layer(
            layer,
            kritzel_core::Layer {
                name: Some("Top".to_owned()),
                visible: false,
            },
        );
        let steps = document.take_steps();
        (path, document, steps)
    }

    #[test]
    fn journal_brings_back_changes_and_history() {
        let dir = TestDir::new("journal-replay");
        let (path, mut document, steps) = notebook_with_steps(&dir);
        let mut journal = Journal::create(&path, 3).unwrap();
        // In two calls, as the app appends after each change.
        journal.append(&steps[..4]).unwrap();
        journal.append(&steps[4..]).unwrap();
        drop(journal);

        let mut opened = open(&path).unwrap();
        assert_eq!(opened.replayed, steps.len());
        assert_eq!(opened.problem, None);
        assert_eq!(opened.generation, 4);
        assert_eq!(opened.document.pages(), document.pages());
        assert_eq!(opened.document.undo(), document.undo());
        assert_eq!(opened.document.pages(), document.pages());
    }

    #[test]
    fn journals_of_several_generations_are_replayed_in_order() {
        let dir = TestDir::new("journal-chain");
        let path = dir.0.join("notes.kritzel");
        let mut document = Document::new(PageSize::A4);
        native::save(&document, 0, None, &path).unwrap();
        document.record_steps();
        for generation in 0..3 {
            document.add_stroke(0, stroke(10.0 * generation as f32));
            Journal::create(&path, generation)
                .unwrap()
                .append(&document.take_steps())
                .unwrap();
        }
        let opened = open(&path).unwrap();
        assert_eq!(opened.replayed, 3);
        assert_eq!(opened.generation, 3);
        assert_eq!(opened.document.pages(), document.pages());
    }

    #[test]
    fn old_journals_are_ignored_and_removed() {
        let dir = TestDir::new("journal-old");
        let path = dir.0.join("notes.kritzel");
        let mut document = Document::new(PageSize::A4);
        document.record_steps();
        document.add_stroke(0, stroke(10.0));
        let mut journal = Journal::create(&path, 4).unwrap();
        journal.append(&document.take_steps()).unwrap();
        native::save(&document, 5, None, &path).unwrap();

        let opened = open(&path).unwrap();
        assert_eq!(opened.replayed, 0);
        assert_eq!(opened.generation, 5);
        remove_journals_before(&path, 5);
        assert!(journals(&path).is_empty());
    }

    #[test]
    fn a_record_cut_off_by_a_crash_is_skipped() {
        let dir = TestDir::new("journal-cut");
        let (path, _, steps) = notebook_with_steps(&dir);
        Journal::create(&path, 3).unwrap().append(&steps).unwrap();
        let journal = journal_path(&path, 3);
        let bytes = fs::read(&journal).unwrap();
        fs::write(&journal, &bytes[..bytes.len() - 3]).unwrap();

        let opened = open(&path).unwrap();
        assert_eq!(opened.replayed, steps.len() - 1);
        assert_eq!(opened.problem, None);
    }

    #[test]
    fn damaged_journals_never_crash() {
        let dir = TestDir::new("journal-damaged");
        let (path, _, steps) = notebook_with_steps(&dir);
        Journal::create(&path, 3).unwrap().append(&steps).unwrap();
        let journal = journal_path(&path, 3);
        let bytes = fs::read(&journal).unwrap();
        let mut seed: u64 = 0x6a6f_7572;
        for _ in 0..2_000 {
            let mut damaged = bytes.clone();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let index = seed as usize % damaged.len();
                damaged[index] = (seed >> 32) as u8;
            }
            fs::write(&journal, &damaged).unwrap();
            let opened = open(&path).unwrap();
            assert!(opened.replayed <= steps.len());
        }
    }
}
