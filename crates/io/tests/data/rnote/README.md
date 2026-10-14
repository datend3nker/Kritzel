# Rnote test files

Test files for the Rnote import (`src/rnote.rs`), one per format version.

- `v0-5-5.rnote`, `v0-5-13.rnote`, `v0-6-0.rnote`, `v0-9-0.rnote`: cut down
  from `misc/file-tests` in the [Rnote repository](https://github.com/flxzt/rnote)
  at tag `v0.14.2`. They keep the first four pen strokes, all shapes, text
  and highlighter strokes, and drop images. Copyright the Rnote
  contributors, licensed under GPL-3.0-or-later.
- `v0-14-2.rnote`: made for Kritzel from a file created with
  `rnote-cli create` of Rnote 0.14.2, with one stroke of every kind Kritzel
  reads, an image and a second page.

All files open in Rnote 0.14.2 (`rnote-cli test`).
