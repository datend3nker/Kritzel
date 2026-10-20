# 0009: PDF with hayro and krilla

- **Status:** proposed
- **Date:** 2026-10-13

## Context

Kritzel annotates PDFs (roadmap E6): PDF pages become page backgrounds to
write on, and notebooks are exported as PDF with the ink on top. The
library must be compatible with GPL-3.0
([ADR 0005](0005-license-gpl-3.0.md)), and rendering must stay portable,
without GTK or Cairo ([ADR 0006](0006-platforms-and-portable-rendering.md)).
PDF files come from anywhere and must be read safely.

## Decision

- The new crate `pdf` holds everything PDF. It depends on `core` only.
- **Import:** [hayro](https://github.com/LaurenzV/hayro) 0.7 reads PDFs and
  renders pages into pixels. It is written in pure Rust without unsafe
  code, runs on the CPU and is licensed under MIT or Apache-2.0.
- **Export:** [krilla](https://github.com/LaurenzV/krilla) 0.8 with its
  `pdf` feature writes the new PDF. It embeds the original pages unchanged,
  so their text stays sharp and selectable, and draws the ink on top as
  vectors. Licensed under MIT or Apache-2.0; it is the PDF writer of Typst.
- Both come from the same author and share the PDF parser (`hayro-syntax`),
  so one parsed file serves both.
- An imported PDF is stored unchanged inside the notebook file
  ([ADR 0008](0008-native-format-zip-with-cbor.md)), so a notebook stays
  complete when the original file is moved or deleted.

## Alternatives

- **Poppler** (GPL-2.0-or-later, C): very mature, but a C library with a
  history of security issues in its parser, and its Rust bindings go through
  GLib. Rendering would no longer be portable without effort.
- **PDFium** (BSD/Apache, C++): Chrome's renderer, very complete, but the
  library has to be built or downloaded per platform and loaded at run time.
- **MuPDF**: licensed under AGPL-3.0, which would change Kritzel's license
  terms in practice.
- **pdf-rs and lopdf**: read and write PDF structure, but do not render.

## Consequences

- No C dependencies, and PDF parsing runs in safe Rust.
- hayro cannot open encrypted PDFs yet and lacks some blend modes; such
  pages may look slightly different. *Not measured on real-world files yet.*
- hayro has not been optimized for speed. Rendered pages must be cached
  (E6.3), and very complex pages may be slow.
- Exported PDFs keep the original pages; only the ink is added.
