//! A temporary folder for tests that touch the file system.

use std::fs;
use std::path::PathBuf;

/// A fresh, empty folder for one test, removed when dropped.
pub struct TestDir(pub PathBuf);

impl TestDir {
    pub fn new(test_name: &str) -> Self {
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
