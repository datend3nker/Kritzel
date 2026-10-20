# 0013: Formulas with latex-rust, diagrams with merman

- **Status:** proposed
- **Date:** 2026-10-15

## Context

Text boxes should show formulas like Obsidian: `$…$` inline and `$$…$$`
on their own line (roadmap E14.5, E14.6). Kritzel draws text as glyph
outlines, on screen with tiny-skia and in the PDF with krilla (ADR 0010),
without a browser. Recognized formulas (E11.4) will need the same.

Candidates, checked 2026-10-15 on crates.io:

- **latex-rust** 2.1.1, MIT OR Apache-2.0: pure Rust, TeX-like layout of
  LaTeX math, STIX Two Math font built in, writes SVG made of paths,
  rectangles and lines. Versions from 1.0.5 and 2.0.1 on are fixed against
  a stack overflow on deeply nested input.
- **RaTeX** (`ratex-svg` 0.1.14), MIT: aims at KaTeX compatibility, but
  the SVG crate needs a display list from further crates of the project,
  which are at 0.0.x.
- **Typst**'s math: very good, but pulls in a whole typesetting system.

For Mermaid (E14.7), pure-Rust renderers exist too, all writing SVG:
`merman` 0.9.0 (MIT OR Apache-2.0, aims at parity with mermaid 11, used by
the Zed editor), `mermaid-rs-renderer` 0.3.1 (MIT), `ariel-rs` 0.4.0
(MIT). Their SVG has colors and text.

## Decision

- `kritzel-text` typesets formulas with **latex-rust** into SVG and reads
  it back with **usvg** (without its text features) into the same outline
  commands as glyphs. Strokes (fraction lines, frames) become filled
  areas. The renderer and the PDF export stay unchanged.
- In the text, a formula takes the room of no-break spaces as wide as the
  formula, in a size that makes the line tall enough for it. The formula
  is drawn there on the line's baseline; a display formula is centered
  on its line. So line breaking and line heights
  come from cosmic-text as for any text.
- Source that is not valid LaTeX math, or longer than 4 KiB, shows as
  source in code style.
- Code blocks marked `mermaid` are drawn with **merman**, asked for plain
  SVG text instead of HTML labels. usvg, with its text feature and the
  system fonts, turns the text into shapes; every shape becomes an outline
  in its color. A diagram stands centered in a line as tall as itself and
  shrinks to the width of the text box. Invalid diagrams and sources over
  16 KiB show as source.

## Alternatives

- **RaTeX:** closer to KaTeX, but its Rust crates are young and split up.
- **Inline objects in cosmic-text:** cosmic-text has none; the no-break
  spaces stand in for them.
- **Rendering SVG as pictures (resvg):** would need images in the renderer
  and the PDF export; outlines need neither.

## Consequences

- Formulas look the same on screen and in the PDF, and are sharp at every
  zoom. They are drawn in black like the text.
- The STIX Two Math font is built into Kritzel (about a megabyte).
- merman and usvg's text support add many crates, all under licenses
  compatible with GPL-3.0. usvg loads the system fonts a second time, at
  the first diagram (about half a second), since cosmic-text uses another
  version of the font database.
- Gradients and transparency in diagrams are left out; Mermaid's default
  themes do not need them.
- A formula is only as wide as the spaces that make its room; it may end a
  little short of the next word.
