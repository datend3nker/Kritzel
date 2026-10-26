//! The paper of a page: blank, or with lines, squares or dots printed on it.
//!
//! Only what the pattern looks like is defined here, in points on the page.
//! The renderer and the PDF export both draw it from this description, so
//! the screen and the exported PDF match.

use crate::{Color, PageSize};

/// The pattern printed on a page, under everything written on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    Blank,
    /// Horizontal lines, like a writing pad.
    Lined,
    /// A grid of squares, like a maths exercise book.
    Squared,
    /// A grid of dots, a quieter guide than squares.
    Dotted,
    /// Cornell notes: lines, a column on the left for key words and
    /// questions, and room for a summary at the bottom.
    Cornell,
    /// A week to plan: eight boxes, one per day and one for notes.
    Planner,
}

/// Color of the printed pattern: a light blue-gray that guides the hand
/// without competing with the ink.
pub const PAPER_PATTERN_COLOR: Color = Color::rgb(190, 205, 225);

/// Width of printed lines, in points.
pub const PAPER_LINE_WIDTH: f32 = 0.5;

/// Radius of the dots on dotted paper, in points.
pub const PAPER_DOT_RADIUS: f32 = 0.7;

/// One millimeter in points.
const MM: f32 = 72.0 / 25.4;

/// Distance between the lines of lined paper.
const LINE_SPACING: f32 = 8.0 * MM;

/// Size of a square on squared paper, and distance between dots.
const GRID_SPACING: f32 = 5.0 * MM;

/// Width of the key word column of Cornell paper.
const CORNELL_COLUMN: f32 = 180.0;

/// Height of the summary at the bottom of Cornell paper.
const CORNELL_SUMMARY: f32 = 144.0;

/// Margin around the boxes of planner paper.
const PLANNER_MARGIN: f32 = 36.0;

/// The pattern of a paper on a page of a certain size, in points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaperPattern {
    /// Straight lines from (x1, y1) to (x2, y2).
    pub lines: Vec<(f32, f32, f32, f32)>,
    /// Centers of dots.
    pub dots: Vec<(f32, f32)>,
}

impl Paper {
    /// Distance between the lines, squares or dots, in points; `None` for
    /// blank paper.
    pub fn spacing(self) -> Option<f32> {
        match self {
            Paper::Blank => None,
            Paper::Lined | Paper::Cornell => Some(LINE_SPACING),
            Paper::Squared | Paper::Dotted => Some(GRID_SPACING),
            Paper::Planner => None,
        }
    }

    /// Where the pattern goes on a page of `size`.
    pub fn pattern(self, size: PageSize) -> PaperPattern {
        let mut pattern = PaperPattern::default();
        let horizontal = |y| (0.0, y, size.width, y);
        match self {
            Paper::Blank => {}
            Paper::Lined => {
                // The first lines are left out, leaving room for a title.
                let rows = steps(2.0 * LINE_SPACING, size.height, LINE_SPACING);
                pattern.lines.extend(rows.map(horizontal));
            }
            Paper::Squared => {
                let rows = steps(GRID_SPACING, size.height, GRID_SPACING);
                pattern.lines.extend(rows.map(horizontal));
                let columns = steps(GRID_SPACING, size.width, GRID_SPACING);
                pattern
                    .lines
                    .extend(columns.map(|x| (x, 0.0, x, size.height)));
            }
            Paper::Dotted => {
                for y in steps(GRID_SPACING, size.height, GRID_SPACING) {
                    let columns = steps(GRID_SPACING, size.width, GRID_SPACING);
                    pattern.dots.extend(columns.map(|x| (x, y)));
                }
            }
            Paper::Cornell => {
                // On small pages the column and summary shrink with it.
                let column = CORNELL_COLUMN.min(size.width * 0.35);
                let summary_top = size.height - CORNELL_SUMMARY.min(size.height * 0.2);
                let rows = steps(2.0 * LINE_SPACING, summary_top, LINE_SPACING);
                pattern.lines.extend(rows.map(horizontal));
                pattern.lines.push(horizontal(summary_top));
                pattern
                    .lines
                    .push((column, 2.0 * LINE_SPACING, column, summary_top));
            }
            Paper::Planner => {
                let margin = PLANNER_MARGIN.min(size.width * 0.1);
                let (left, right) = (margin, size.width - margin);
                let (top, bottom) = (margin, size.height - margin);
                let middle = (left + right) / 2.0;
                // Two columns of four boxes.
                for row in 0..=4 {
                    let y = top + (bottom - top) * row as f32 / 4.0;
                    pattern.lines.push((left, y, right, y));
                }
                for x in [left, middle, right] {
                    pattern.lines.push((x, top, x, bottom));
                }
            }
        }
        pattern
    }

    /// Where the pattern goes in the part of an endless page from `origin`
    /// that is `size` large. The pattern repeats from the page's (0, 0),
    /// so it stays in place whichever part is asked for. Cornell notes and
    /// the planner are laid out for one sheet; on an endless page Cornell
    /// notes are only lined and the planner is blank.
    pub fn endless_pattern(self, origin: (f32, f32), size: PageSize) -> PaperPattern {
        let mut pattern = PaperPattern::default();
        let (left, top) = origin;
        let (right, bottom) = (left + size.width, top + size.height);
        let horizontal = |y| (left, y, right, y);
        match self {
            Paper::Blank | Paper::Planner => {}
            Paper::Lined | Paper::Cornell => {
                pattern
                    .lines
                    .extend(grid(top, bottom, LINE_SPACING).map(horizontal));
            }
            Paper::Squared => {
                pattern
                    .lines
                    .extend(grid(top, bottom, GRID_SPACING).map(horizontal));
                pattern
                    .lines
                    .extend(grid(left, right, GRID_SPACING).map(|x| (x, top, x, bottom)));
            }
            Paper::Dotted => {
                for y in grid(top, bottom, GRID_SPACING) {
                    pattern
                        .dots
                        .extend(grid(left, right, GRID_SPACING).map(|x| (x, y)));
                }
            }
        }
        pattern
    }
}

/// The multiples of `step` from `start` up to, not including, `end`.
fn grid(start: f32, end: f32, step: f32) -> impl Iterator<Item = f32> {
    steps((start / step).ceil() * step, end, step)
}

/// The positions `start`, `start + step`, … that are less than `end`.
fn steps(start: f32, end: f32, step: f32) -> impl Iterator<Item = f32> {
    (0..)
        .map(move |index| start + index as f32 * step)
        .take_while(move |position| *position < end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: PageSize = PageSize {
        width: 100.0,
        height: 100.0,
    };

    #[test]
    fn blank_paper_has_no_pattern() {
        assert_eq!(Paper::Blank.pattern(SIZE), PaperPattern::default());
    }

    #[test]
    fn lined_paper_leaves_room_at_the_top() {
        let pattern = Paper::Lined.pattern(SIZE);
        assert!(pattern.dots.is_empty());
        let first = pattern.lines[0];
        assert_eq!(first, (0.0, 2.0 * LINE_SPACING, 100.0, 2.0 * LINE_SPACING));
    }

    #[test]
    fn squared_paper_has_rows_and_columns() {
        let pattern = Paper::Squared.pattern(SIZE);
        let rows = pattern.lines.iter().filter(|line| line.1 == line.3).count();
        let columns = pattern.lines.len() - rows;
        assert_eq!(rows, columns);
        assert!(rows > 0);
    }

    #[test]
    fn cornell_paper_has_a_column_and_a_summary() {
        let size = PageSize::A4;
        let pattern = Paper::Cornell.pattern(size);
        let vertical: Vec<_> = pattern
            .lines
            .iter()
            .filter(|line| line.0 == line.2)
            .collect();
        assert_eq!(vertical.len(), 1);
        assert_eq!(vertical[0].0, CORNELL_COLUMN);
        let lowest = pattern.lines.iter().map(|line| line.1).fold(0.0, f32::max);
        assert_eq!(lowest, size.height - CORNELL_SUMMARY);
    }

    #[test]
    fn planner_paper_has_eight_boxes() {
        let pattern = Paper::Planner.pattern(PageSize::A4);
        let horizontal = pattern.lines.iter().filter(|line| line.1 == line.3).count();
        let vertical = pattern.lines.len() - horizontal;
        assert_eq!((horizontal, vertical), (5, 3));
    }

    #[test]
    fn endless_paper_repeats_from_the_corner_of_the_page() {
        let size = PageSize {
            width: 20.0,
            height: 3.0 * LINE_SPACING,
        };
        let pattern = Paper::Lined.endless_pattern((-10.0, -LINE_SPACING - 1.0), size);
        let rows: Vec<f32> = pattern.lines.iter().map(|line| line.1).collect();
        assert_eq!(rows, [-LINE_SPACING, 0.0, LINE_SPACING]);
        assert_eq!(pattern.lines[0].0, -10.0);
        assert_eq!(pattern.lines[0].2, 10.0);
    }

    #[test]
    fn endless_dots_lie_on_the_same_grid_in_every_part() {
        let size = PageSize {
            width: 3.0 * GRID_SPACING,
            height: GRID_SPACING,
        };
        let left = Paper::Dotted.endless_pattern((-2.0 * GRID_SPACING, 0.0), size);
        let right = Paper::Dotted.endless_pattern((-0.5 * GRID_SPACING, 0.0), size);
        assert!(right.dots.iter().all(|dot| {
            let column = dot.0 / GRID_SPACING;
            (column - column.round()).abs() < 1e-4
        }));
        assert!(left.dots.contains(&(-GRID_SPACING, 0.0)));
        assert!(right.dots.contains(&(0.0, 0.0)));
    }

    #[test]
    fn dotted_paper_has_dots_on_the_grid() {
        let pattern = Paper::Dotted.pattern(SIZE);
        assert!(pattern.lines.is_empty());
        assert_eq!(pattern.dots[0], (GRID_SPACING, GRID_SPACING));
    }
}
