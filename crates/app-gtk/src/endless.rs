//! How the notebook view lays out endless pages (ADR 0014).
//!
//! An endless page reaches in every direction. The view gives it an extent
//! around its content and the part in view, with room to scroll on in every
//! direction, and keeps what is on screen in place when the extent grows or
//! shrinks to the left or top.

use adw::gtk;
use adw::gtk::prelude::*;
use kritzel_core::PageSize;

use crate::canvas::Canvas;
use crate::notebook::Notebook;

/// The extent's edges lie on multiples of this many points, so the page
/// changes its size only now and then while scrolling, not with every step.
const GRID: f32 = 1024.0;

/// Fits every endless page in `pages` that is in view of `scrolled` to its
/// content and to the part in view. Call after scrolling, zooming and
/// changes to the document.
pub fn fit(notebook: &Notebook, pages: &gtk::Box, scrolled: &gtk::ScrolledWindow) {
    let mut child = pages.first_child();
    let mut index = 0;
    while let Some(widget) = child {
        if let Some(canvas) = widget.downcast_ref::<Canvas>() {
            fit_page(notebook, canvas, index, scrolled);
        }
        child = widget.next_sibling();
        index += 1;
    }
}

/// Fits the endless page at `index`, shown by `canvas`, as `fit` does;
/// other pages are left as they are. A page out of view stays as it is:
/// fitting it to a view far away would make it grow towards the view.
pub fn fit_page(
    notebook: &Notebook,
    canvas: &Canvas,
    index: usize,
    scrolled: &gtk::ScrolledWindow,
) {
    // Until the canvas is laid out for the last extent, its place in view
    // still belongs to the extent before.
    if !canvas.is_laid_out() {
        return;
    }
    let Some(bounds) = canvas.compute_bounds(scrolled) else {
        return;
    };
    let in_view = bounds.x() < scrolled.width() as f32
        && bounds.x() + bounds.width() > 0.0
        && bounds.y() < scrolled.height() as f32
        && bounds.y() + bounds.height() > 0.0;
    if !in_view {
        return;
    }
    let zoom = notebook.zoom.get();
    let (origin, old_size, content) = {
        let document = notebook.document.borrow();
        let Some(page) = document.pages().get(index).filter(|page| page.endless) else {
            return;
        };
        let texts = page.texts.iter().map(|text| {
            let height = kritzel_text::box_height(&text.markdown, text.width, text.size);
            (text, height)
        });
        let content = kritzel_ink::content_bounds(&page.strokes, &page.images, texts);
        (page.origin, page.size, content)
    };
    // The view in points on the page; the canvas starts at the origin.
    let left = origin.0 - (f64::from(bounds.x()) / zoom) as f32;
    let top = origin.1 - (f64::from(bounds.y()) / zoom) as f32;
    let width = (f64::from(scrolled.width()) / zoom) as f32;
    let height = (f64::from(scrolled.height()) / zoom) as f32;
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let (x0, x1) = span(
        content.map(|content| (content.min_x, content.max_x)),
        (left, left + width),
        width,
    );
    let (y0, y1) = span(
        content.map(|content| (content.min_y, content.max_y)),
        (top, top + height),
        height,
    );
    let extent = PageSize {
        width: x1 - x0,
        height: y1 - y0,
    };
    if !notebook
        .document
        .borrow_mut()
        .set_extent(index, (x0, y0), extent)
    {
        return;
    }
    // What grew on the left or top pushes the page to the right or down;
    // scrolling by as much keeps the view where it was. Pages are centered,
    // so a change of width also moves the page's left edge, unless it is
    // the widest. The range is widened first, so the new position is not
    // cut off before the scrolled window has seen the new size.
    let widest = widest_beside(notebook, index, canvas, scrolled);
    let left_edge =
        |width: f32| (widest.max(f64::from(width) * zoom) - f64::from(width) * zoom) / 2.0;
    let moved = left_edge(extent.width) - left_edge(old_size.width);
    keep_in_place(
        &scrolled.hadjustment(),
        f64::from(origin.0 - x0) * zoom + moved,
    );
    keep_in_place(&scrolled.vadjustment(), f64::from(origin.1 - y0) * zoom);
    canvas.redraw();
}

/// The width the pages are centered in, without the page at `index`
/// shown by `canvas`, in logical pixels: the widest other page, or the
/// room in view of `scrolled` if that is wider. The widths come from the
/// document, so pages fitted just before count with their new width.
fn widest_beside(
    notebook: &Notebook,
    index: usize,
    canvas: &Canvas,
    scrolled: &gtk::ScrolledWindow,
) -> f64 {
    let margins = canvas
        .parent()
        .map_or(0, |pages| pages.margin_start() + pages.margin_end());
    // The part in view, without a scroll bar that is not drawn over it.
    let room = scrolled.hadjustment().page_size() - f64::from(margins);
    let zoom = notebook.zoom.get();
    let document = notebook.document.borrow();
    document
        .pages()
        .iter()
        .enumerate()
        .filter(|(other, _)| *other != index)
        .map(|(_, page)| f64::from(page.size.width) * zoom)
        .fold(room, f64::max)
}

/// Scrolls `adjustment` by `by` logical pixels, past its current end if
/// needed.
fn keep_in_place(adjustment: &gtk::Adjustment, by: f64) {
    if by == 0.0 {
        return;
    }
    adjustment.set_upper((adjustment.upper() + by).max(adjustment.page_size()));
    adjustment.set_value(adjustment.value() + by);
}

/// One side of an endless page's extent, from start to end, in points: the
/// `content` (if any) and the `view`, with `room` before and after, rounded
/// outwards to `GRID`. If that is longer than a page may be, the part
/// around the view is kept.
fn span(content: Option<(f32, f32)>, view: (f32, f32), room: f32) -> (f32, f32) {
    let (mut min, mut max) = view;
    if let Some((start, end)) = content {
        min = min.min(start);
        max = max.max(end);
    }
    let start = ((min - room) / GRID).floor() * GRID;
    let end = ((max + room) / GRID).ceil() * GRID;
    if end - start <= PageSize::MAX_SIDE {
        return (start, end);
    }
    let middle = (view.0 + view.1) / 2.0;
    let start = (middle - PageSize::MAX_SIDE / 2.0).clamp(start, end - PageSize::MAX_SIDE);
    (start, start + PageSize::MAX_SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_page_reaches_one_view_beyond_the_view_on_both_sides() {
        let (start, end) = span(None, (100.0, 600.0), 500.0);
        assert_eq!((start, end), (-GRID, GRID + GRID));
        assert!(start <= 100.0 - 500.0 && end >= 600.0 + 500.0);
    }

    #[test]
    fn content_far_away_is_kept_in_the_extent() {
        let (start, end) = span(Some((-5_000.0, 0.0)), (0.0, 500.0), 500.0);
        assert!(start <= -5_500.0);
        assert!(end >= 1_000.0);
    }

    #[test]
    fn the_extent_shrinks_when_content_goes() {
        let with = span(Some((0.0, 9_000.0)), (0.0, 500.0), 500.0);
        let without = span(None, (0.0, 500.0), 500.0);
        assert!(without.1 < with.1);
    }

    #[test]
    fn small_scrolling_does_not_change_the_extent() {
        assert_eq!(
            span(None, (100.0, 600.0), 500.0),
            span(None, (110.0, 610.0), 500.0)
        );
    }

    #[test]
    fn the_extent_is_never_longer_than_a_page_may_be() {
        let (start, end) = span(Some((-50_000.0, 50_000.0)), (0.0, 500.0), 500.0);
        assert_eq!(end - start, PageSize::MAX_SIDE);
        assert!(start <= 0.0 && end >= 500.0);
    }
}
