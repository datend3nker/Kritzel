# 0010: Text boxes with cosmic-text and pulldown-cmark

- **Status:** proposed
- **Date:** 2026-10-14

## Context

Notes mix handwriting with typed text (roadmap E9). Text boxes hold
Markdown: headings, emphasis, lists and code. The text has to look the
same on screen and in the exported PDF, and layout must stay portable
without Pango or Cairo ([ADR 0006](0006-platforms-and-portable-rendering.md)).
Typing needs input methods (IME) for languages that compose characters,
which are hard to get right in a custom widget.

## Decision

- The new crate `text` turns Markdown into laid-out text. It depends on
  `core` only.
- [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) (MIT)
  parses the Markdown.
- [cosmic-text](https://github.com/pop-os/cosmic-text) (MIT or
  Apache-2.0) shapes and lays out the text with the system's fonts and
  gives the outline of every glyph.
- `text` returns the glyphs as vector outlines in points. The renderer fills
  them on screen, the PDF export fills them in the PDF. Both draw the same
  shapes, sharp at every zoom.
- While a text box is edited, the app shows a native GTK text field with
  the Markdown source, so input methods and accessibility work as
  everywhere else. The page shows the formatted result.
- GTK's plain text field has no spell checking, as testing showed. The
  field is a GtkSourceView with libspelling (LGPL-2.1-or-later), which
  underlines misspelled words and offers corrections. The live preview of
  the field (`markdown_editor.rs`) uses its own tags beside libspelling's.

## Alternatives

- **parley** (Linebender): also pure Rust and promising, but younger;
  cosmic-text is used by the COSMIC desktop every day.
- **Pango:** mature, but tied to GLib and Cairo, against ADR 0006.
- **Editing directly on the page** (WYSIWYG): nicer, but needs its own IME,
  cursor and selection handling; it can replace the text field later.
- **Text as real PDF text:** selectable in the exported PDF, but needs font
  embedding and subsetting; outlines are simpler for now.

## Consequences

- Text in exported PDFs is drawn as shapes: it looks right but cannot be
  selected or searched there yet.
- The fonts come from the system, so a notebook may look slightly different
  on another computer.
- Editing shows the Markdown source, not the formatted text.
