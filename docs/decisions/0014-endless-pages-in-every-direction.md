# 0014: Endless pages in every direction

- **Status:** proposed; paused. New notebooks cannot have endless pages
  since the first alpha tests found them too slow and buggy. Existing ones
  open, and the code stays until the problems are understood.
- **Date:** 2026-10-17

## Context

An endless page (E19.2) is as wide as A4 or Letter and grows downwards
in steps of one A4 page height. The first tests showed:

- It only grows downwards; people want room to the left, right and top
  as well, like a whiteboard.
- It grows while merely scrolling, up to the largest size of 5 m, and
  never shrinks. After erasing, the empty paper stays.
- Every growth changes the widget's size, which draws the whole view
  again. Scrolling down stutters.
- The A4 steps are arbitrary; nothing about an endless page is A4.

## Decision

- **Content may lie anywhere.** On an endless page, points and text boxes
  may have negative coordinates. Coordinates are never shifted to make
  room, so undo, the journal and the strokes themselves stay as they are.
- **The page has an extent.** `Page` gains an `origin`, the point of the
  page at its top left corner; `size` stays its width and height. Fixed
  pages keep the origin at (0, 0). On an endless page, the extent is what
  the notebook view lays out, not part of the content: changing it is not
  recorded for undo or in the journal, as with growing today. It is saved,
  so the page opens where it was.
- **The view decides the extent.** It is the union of the content's
  bounds and the part in view, with one view's width and height of room
  added on every side, rounded outwards to a grid of 4096 points. So there
  is always room to scroll on in every direction; scrolling back or
  erasing gives it up again, but never the part in view. Rounding to the
  grid means the widget changes size only now and then, not with every
  scroll step. When the page grows to the left or top, the view scrolls by
  as much, so nothing on screen moves.
- **Paper repeats from the page's (0, 0)**, so lines stay in place when
  the extent changes, and is only made for the part that is drawn. Cornell
  notes and the planner are laid out for one sheet; on an endless page
  Cornell notes are drawn as lined paper and the planner as blank paper.
- **Export uses the content.** PDF and Rnote export an endless page as
  large as its content plus a margin, moved so its corner lies at (0, 0).
- **The largest page stays 5 m** (`PageSize::MAX_SIDE`, the largest PDF
  page), now in each direction. The extent never grows beyond it, so an
  endless page still fits on one PDF page. What lies outside is kept but
  cannot be scrolled to.
- **Old files keep working.** A missing origin is (0, 0), so existing
  endless pages open as they were and can now also grow upwards and to the
  left.

## Alternatives

- **Shift the content when growing left or up**, keeping coordinates
  positive: every growth would change every stroke, which would need to
  be undone and written to the journal, and a selection or a stroke being
  written would move under the pen.
- **An extent only in the app**, not in the document: render, PDF export
  and the previews all draw pages from the document, so each would need
  it passed in separately.
- **A canvas without any extent**, drawn tile by tile around the view:
  the cleanest model, but GTK's scrolled window needs a size to scroll
  over, so it would need its own scrolling and zooming. Too much for now.
- **Grow in fixed steps like today**: simple, but leads to the stutter and
  the empty space described above.

## Consequences

- Code that assumes a page starts at (0, 0) has to use the origin: the
  canvas (pen input, raster, selection), paper patterns, the previews and
  both exports.
- The extent changes while scrolling, so the canvas must keep the view
  steady when it grows to the left or top, also while zooming.
- Rnote import stays as it is. Assumption, not checked: Rnote's endless
  documents keep their content at positive coordinates; if not, imported
  content left of or above (0, 0) now shows instead of being cut off.
- Cornell notes and the planner make little sense on endless pages, but
  can still be chosen for them.
