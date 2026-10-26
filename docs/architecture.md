# Architecture

This document describes the structure of Kritzel. Crates are created once
there is code for them; until then the list below is a plan, not a
commitment. Existing crates are marked in the table.

## Ground rules

1. **Only the frontend is platform-specific.** Only `app-gtk` depends on GTK,
   Cairo, Pango or other platform libraries. Everything else, including
   rendering, is portable and testable without a UI, so another platform
   only needs a new frontend. See
   [ADR 0006](decisions/0006-platforms-and-portable-rendering.md).
2. **Dependencies point inward.** `core` depends on no other workspace crate.
   Domain crates depend on `core`; `app-gtk` depends on all of them.
3. **Recognition is non-destructive.** Results of handwriting and formula
   recognition are suggestions on their own layer, never silent changes to the
   document.
4. **The native format is the source of truth.** Rnote and PDF are
   import/export, see [ADR 0003](decisions/0003-native-format-rnote-as-adapter.md).
5. **Every user-visible string is translatable.** Only `app-gtk` produces text
   for the user, always through gettext. Domain crates return typed errors and
   enums, never display strings. See
   [ADR 0004](decisions/0004-translations-with-gettext.md). The build script
   of `app-gtk` compiles `po/*.po`, so translations need no manual step.
   Packages set `KRITZEL_LOCALEDIR` at build time to where they install the
   compiled `.mo` files. A relative path is resolved against the directory of
   the executable, for installations whose location is chosen by the user,
   as on Windows.

## Crates

All crates live under `crates/` in one Cargo workspace. Translations live in
`po/` at the repository root.

The directory is named after the crate, the Cargo package carries a `kritzel-`
prefix: `crates/core` is the package `kritzel-core`. Without the prefix,
`core` would shadow Rust's built-in `core` library. The binary built by
`app-gtk` is called `kritzel`.

| Crate | Responsibility | Exists |
|---|---|---|
| `core` | Document model (pages, layers, objects such as strokes), undo/redo | yes |
| `ink` | Stroke behavior: pressure and tilt, smoothing, hit testing, eraser | yes |
| `render` | Portable vector rendering, tile cache | yes |
| `pdf` | Load PDFs, render pages, export with annotations | yes |
| `text` | Markdown parsing, portable text layout, text objects | yes |
| `io` | File formats: native, Rnote, PDF, SVG; the library folder ([ADR 0007](decisions/0007-library-as-folders-and-files.md)) | yes |
| `recognition` | Handwriting and formula recognition via ONNX models | |
| `math` | Formula AST, step-by-step solutions | |
| `app-gtk` | User interface (GTK4 + libadwaita), input handling, translations | yes |

Dependencies: `app-gtk` uses all domain crates, all domain crates use `core`,
and `core` uses no other workspace crate.

## Objects in a document

Objects on a page (stroke, text, PDF page, image, formula) are an `enum` in
`core`. A new object type is a new variant; the compiler then points to every
place that has to handle it.

## Open questions

- Rendering backend: vello/wgpu, tiny-skia or Skia. Decided by the spike
  (latency).
- Storage format details: SQLite or ZIP with CBOR.
