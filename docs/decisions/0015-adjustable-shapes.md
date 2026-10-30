# 0015: Adjustable shapes are strokes that remember their shape

- **Status:** proposed
- **Date:** 2026-10-29

## Context

The shape tool draws a line, arrow, rectangle or ellipse as an ordinary
stroke. Once it is lifted, a shape cannot be corrected except by moving or
scaling it with the lasso. Users want to adjust a shape afterwards: drag its
ends, like a picture's corners. More shapes (diamond, speech bubble,
flowchart symbols) will follow.

A new kind of document object would have to be handled everywhere strokes
are: the page raster, PDF export, eraser, lasso, select tool, clipboard,
Rnote import, journal and native format.

## Decision

A `Stroke` gets an optional `shape`: its kind and the two points the pen
went from and to. The stroke keeps its drawn points, made from the shape.

- Drawing, erasing, selecting, export and the clipboard use the points and
  need no change.
- Moving and scaling transform the points and the shape together, so the
  shape stays adjustable.
- Dragging an end of a selected shape draws its points anew from the
  changed shape (`kritzel_ink::reshaped`) and is one undoable change,
  `Change::EditStroke`, that holds the stroke before and after.
- The native format stores the shape as an optional field of the stroke.
  Older versions of Kritzel ignore it and show the points as an ordinary
  stroke, so no format version is needed. A shape of a newer version that
  is not known (a new kind) loads as an ordinary stroke too. The journal
  gets a new step, `EditStroke`; an older version cannot replay a journal
  with it, which only matters if a notebook is opened by an older version
  after a crash.

## Alternatives

- **A separate object list for shapes** (like text boxes): cleaner in the
  model, but every consumer of the page needs new code and the format
  changes incompatibly. Not worth it while a shape is just lines.
- **Keep shapes as plain strokes and recognize them when selected:**
  guessing is unreliable and would change drawn ink silently.

## Consequences

- Shapes are adjustable with little code and old notebooks stay readable.
- A shape that was edited like a freehand stroke (for example erased in
  part) keeps its `shape`, though its points no longer match. Erasing hides
  whole strokes, so this cannot happen today; partial erasing would have to
  drop the shape.
- Shapes with more than two handles (a speech bubble's tail) need a larger
  `Shape`; the optional field makes that an additive change.
