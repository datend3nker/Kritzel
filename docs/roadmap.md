# Roadmap

Ordered by risk: whatever could make the project fail comes first.

The work is split into **epics**. Each epic has a goal, a list of tasks and a
clear "done when". Epics are grouped into **milestones**; each milestone ends
with something a person can actually use or evaluate.

Tasks in later epics are rough on purpose. They get sharper when the epic
starts, based on what earlier epics taught us.

## Overview

| Milestone | Epics | Result |
|---|---|---|
| **M0: Foundation** | E1, E2 | Workspace builds, pen input works, rendering backend chosen |
| **M1: Usable notebook** (v0.1) | E3, E4, E5, E6 | Write notes, annotate PDFs, save and open files, install via Flatpak |
| **M2: Rnote and text** (v0.2) | E7, E8, E9 | Open and save `.rnote`, Markdown text boxes |
| **M3: Recognition** (v0.3) | E10, E11 | Formula and handwriting recognition as suggestions |
| **Later** | E12 | Windows |

---

## M0: Foundation

### E1: Build foundation

**Goal:** a workspace every contributor can build and that CI checks.

- [ ] Cargo workspace with `crates/core` and `crates/app-gtk`
- [ ] `rust-toolchain.toml` pinning the Rust version
- [ ] CI (GitHub Actions): `cargo fmt --check`, `clippy -D warnings`, `cargo test`
- [ ] Empty GTK4/libadwaita window with an application ID
- [ ] gettext set up: first translatable string, `po/` with a `.pot`
      template, build step for `.mo` files ([ADR 0004](decisions/0004-translations-with-gettext.md))

**Done when:** a fresh clone builds with the commands from
[development.md](development.md), CI is green, and the window title shows up
translated with a test `.po` file.

### E2: Pen spike

**Goal:** prove that writing feels immediate, and pick the rendering backend.
This is the riskiest part of the project.

- [ ] Read pen events in GTK4: position, pressure, tilt, eraser end
      (`GdkDeviceTool`, axes)
- [ ] Draw strokes with width from pressure
- [ ] Prototype rendering with two candidates (e.g. vello/wgpu and tiny-skia)
- [ ] Measure latency from input event to frame on screen
- [ ] Test on native Linux with a real pen; check what WSLg passes through
- [ ] ADR: rendering backend ([ADR 0006](decisions/0006-platforms-and-portable-rendering.md))
- [ ] Confirm or revise [ADR 0002](decisions/0002-gtk4-as-ui-toolkit.md) (GTK4)

**Done when:** latency numbers are documented, the rendering ADR is accepted,
and ADR 0002 is accepted or superseded.

Spike code may be thrown away. What stays are the measurements and the
decisions.

---

## M1: Usable notebook (v0.1)

### E3: Document model and ink

**Goal:** a real document instead of spike strokes.

- [ ] `core`: document, pages, layers, object `enum` (stroke first)
- [ ] `ink`: stroke model, smoothing, pressure curve
- [ ] Eraser: whole strokes first, partial erasing later
- [ ] Undo/redo
- [ ] Selection: select, move, delete
- [ ] Pages: add, remove, scroll through

**Done when:** you can fill several pages with notes, erase, undo and select,
all covered by tests in `core` and `ink`.

### E4: Native file format

**Goal:** notes survive closing the app.

- [ ] ADR: storage format (SQLite or ZIP with CBOR)
- [ ] Save and open in `io`
- [ ] Format version field and a plan for migrations
- [ ] Fuzz test the reader (files come from anywhere, see [SECURITY.md](../SECURITY.md))
- [ ] Autosave or crash recovery

**Done when:** save, close, open gives the same document; the reader
survives fuzzing without crashes.

### E5: PDF annotation

**Goal:** open a PDF, write on it, export it.

- [ ] ADR: PDF library. Check licenses against GPL-3.0 (pdfium, MuPDF, others)
- [ ] Import a PDF as pages with a background
- [ ] Render PDF pages, with a cache for scrolling
- [ ] Export the PDF with annotations
- [ ] Fuzz test PDF import

**Done when:** a lecture script can be annotated and exported, and the result
opens in other PDF viewers.

### E6: First release

**Goal:** people can install and try Kritzel.

- [ ] Flatpak manifest, aim for Flathub
- [ ] AppStream metadata, desktop file, icon
- [ ] First translation (German)
- [ ] Review of the license decision ([ADR 0005](decisions/0005-license-gpl-3.0.md))
      and the code-of-conduct contact before going public
- [ ] Tag v0.1.0 with release notes

**Done when:** v0.1.0 installs via Flatpak on a clean system.

---

## M2: Rnote and text (v0.2)

### E7: Rnote import

**Goal:** open existing `.rnote` files.

- [ ] Collect real `.rnote` files from several Rnote versions as test data
- [ ] Detect the format version
- [ ] Map strokes, pages and backgrounds to the Kritzel model
- [ ] Clear error for unsupported versions or content
- [ ] Fuzz test the importer

**Done when:** the test files open correctly, see
[ADR 0003](decisions/0003-native-format-rnote-as-adapter.md).

### E8: Markdown text boxes

**Goal:** typed text next to handwriting.

- [ ] ADR: text layout library (`cosmic-text` or `parley`, must be portable)
- [ ] Text object in `core`, placed on a page
- [ ] Editing: cursor, selection, IME
- [ ] Render Markdown (headings, emphasis, lists, code)
- [ ] Text in PDF export and native format

**Done when:** you can write and edit a Markdown box with an IME, and it
survives save and PDF export.

### E9: Rnote export

**Goal:** hand files back to Rnote users.

- [ ] Write `.rnote` for the current Rnote version
- [ ] Round-trip tests: Rnote, Kritzel, Rnote
- [ ] Document what gets lost (e.g. Markdown boxes)

**Done when:** exported files open in the current Rnote release.

---

## M3: Recognition (v0.3)

### E10: Formula recognition

**Goal:** turn a handwritten formula into LaTeX.

- [ ] Research models (license, size, quality), ADR
- [ ] ONNX runtime in `recognition`, runs off the UI thread
- [ ] Suggestions on their own layer, never silent changes
- [ ] Show the result as LaTeX and rendered formula
- [ ] Later: step-by-step solutions in `math`

**Done when:** a selected formula yields a LaTeX suggestion the user can
accept or reject.

### E11: Handwriting recognition

**Goal:** search and convert handwritten text.

- [ ] Research models, with a focus on German, ADR
- [ ] Text recognition as a suggestion layer
- [ ] Search in handwritten notes

**Done when:** handwritten notes can be searched.

---

## Later

### E12: Windows

**Goal:** Kritzel on Windows, see
[ADR 0006](decisions/0006-platforms-and-portable-rendering.md).

- [ ] Build and package GTK4 on Windows
- [ ] Test pen input via Windows Ink
- [ ] CI for Windows

Android tablets may follow after that. The iPad is out of scope while Kritzel
is GPL-licensed.

---

## Biggest risks

1. Writing latency (E2)
2. Rich-text editing on the canvas: cursor, selection, IME (E8)
3. Handwriting models: quality for German, licensing, size (E11)
4. Rnote format changing between versions (E7, E9)
5. PDF library licenses compatible with GPL-3.0 (E5)
