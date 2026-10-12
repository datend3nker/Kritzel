//! Compiles the translations in `po/` so that `cargo run` shows them without
//! any manual step.
//!
//! Every `po/<language>.po` becomes
//! `<out dir>/locale/<language>/LC_MESSAGES/kritzel.mo`. A broken `.po` file
//! fails the build, so it is noticed before anyone runs the app.
//!
//! The app looks for translations in `KRITZEL_LOCALEDIR`. If that is not set
//! while building, it points to the files compiled here. Packages set it to
//! the directory they install the `.mo` files into.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let po_dir = manifest_dir.join("../../po");
    let locale_dir = PathBuf::from(env::var("OUT_DIR").unwrap()).join("locale");

    // Cargo also notices added and removed files inside a watched directory.
    println!("cargo::rerun-if-changed={}", po_dir.display());
    println!("cargo::rerun-if-env-changed=KRITZEL_LOCALEDIR");

    for po_file in po_files(&po_dir) {
        let language = po_file.file_stem().unwrap().to_str().unwrap();
        let target_dir = locale_dir.join(language).join("LC_MESSAGES");
        fs::create_dir_all(&target_dir).unwrap();
        compile(&po_file, &target_dir.join("kritzel.mo"));
    }

    if env::var_os("KRITZEL_LOCALEDIR").is_none() {
        println!(
            "cargo::rustc-env=KRITZEL_LOCALEDIR={}",
            locale_dir.display()
        );
    }
}

/// All `.po` files in `po_dir`, sorted so the build output is stable.
fn po_files(po_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(po_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "po"))
        .collect();
    files.sort();
    files
}

fn compile(po_file: &Path, mo_file: &Path) {
    let status = Command::new("msgfmt")
        .arg("--check")
        .arg("--output-file")
        .arg(mo_file)
        .arg(po_file)
        .status()
        .unwrap_or_else(|error| {
            panic!("could not run msgfmt (install gettext, see docs/development.md): {error}")
        });
    assert!(
        status.success(),
        "msgfmt rejected {}, see the messages above",
        po_file.display()
    );
}
