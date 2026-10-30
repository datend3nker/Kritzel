# 0011: Import and export Rnote files

- **Status:** proposed
- **Date:** 2026-10-14

## Context

ADR 0003 decided to support Rnote through import and export. Checked
against Rnote 0.14.2: an `.rnote` file is gzip-compressed JSON of the form
`{"version": "0.14.2", "data": {"engine_snapshot": …}}`. The format is not
documented; Rnote's source (`rnote-engine/src/fileformats/rnoteformat`)
converts older versions step by step, back to 0.5.0. The snapshot holds the
strokes in a list and, at the same positions, a second list with the time
each stroke was made and its layer.

Rnote draws on one canvas. Depending on the layout it grows downwards
(fixed size, continuous vertical) or in all directions (semi-infinite,
infinite). Page borders lie at multiples of the page size from the origin.
Kritzel has a list of pages of one size.

## Decision

- `kritzel-io` reads `.rnote` files itself with `flate2` and `serde_json`,
  without Rnote's crates. Only the fields Kritzel uses are declared.
- Versions 0.5.0 to 0.14 are read, including the older path format before
  0.5.9 and the document settings that moved to `config` in 0.13. Newer
  versions are tried; if that fails, the error says the file is too new.
- The canvas is cut into pages of Rnote's page size. Each stroke goes to
  the page that holds the middle of its bounds. Layouts that grow sideways
  keep only pages with content, in reading order; the others keep all
  pages from the top.
- Units: Rnote uses pixels at the page's `dpi` (96), Kritzel points, so
  everything is scaled by 72 / dpi.
- What Kritzel can show is imported:
  - pen strokes with pressure, converted so each point is as wide as in
    Rnote (Rnote multiplies the width by its pressure curve, Kritzel keeps a
    minimum width, so only very light points get wider);
  - strokes on Rnote's highlighter layer as highlighter;
  - shapes as outlines;
  - text as plain text in a text box, with Markdown characters escaped.
- Images and PDF pages are left out and counted, so the app can say so.
- Export writes the format of Rnote 0.13 and newer, with version
  "0.13.0", so Rnote 0.13 opens it too. Pages are stacked with the
  "continuous vertical" layout, using the largest page size. Strokes are
  written as the smoothed curve Kritzel draws, with each point's width
  kept; text boxes as plain text without Markdown syntax. Pictures are
  left out.

## Alternatives

- **Use `rnote-engine`:** reads every detail, but pulls in Rnote's whole
  engine and its many dependencies, and its internal API
  changes with every release.
- **One page per stroke row on an infinite canvas:** simpler, but strokes
  left and right of the first page column would be lost.

## Consequences

- Lost on export: PDF backgrounds, Markdown formatting, the paper of all
  pages but the first (Rnote has one background), and the exact paper
  look: Rnote's lined paper starts at the top, Kritzel's leaves room for a
  title. Highlighters become see-through instead of multiplied.
- Lost on import: images, imported PDF pages, fills of shapes, the page
  background color, pattern size, transparency, font, size and style of
  text, and the textured and rough look of strokes. Light ink on dark Rnote
  pages may be hard to see on Kritzel's white paper.
- A stroke that crosses a page border is cut off by its page.
- New Rnote versions may need changes; the test files in
  `crates/io/tests/data/rnote` show what is known to work.
