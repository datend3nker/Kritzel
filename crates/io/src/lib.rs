//! Files on disk: the library folder and, later, the file formats.
//!
//! The library is a plain folder; every subfolder is a folder in the
//! library and every notebook one file (ADR 0007,
//! `docs/decisions/0007-library-as-folders-and-files.md`). Notebook files
//! are not listed yet, because the native format is still to be decided
//! (roadmap E4).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A folder inside the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// The folder name as shown to the user.
    pub name: String,
    pub path: PathBuf,
}

/// Lists the folders directly inside `dir`, sorted by name.
///
/// Hidden folders (name starting with a dot) and files are left out:
/// Kritzel ignores what it does not recognize and never changes it.
pub fn list_folders(dir: &Path) -> io::Result<Vec<Folder>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // Follows symbolic links, so a linked folder shows up like any
        // other folder.
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        folders.push(Folder {
            name,
            path: entry.path(),
        });
    }
    // Lowercase, so "math" and "Music" sort as people expect. Proper
    // locale-aware sorting can come later if needed.
    folders.sort_by_key(|folder| folder.name.to_lowercase());
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test, removed when dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(test_name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kritzel-io-{}-{test_name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(folders: &[Folder]) -> Vec<&str> {
        folders.iter().map(|folder| folder.name.as_str()).collect()
    }

    #[test]
    fn lists_folders_sorted_by_name_ignoring_case() {
        let dir = TestDir::new("sorted");
        for name in ["Music", "math", "Art"] {
            fs::create_dir(dir.0.join(name)).unwrap();
        }
        let folders = list_folders(&dir.0).unwrap();
        assert_eq!(names(&folders), ["Art", "math", "Music"]);
        assert_eq!(folders[0].path, dir.0.join("Art"));
    }

    #[test]
    fn leaves_out_files_and_hidden_folders() {
        let dir = TestDir::new("filtered");
        fs::create_dir(dir.0.join("Notes")).unwrap();
        fs::create_dir(dir.0.join(".cache")).unwrap();
        fs::write(dir.0.join("todo.txt"), "").unwrap();
        let folders = list_folders(&dir.0).unwrap();
        assert_eq!(names(&folders), ["Notes"]);
    }

    #[test]
    fn missing_folder_is_an_error() {
        let dir = TestDir::new("missing");
        let error = list_folders(&dir.0.join("gone")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
