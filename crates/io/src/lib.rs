//! Files on disk: the library folder and the native file format.
//!
//! The library is a plain folder; every subfolder is a folder in the
//! library and every notebook one file (ADR 0007,
//! `docs/decisions/0007-library-as-folders-and-files.md`).

pub mod journal;
pub mod native;
pub mod rnote;
#[cfg(test)]
mod test_dir;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A folder or notebook inside the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name as shown to the user: the folder name, or the notebook's
    /// file name without extension.
    pub name: String,
    pub path: PathBuf,
}

/// What a library folder contains.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FolderContent {
    pub folders: Vec<Entry>,
    pub notebooks: Vec<Entry>,
}

/// Lists the folders and notebooks directly inside `dir`, each sorted by
/// name.
///
/// Hidden entries (name starting with a dot) and other files are left out:
/// Kritzel ignores what it does not recognize and never changes it.
pub fn list_folder(dir: &Path) -> io::Result<FolderContent> {
    let mut content = FolderContent::default();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(file_name) = path.file_name().map(|name| name.to_string_lossy()) else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        // `is_dir` follows symbolic links, so a linked folder shows up like
        // any other folder.
        if path.is_dir() {
            content.folders.push(Entry {
                name: file_name.into_owned(),
                path,
            });
        } else if path
            .extension()
            .is_some_and(|extension| extension == native::EXTENSION)
        {
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            content.notebooks.push(Entry { name, path });
        }
    }
    // Lowercase, so "math" and "Music" sort as people expect. Proper
    // locale-aware sorting can come later if needed.
    content
        .folders
        .sort_by_key(|entry| entry.name.to_lowercase());
    content
        .notebooks
        .sort_by_key(|entry| entry.name.to_lowercase());
    Ok(content)
}

/// How deep `index_pages` follows folders, so a loop of links cannot keep
/// it busy.
const MAX_DEPTH: usize = 16;

/// Every notebook in `dir` and the folders below it, with its pages' ids and
/// tags in order. Notebooks that cannot be read are left out. This opens
/// each notebook's page list, which is quick for notebooks saved by this
/// version and slow for older ones; call it off the user interface.
pub fn index_pages(dir: &Path) -> Vec<(PathBuf, Vec<native::PageEntry>)> {
    let mut found = Vec::new();
    index_folder(dir, 0, &mut found);
    found
}

fn index_folder(dir: &Path, depth: usize, found: &mut Vec<(PathBuf, Vec<native::PageEntry>)>) {
    let Ok(content) = list_folder(dir) else {
        return;
    };
    for notebook in content.notebooks {
        if let Some(entries) = native::page_entries(&notebook.path) {
            found.push((notebook.path, entries));
        }
    }
    if depth < MAX_DEPTH {
        for folder in content.folders {
            index_folder(&folder.path, depth + 1, found);
        }
    }
}

/// A path for a new notebook called `name` in `dir` that does not exist
/// yet: `name.kritzel`, or `name 2.kritzel`, `name 3.kritzel` and so on.
pub fn new_notebook_path(dir: &Path, name: &str) -> PathBuf {
    (1..)
        .map(|number| {
            let file_name = match number {
                1 => format!("{name}.{}", native::EXTENSION),
                _ => format!("{name} {number}.{}", native::EXTENSION),
            };
            dir.join(file_name)
        })
        .find(|path| !path.exists())
        .expect("the numbers do not run out")
}

/// The notebook named `name` in `dir` or a folder below it, ignoring case;
/// the one nearest to `dir` if there are several. For links between notes.
///
/// Each folder is searched once, even if symbolic links lead to it again,
/// so a link to a folder above cannot make the search go on forever.
pub fn find_notebook(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.to_lowercase();
    let mut folders = std::collections::VecDeque::from([dir.to_path_buf()]);
    let mut searched = std::collections::HashSet::new();
    while let Some(folder) = folders.pop_front() {
        let Ok(real) = fs::canonicalize(&folder) else {
            continue;
        };
        if !searched.insert(real) {
            continue;
        }
        let Ok(content) = list_folder(&folder) else {
            continue;
        };
        if let Some(notebook) = content
            .notebooks
            .into_iter()
            .find(|notebook| notebook.name.to_lowercase() == name)
        {
            return Some(notebook.path);
        }
        folders.extend(content.folders.into_iter().map(|folder| folder.path));
    }
    None
}

/// Copies the notebook at `path` into the same folder as a notebook named
/// `name`, or `name 2` and so on if that exists, and returns its path.
/// Its journals come along, so the copy holds the changes not yet saved
/// after a crash, as the original does when opened.
pub fn duplicate_notebook(path: &Path, name: &str) -> io::Result<PathBuf> {
    check_name(name)?;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let target = new_notebook_path(dir, name);
    fs::copy(path, &target)?;
    for (generation, journal) in journal::journals(path) {
        if let Err(error) = fs::copy(journal, journal::journal_path(&target, generation)) {
            // A copy without its journals would lack changes silently.
            for (_, copied) in journal::journals(&target) {
                let _ = fs::remove_file(copied);
            }
            let _ = fs::remove_file(&target);
            return Err(error);
        }
    }
    Ok(target)
}

/// Creates a folder called `name` in `dir`, or `name 2`, `name 3` and so on
/// if that exists, and returns its path.
pub fn create_folder(dir: &Path, name: &str) -> io::Result<PathBuf> {
    check_name(name)?;
    fs::create_dir_all(dir)?;
    for number in 1.. {
        let path = match number {
            1 => dir.join(name),
            _ => dir.join(format!("{name} {number}")),
        };
        match fs::create_dir(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result.map(|()| path),
        }
    }
    unreachable!("the numbers do not run out")
}

/// Renames the folder or notebook at `path` to `new_name`, as shown to the
/// user: a notebook keeps its extension. Returns the new path.
///
/// Fails with `AlreadyExists` instead of replacing something, and with
/// `InvalidInput` for names that cannot be a file name.
pub fn rename(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    check_name(new_name)?;
    let file_name = if path.is_dir() {
        new_name.to_owned()
    } else {
        format!("{new_name}.{}", native::EXTENSION)
    };
    let target = path.with_file_name(file_name);
    move_without_replacing(path, &target)?;
    move_journals(path, &target);
    Ok(target)
}

/// Moves the folder or notebook at `path` into the folder `dir`. Returns
/// the new path. Fails with `AlreadyExists` if `dir` has an entry of the
/// same name, and with `InvalidInput` when moving a folder into itself.
pub fn move_into(path: &Path, dir: &Path) -> io::Result<PathBuf> {
    if dir.starts_with(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a folder cannot be moved into itself",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let target = dir.join(name);
    move_without_replacing(path, &target)?;
    move_journals(path, &target);
    Ok(target)
}

/// Moves the journals of a notebook from `from` to `to` along with it, so
/// changes not yet saved after a crash stay with the notebook. Best
/// effort: the notebook itself has moved already.
fn move_journals(from: &Path, to: &Path) {
    for (generation, journal) in journal::journals(from) {
        let _ = fs::rename(journal, journal::journal_path(to, generation));
    }
}

/// Renames `from` to `to`, but never over an existing file or folder.
///
/// There is a short moment between the check and the rename in which
/// another program could create `to`; the rename would then replace it.
/// Avoiding that needs `renameat2`, which is Linux-only.
fn move_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    if from == to {
        return Ok(());
    }
    // On a file system that ignores case, as on Windows, `to` exists when
    // only the case of the name changes; it is then `from` itself.
    if to.exists() && !is_same_file(from, to) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists", to.display()),
        ));
    }
    fs::rename(from, to)
}

/// Characters Windows does not allow in file names. They are refused on
/// every system, so a library can move between Linux and Windows.
const FORBIDDEN_CHARACTERS: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Names Windows reserves for devices, with or without an extension and in
/// any case: `con.kritzel` is the console, not a notebook.
const RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Whether `a` and `b` name the same file or folder.
fn is_same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Whether `name` can be used as the name of a folder or notebook on Linux
/// and Windows alike: not empty, not hidden, without path separators or
/// other characters Windows forbids, not a reserved device name and not
/// ending in a dot or space, which Windows drops.
pub fn is_valid_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    !name.trim().is_empty()
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.contains(FORBIDDEN_CHARACTERS)
        && !name.contains(char::is_control)
        && !RESERVED_NAMES
            .iter()
            .any(|reserved| stem.trim_end().eq_ignore_ascii_case(reserved))
}

/// Fails with `InvalidInput` unless `is_valid_name(name)`.
fn check_name(name: &str) -> io::Result<()> {
    if is_valid_name(name) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a valid name",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_dir::TestDir;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn notebooks_are_found_by_name_in_subfolders() {
        let dir = TestDir::new("find");
        let course = dir.0.join("Uni").join("Math");
        fs::create_dir_all(&course).unwrap();
        fs::write(course.join("Linear Algebra.kritzel"), b"").unwrap();
        assert_eq!(
            find_notebook(&dir.0, "linear algebra"),
            Some(course.join("Linear Algebra.kritzel"))
        );
        assert_eq!(find_notebook(&dir.0, "Missing"), None);
    }

    #[test]
    fn pages_are_indexed_across_folders() {
        use kritzel_core::{Document, PageSize};

        let dir = TestDir::new("index-pages");
        let course = dir.0.join("Uni");
        fs::create_dir_all(&course).unwrap();
        let mut document = Document::new(PageSize::A4);
        document.set_tags(0, ["exam"]);
        native::save(&document, 0, None, &course.join("Math.kritzel")).unwrap();
        // Not a notebook: left out without a fuss.
        fs::write(dir.0.join("Broken.kritzel"), b"nope").unwrap();

        let found = index_pages(&dir.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, course.join("Math.kritzel"));
        assert_eq!(found[0].1[0].tags, ["exam"]);
        assert_eq!(found[0].1[0].id, document.pages()[0].id);
    }

    #[test]
    fn duplicates_get_a_free_name() {
        let dir = TestDir::new("duplicate");
        let path = dir.0.join("Notes.kritzel");
        fs::write(&path, b"notebook").unwrap();
        let first = duplicate_notebook(&path, "Notes (Copy)").unwrap();
        let second = duplicate_notebook(&path, "Notes (Copy)").unwrap();
        assert_eq!(first, dir.0.join("Notes (Copy).kritzel"));
        assert_eq!(second, dir.0.join("Notes (Copy) 2.kritzel"));
        assert_eq!(fs::read(second).unwrap(), b"notebook");
    }

    // Creating symbolic links on Windows needs extra rights.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_above_does_not_trap_the_search() {
        let dir = TestDir::new("find-loop");
        let course = dir.0.join("Uni");
        fs::create_dir_all(&course).unwrap();
        std::os::unix::fs::symlink("..", course.join("back")).unwrap();
        assert_eq!(find_notebook(&dir.0, "Missing"), None);
    }

    #[test]
    fn duplicating_a_notebook_copies_its_journals() {
        let dir = TestDir::new("duplicate-journals");
        let path = dir.0.join("Notes.kritzel");
        fs::write(&path, b"notebook").unwrap();
        journal::Journal::create(&path, 4).unwrap();
        let copy = duplicate_notebook(&path, "Copy").unwrap();
        assert!(journal::journal_path(&copy, 4).exists());
        assert!(journal::journal_path(&path, 4).exists());
    }

    #[test]
    fn renaming_a_notebook_takes_its_journals_along() {
        let dir = TestDir::new("rename-journals");
        let path = dir.0.join("Old.kritzel");
        fs::write(&path, b"notebook").unwrap();
        journal::Journal::create(&path, 2).unwrap();
        let renamed = rename(&path, "New").unwrap();
        assert!(journal::journal_path(&renamed, 2).exists());
        assert!(journal::journals(&path).is_empty());
    }

    #[test]
    fn lists_folders_sorted_by_name_ignoring_case() {
        let dir = TestDir::new("sorted");
        for name in ["Music", "math", "Art"] {
            fs::create_dir(dir.0.join(name)).unwrap();
        }
        let content = list_folder(&dir.0).unwrap();
        assert_eq!(names(&content.folders), ["Art", "math", "Music"]);
        assert_eq!(content.folders[0].path, dir.0.join("Art"));
    }

    #[test]
    fn lists_notebooks_by_name_without_extension() {
        let dir = TestDir::new("notebooks");
        fs::write(dir.0.join("Physics.kritzel"), "").unwrap();
        fs::write(dir.0.join("algebra.kritzel"), "").unwrap();
        let content = list_folder(&dir.0).unwrap();
        assert_eq!(names(&content.notebooks), ["algebra", "Physics"]);
        assert_eq!(content.notebooks[1].path, dir.0.join("Physics.kritzel"));
    }

    #[test]
    fn leaves_out_other_files_and_hidden_entries() {
        let dir = TestDir::new("filtered");
        fs::create_dir(dir.0.join("Notes")).unwrap();
        fs::create_dir(dir.0.join(".cache")).unwrap();
        fs::write(dir.0.join("todo.txt"), "").unwrap();
        // A notebook being saved right now.
        fs::write(dir.0.join(".Notes.kritzel.saving"), "").unwrap();
        let content = list_folder(&dir.0).unwrap();
        assert_eq!(names(&content.folders), ["Notes"]);
        assert!(content.notebooks.is_empty());
    }

    #[test]
    fn missing_folder_is_an_error() {
        let dir = TestDir::new("missing");
        let error = list_folder(&dir.0.join("gone")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn new_notebook_paths_do_not_overwrite() {
        let dir = TestDir::new("new-path");
        assert_eq!(
            new_notebook_path(&dir.0, "Notes"),
            dir.0.join("Notes.kritzel")
        );
        fs::write(dir.0.join("Notes.kritzel"), "").unwrap();
        assert_eq!(
            new_notebook_path(&dir.0, "Notes"),
            dir.0.join("Notes 2.kritzel")
        );
    }

    #[test]
    fn new_folders_get_free_names() {
        let dir = TestDir::new("create-folder");
        assert_eq!(create_folder(&dir.0, "Math").unwrap(), dir.0.join("Math"));
        assert_eq!(create_folder(&dir.0, "Math").unwrap(), dir.0.join("Math 2"));
    }

    #[test]
    fn renaming_a_notebook_keeps_the_extension() {
        let dir = TestDir::new("rename");
        let path = dir.0.join("Old.kritzel");
        fs::write(&path, "").unwrap();
        let renamed = rename(&path, "New").unwrap();
        assert_eq!(renamed, dir.0.join("New.kritzel"));
        assert!(renamed.exists() && !path.exists());
    }

    #[test]
    fn renaming_never_replaces() {
        let dir = TestDir::new("rename-taken");
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        let error = rename(&dir.0.join("A"), "B").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn invalid_names_are_refused() {
        let dir = TestDir::new("rename-invalid");
        fs::create_dir(dir.0.join("A")).unwrap();
        for name in [
            "", "  ", ".hidden", "a/b", "a\\b", "..\\up", "C:x", "a?b", "a*b", "a|b", "a\"b",
            "a<b", "a>b", "a\tb", "ends.", "ends ", "CON", "con", "Nul.txt", "lpt1",
        ] {
            let error = rename(&dir.0.join("A"), name).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
        }
    }

    #[test]
    fn names_close_to_reserved_ones_are_allowed() {
        for name in [
            "Console",
            "Conference notes",
            "COM10",
            "Math - Analysis 1",
            "v1.2",
        ] {
            assert!(is_valid_name(name), "{name:?}");
        }
    }

    #[test]
    fn move_into_a_folder() {
        let dir = TestDir::new("move");
        fs::create_dir(dir.0.join("Target")).unwrap();
        fs::write(dir.0.join("Notes.kritzel"), "").unwrap();
        let moved = move_into(&dir.0.join("Notes.kritzel"), &dir.0.join("Target")).unwrap();
        assert_eq!(moved, dir.0.join("Target/Notes.kritzel"));
        assert!(moved.exists());
    }

    #[test]
    fn a_folder_cannot_move_into_itself() {
        let dir = TestDir::new("move-into-self");
        fs::create_dir_all(dir.0.join("A/B")).unwrap();
        let error = move_into(&dir.0.join("A"), &dir.0.join("A/B")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
