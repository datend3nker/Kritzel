//! Files on disk: the library folder and the native file format.
//!
//! The library is a plain folder; every subfolder is a folder in the
//! library and every notebook one file (ADR 0007,
//! `docs/decisions/0007-library-as-folders-and-files.md`).

pub mod native;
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

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_dir::TestDir;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.name.as_str()).collect()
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
}
