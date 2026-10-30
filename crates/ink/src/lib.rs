//! Ink logic of Kritzel: how strokes look and behave. The stroke data itself
//! is part of the document model in `kritzel-core`.
//!
//! Like every crate except `app-gtk`, this one knows nothing about GTK or the
//! platform. Coordinates are plain numbers; which unit they use is up to the
//! caller.

use kritzel_core::{
    Brush, ImageBox, Layer, Page, PageSize, Shape, ShapeKind, Stroke, StrokePoint, TextBox,
    Transform,
};

/// Share of the full stroke width that is left at zero pressure.
///
/// Without a minimum, a very light touch would draw an invisible line.
/// The value is a first guess for the pen spike and still has to be tuned on
/// real devices.
const MIN_WIDTH_FACTOR: f32 = 0.3;

/// How far the pen may lean before the line gets wider: about 40 degrees,
/// as 1.0 is lying flat. Up to here a pen is held for normal writing, which
/// should not change the line.
///
/// Like `MIN_WIDTH_FACTOR`, a first guess that is still to be tuned on
/// real devices.
const TILT_START: f32 = 0.45;

/// From this tilt on, about 80 degrees, the line is widest.
const TILT_FULL: f32 = 0.9;

/// How many times its width a pen line gets when the pen lies flat, like
/// the side of a pencil lead.
const MAX_TILT_FACTOR: f32 = 2.5;

/// Share of its width a fountain pen line keeps where it runs across the
/// nib, see `nib_factor`. A first guess, like `MIN_WIDTH_FACTOR`.
const THINNEST_NIB: f32 = 0.2;

/// Least tilt that turns the nib of a fountain pen fully. Below, the
/// direction of the lean is partly noise, so the nib turns only part of
/// the way from `UPRIGHT_NIB`, as much as the pen leans: the line does not
/// jump when the tilt wavers around a threshold.
const TILT_TURNING_NIB: f32 = 0.15;

/// Where the pen leans when it does not report a clear tilt: to the lower
/// right, towards a right hand, as y grows downwards. Its broad edge then
/// rises at 45 degrees, the usual nib: lines down to the right are wide,
/// lines up to the right thin.
const UPRIGHT_NIB: (f32, f32) = (
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
);

/// How far the pen leans at `point`; upright if the pen did not report it.
fn lean_of(point: &StrokePoint) -> (f32, f32) {
    point.tilt.unwrap_or((0.0, 0.0))
}

/// Width of `stroke` at `point`, where the direction of the line is not
/// known, as for a dot.
///
/// A pen stroke grows linearly from `MIN_WIDTH_FACTOR * stroke.width` at no
/// pressure to the full width at full pressure; pressure outside 0.0..=1.0
/// is clamped. A strongly tilted pen draws wider, see `tilt_factor`. A
/// fountain pen follows the pressure too, and has the full width of its
/// nib here. A highlighter, like a real marker, is always full width.
pub fn width_at(stroke: &Stroke, point: &StrokePoint) -> f32 {
    match stroke.brush {
        Brush::Highlighter => stroke.width,
        Brush::Pen => stroke.width * width_factor(point.pressure) * tilt_factor(lean_of(point)),
        Brush::Fountain => stroke.width * width_factor(point.pressure),
    }
}

/// Width of the round dot a stroke starts with at `point`, so it shows
/// before the pen moves: `width_at`, and for a fountain pen the thinnest
/// its nib draws, so the dot never sticks out where its line is thin.
pub fn dot_width(stroke: &Stroke, point: &StrokePoint) -> f32 {
    match stroke.brush {
        Brush::Fountain => width_at(stroke, point) * THINNEST_NIB,
        _ => width_at(stroke, point),
    }
}

/// Width of `stroke` on the piece from `a` to `b`: the mean of their
/// widths, and for a fountain pen as much as its nib leaves in that
/// direction, see `nib_factor`.
pub fn width_between(stroke: &Stroke, a: &StrokePoint, b: &StrokePoint) -> f32 {
    let mean = (width_at(stroke, a) + width_at(stroke, b)) / 2.0;
    match stroke.brush {
        Brush::Fountain => {
            let (a_lean, b_lean) = (lean_of(a), lean_of(b));
            let lean = ((a_lean.0 + b_lean.0) / 2.0, (a_lean.1 + b_lean.1) / 2.0);
            mean * nib_factor((b.x - a.x, b.y - a.y), lean)
        }
        _ => mean,
    }
}

/// The width of each point of `stroke`, given as `points`, such as its
/// smoothed curve: for a fountain pen the mean of the pieces next to it,
/// else `width_at`. For formats that keep one width per point.
///
/// A piece where the pen rested has no direction and is not drawn on
/// screen, so it does not count; a point with no other piece next to it
/// gets `dot_width`.
pub fn point_widths(stroke: &Stroke, points: &[StrokePoint]) -> Vec<f32> {
    if stroke.brush != Brush::Fountain {
        return points.iter().map(|point| width_at(stroke, point)).collect();
    }
    let pieces: Vec<Option<f32>> = points
        .windows(2)
        .map(|pair| {
            let moved = pair[0].x != pair[1].x || pair[0].y != pair[1].y;
            moved.then(|| width_between(stroke, &pair[0], &pair[1]))
        })
        .collect();
    (0..points.len())
        .map(|index| {
            let before = index.checked_sub(1).and_then(|before| pieces[before]);
            let after = pieces.get(index).copied().flatten();
            match (before, after) {
                (Some(before), Some(after)) => (before + after) / 2.0,
                (Some(one), None) | (None, Some(one)) => one,
                (None, None) => dot_width(stroke, &points[index]),
            }
        })
        .collect()
}

/// Share of its width a broad nib leaves on a line running in `direction`
/// while the pen leans towards `lean` (its tilt along x and y): all of it
/// along the lean, where the nib's broad edge sweeps across, and
/// `THINNEST_NIB` across it, and on a piece without direction, where the
/// pen rested. A pen standing nearly upright keeps the nib of
/// `UPRIGHT_NIB`. Which way along the lean does not matter.
///
/// Assumes that the tilt grows towards x and y as the pen's top leans
/// that way, as libinput reports it. Not verified on a tablet yet.
pub fn nib_factor(direction: (f32, f32), lean: (f32, f32)) -> f32 {
    let length = direction.0.hypot(direction.1);
    let lean_length = lean.0.hypot(lean.1);
    if !(length > 0.0 && length.is_finite()) {
        return THINNEST_NIB;
    }
    let (upright_x, upright_y) = UPRIGHT_NIB;
    let own = if lean_length > 0.0 && lean_length.is_finite() {
        (lean.0 / lean_length, lean.1 / lean_length)
    } else {
        UPRIGHT_NIB
    };
    // Only the line of the lean counts, not which way along it. Pointing
    // it the way of `UPRIGHT_NIB` keeps the two from cancelling out below.
    let own = if own.0 * upright_x + own.1 * upright_y < 0.0 {
        (-own.0, -own.1)
    } else {
        own
    };
    let share = if lean_length.is_finite() {
        (lean_length / TILT_TURNING_NIB).min(1.0)
    } else {
        0.0
    };
    let mixed = (
        upright_x + (own.0 - upright_x) * share,
        upright_y + (own.1 - upright_y) * share,
    );
    let mixed_length = mixed.0.hypot(mixed.1);
    let along = ((direction.0 * mixed.0 + direction.1 * mixed.1) / (length * mixed_length)).abs();
    THINNEST_NIB + (1.0 - THINNEST_NIB) * along.min(1.0)
}

/// How many times wider a pen line gets at `tilt`: one up to `TILT_START`,
/// growing evenly to `MAX_TILT_FACTOR` at `TILT_FULL` and staying there.
pub fn tilt_factor((x, y): (f32, f32)) -> f32 {
    let lean = x.hypot(y);
    if !lean.is_finite() {
        return 1.0;
    }
    let share = ((lean - TILT_START) / (TILT_FULL - TILT_START)).clamp(0.0, 1.0);
    1.0 + (MAX_TILT_FACTOR - 1.0) * share
}

/// `strokes` in the order they are drawn: layer by layer from the bottom,
/// and in each layer highlighters first, so they lie behind its ink;
/// otherwise in the order they were made.
pub fn drawing_order<'a>(strokes: impl IntoIterator<Item = &'a Stroke>) -> Vec<&'a Stroke> {
    let mut strokes: Vec<&Stroke> = strokes.into_iter().collect();
    // A stable sort keeps the order strokes were made in.
    strokes.sort_by_key(|stroke| (stroke.layer, stroke.brush != Brush::Highlighter));
    strokes
}

/// Share of its full width a pen stroke has at the given pressure, see
/// `width_at`.
pub fn width_factor(pressure: f32) -> f32 {
    let pressure = pressure.clamp(0.0, 1.0);
    MIN_WIDTH_FACTOR + (1.0 - MIN_WIDTH_FACTOR) * pressure
}

/// The pressure at which a pen stroke has `factor` of its full width: the
/// inverse of `width_factor`. Factors below the thinnest possible width
/// give no pressure, factors above one full pressure.
///
/// Used to carry widths over from apps that map pressure differently.
pub fn pressure_for_width_factor(factor: f32) -> f32 {
    ((factor - MIN_WIDTH_FACTOR) / (1.0 - MIN_WIDTH_FACTOR)).clamp(0.0, 1.0)
}

/// Longest piece of a smoothed curve, in the units of the points. Short
/// enough that the pieces look like a curve at the largest zoom.
const MAX_CURVE_STEP: f32 = 1.5;

/// Most pieces one curve between two samples is split into, so a very fast
/// stroke does not cost too much to draw.
const MAX_CURVE_PIECES: usize = 32;

/// Points along a smooth curve from `from` to `to`, both included.
///
/// The curve is a Catmull-Rom spline: it passes through every sample and
/// bends according to the neighbors `before` and `after`. At the start or
/// end of a stroke, pass `from` as `before` or `to` as `after`. Pressure,
/// time and tilt change evenly along the curve.
///
/// The samples themselves stay as the pen delivered them; only drawing uses
/// the curve, so smoothing adds no delay and loses no data.
pub fn curve(
    before: StrokePoint,
    from: StrokePoint,
    to: StrokePoint,
    after: StrokePoint,
) -> Vec<StrokePoint> {
    let length = ((to.x - from.x).powi(2) + (to.y - from.y).powi(2)).sqrt();
    let pieces = ((length / MAX_CURVE_STEP).ceil() as usize).clamp(1, MAX_CURVE_PIECES);
    (0..=pieces)
        .map(|step| {
            let t = step as f32 / pieces as f32;
            StrokePoint {
                x: catmull_rom(before.x, from.x, to.x, after.x, t),
                y: catmull_rom(before.y, from.y, to.y, after.y, t),
                pressure: from.pressure + (to.pressure - from.pressure) * t,
                time_ms: from.time_ms
                    + ((to.time_ms.saturating_sub(from.time_ms)) as f32 * t).round() as u32,
                tilt: blend_tilt(from.tilt, to.tilt, t),
            }
        })
        .collect()
}

/// The tilt `t` of the way from `from` to `to`. A point without tilt counts
/// as upright if the other one has some; with none on both there is none.
fn blend_tilt(from: Option<(f32, f32)>, to: Option<(f32, f32)>, t: f32) -> Option<(f32, f32)> {
    if from.is_none() && to.is_none() {
        return None;
    }
    let (from, to) = (from.unwrap_or((0.0, 0.0)), to.unwrap_or((0.0, 0.0)));
    Some((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t))
}

/// The smoothed curve of a stroke from the point before `index` to the one
/// at `index`, both included. The neighbors are the points around them;
/// the last point, whose next one is not known yet while writing, ends
/// straight. `index` must be at least 1.
pub fn curve_to(points: &[StrokePoint], index: usize) -> Vec<StrokePoint> {
    let before = points[index.saturating_sub(2)];
    let after = points.get(index + 1).copied().unwrap_or(points[index]);
    curve(before, points[index - 1], points[index], after)
}

/// All points along the smoothed curve through `points`, as drawn.
pub fn smoothed(points: &[StrokePoint]) -> Vec<StrokePoint> {
    let mut smoothed: Vec<StrokePoint> = points.first().copied().into_iter().collect();
    for index in 1..points.len() {
        // The first point of each curve is the last of the one before.
        smoothed.extend_from_slice(&curve_to(points, index)[1..]);
    }
    smoothed
}

/// One coordinate of a uniform Catmull-Rom spline between `p1` (t = 0) and
/// `p2` (t = 1).
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * (2.0 * p1
        + (p2 - p0) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3)
}

/// Longest piece of a shape's edge. Strokes are drawn as smooth curves
/// through their points; points this close keep edges straight and corners
/// sharp.
const SHAPE_STEP: f32 = 1.5;

/// Points the outline of an ellipse is made of.
const ELLIPSE_POINTS: usize = 72;

/// `stroke` with the line of `shape`: its points are drawn anew from the
/// shape, at full pressure. Width, color and layer stay.
pub fn reshaped(stroke: &Stroke, shape: Shape) -> Stroke {
    let mut stroke = stroke.clone();
    stroke.points = shape_points(shape.kind, shape.from, shape.to)
        .into_iter()
        .map(|(x, y)| StrokePoint {
            x,
            y,
            pressure: 1.0,
            time_ms: 0,
            tilt: None,
        })
        .collect();
    stroke.shape = Some(shape);
    stroke
}

/// The points of one stroke that draws `shape` from `from` to `to`. An
/// arrow runs from the shaft's start to the tip, along one side of the
/// head and back over the tip to the other side.
pub fn shape_points(shape: ShapeKind, from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    let corners = match shape {
        ShapeKind::Line => vec![from, to],
        ShapeKind::Arrow => {
            let length = (to.0 - from.0).hypot(to.1 - from.1);
            let head = (length * 0.25).clamp(4.0, 16.0);
            let angle = (from.1 - to.1).atan2(from.0 - to.0);
            let side = |turn: f32| {
                (
                    to.0 + head * (angle + turn).cos(),
                    to.1 + head * (angle + turn).sin(),
                )
            };
            let spread = std::f32::consts::FRAC_PI_6;
            vec![from, to, side(spread), to, side(-spread)]
        }
        ShapeKind::Rectangle => vec![from, (to.0, from.1), to, (from.0, to.1), from],
        ShapeKind::Ellipse => {
            let center = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            let radii = ((to.0 - from.0).abs() / 2.0, (to.1 - from.1).abs() / 2.0);
            return (0..=ELLIPSE_POINTS)
                .map(|step| {
                    let angle = std::f32::consts::TAU * step as f32 / ELLIPSE_POINTS as f32;
                    (
                        center.0 + radii.0 * angle.cos(),
                        center.1 + radii.1 * angle.sin(),
                    )
                })
                .collect();
        }
    };
    let mut points = vec![corners[0]];
    for pair in corners.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let pieces = ((bx - ax).hypot(by - ay) / SHAPE_STEP).ceil().max(1.0) as usize;
        points.extend((1..=pieces).map(|piece| {
            let t = piece as f32 / pieces as f32;
            (ax + (bx - ax) * t, ay + (by - ay) * t)
        }));
    }
    points
}

/// Whether a circle at (`x`, `y`) with `radius` touches the line of
/// `stroke`, including the line's width. Used by the eraser.
pub fn hits(stroke: &Stroke, x: f32, y: f32, radius: f32) -> bool {
    let touches = |a: StrokePoint, b: StrokePoint| {
        let half_width = width_between(stroke, &a, &b) / 2.0;
        distance_to_segment(x, y, a, b) <= radius + half_width
    };
    match stroke.points.as_slice() {
        [] => false,
        [only] => touches(*only, *only),
        points => points.windows(2).any(|pair| touches(pair[0], pair[1])),
    }
}

/// Distance from (`x`, `y`) to the straight line between `a` and `b`.
fn distance_to_segment(x: f32, y: f32, a: StrokePoint, b: StrokePoint) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_squared = dx * dx + dy * dy;
    // How far along the segment the closest point lies, from 0.0 at `a` to
    // 1.0 at `b`. A segment of length zero is just the point `a`.
    let t = if length_squared == 0.0 {
        0.0
    } else {
        (((x - a.x) * dx + (y - a.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    let (closest_x, closest_y) = (a.x + t * dx, a.y + t * dy);
    ((x - closest_x).powi(2) + (y - closest_y).powi(2)).sqrt()
}

/// Whether a lasso drawn as the closed loop `lasso` captures `stroke`:
/// more than half of the stroke's points lie inside the loop. A loosely
/// drawn lasso then still catches a word, while a stroke that only crosses
/// the loop stays out.
pub fn lasso_captures(stroke: &Stroke, lasso: &[(f32, f32)]) -> bool {
    let inside = stroke
        .points
        .iter()
        .filter(|point| contains(lasso, point.x, point.y))
        .count();
    !stroke.points.is_empty() && inside * 2 > stroke.points.len()
}

/// Whether a lasso drawn as the closed loop `lasso` captures a text box
/// with `bounds`: its middle lies inside the loop.
pub fn lasso_captures_area(bounds: Bounds, lasso: &[(f32, f32)]) -> bool {
    let middle_x = (bounds.min_x + bounds.max_x) / 2.0;
    let middle_y = (bounds.min_y + bounds.max_y) / 2.0;
    contains(lasso, middle_x, middle_y)
}

/// Whether (`x`, `y`) lies inside the closed loop `polygon`.
///
/// Counts how often a ray from the point to the right crosses the loop;
/// an odd count means inside. Works for loops that cross themselves too.
fn contains(polygon: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut previous = match polygon.last() {
        Some(&point) => point,
        None => return false,
    };
    for &(px, py) in polygon {
        let (qx, qy) = previous;
        if (py > y) != (qy > y) && x < (qx - px) * (y - py) / (qy - py) + px {
            inside = !inside;
        }
        previous = (px, py);
    }
    inside
}

/// A rectangle on the page, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl Bounds {
    /// The rectangle moved and scaled by `transform`.
    pub fn transformed(&self, transform: &Transform) -> Bounds {
        let (min_x, min_y) = transform.point(self.min_x, self.min_y);
        let (max_x, max_y) = transform.point(self.max_x, self.max_y);
        Bounds {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.min_x..=self.max_x).contains(&x) && (self.min_y..=self.max_y).contains(&y)
    }

    /// The smallest rectangle around both.
    pub fn union(self, other: Bounds) -> Bounds {
        Bounds {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }
}

/// The smallest rectangle around the lines of `strokes`, including their
/// width, or `None` if there are no points.
pub fn bounds<'a>(strokes: impl IntoIterator<Item = &'a Stroke>) -> Option<Bounds> {
    let mut result: Option<Bounds> = None;
    for stroke in strokes {
        let half_width = stroke.width / 2.0;
        for point in &stroke.points {
            let around = Bounds {
                min_x: point.x - half_width,
                min_y: point.y - half_width,
                max_x: point.x + half_width,
                max_y: point.y + half_width,
            };
            result = Some(result.map_or(around, |bounds| bounds.union(around)));
        }
    }
    result
}

/// The smallest rectangle around `strokes`, `images` and `texts`, or `None`
/// if there is nothing. Each text box comes with the height its layout has, which
/// is up to the `text` crate.
pub fn content_bounds<'a>(
    strokes: impl IntoIterator<Item = &'a Stroke>,
    images: impl IntoIterator<Item = &'a ImageBox>,
    texts: impl IntoIterator<Item = (&'a TextBox, f32)>,
) -> Option<Bounds> {
    let images = images.into_iter().map(|image| {
        let corners = image.corners();
        let xs = corners.map(|corner| corner.0);
        let ys = corners.map(|corner| corner.1);
        Bounds {
            min_x: xs.into_iter().fold(f32::MAX, f32::min),
            min_y: ys.into_iter().fold(f32::MAX, f32::min),
            max_x: xs.into_iter().fold(f32::MIN, f32::max),
            max_y: ys.into_iter().fold(f32::MIN, f32::max),
        }
    });
    let texts = texts.into_iter().map(|(text, height)| Bounds {
        min_x: text.x,
        min_y: text.y,
        max_x: text.x + text.width,
        max_y: text.y + height,
    });
    bounds(strokes)
        .into_iter()
        .chain(images)
        .chain(texts)
        .reduce(Bounds::union)
}

/// Room around the content of an endless page when it is exported, in
/// points: about 1 cm.
const EXPORT_MARGIN: f32 = 28.0;

/// The part of `page` to export, as its top left corner and size: a page
/// that is not endless whole; an endless page around what lies on its
/// shown `layers`, with a margin, and at most `PageSize::MAX_SIDE` large.
/// An endless page with nothing shown on it is exported as it is laid out.
/// `text_height` tells how tall a text box is, which is up to the `text`
/// crate.
pub fn export_area(
    page: &Page,
    layers: &[Layer],
    text_height: impl Fn(&TextBox) -> f32,
) -> ((f32, f32), PageSize) {
    let shown = |layer: usize| kritzel_core::shown(layers, layer);
    let strokes = page.strokes.iter().filter(|stroke| shown(stroke.layer));
    let texts = page
        .texts
        .iter()
        .filter(|text| shown(text.layer))
        .map(|text| (text, text_height(text)));
    let images = page.images.iter();
    let content = content_bounds(strokes, images, texts);
    let Some(content) = content.filter(|_| page.endless) else {
        return (page.origin, page.size);
    };
    let side = |min: f32, max: f32| (max - min + 2.0 * EXPORT_MARGIN).min(PageSize::MAX_SIDE);
    let origin = (content.min_x - EXPORT_MARGIN, content.min_y - EXPORT_MARGIN);
    let size = PageSize {
        width: side(content.min_x, content.max_x),
        height: side(content.min_y, content.max_y),
    };
    (origin, size)
}

/// Groups the pen strokes among `strokes` into lines of handwriting, top
/// to bottom, as indices into `strokes`. Highlighter strokes are left out.
///
/// A stroke joins the line above it when their heights overlap by at least
/// half of the smaller one; otherwise it starts a new line. Columns side by
/// side end up in one line, and so does a dot or accent written high above
/// a line of small letters only. Good enough for the recognition spike
/// (roadmap E12.1); recognition itself needs better grouping.
pub fn lines(strokes: &[Stroke]) -> Vec<Vec<usize>> {
    let mut spans: Vec<(usize, Bounds)> = strokes
        .iter()
        .enumerate()
        .filter(|(_, stroke)| stroke.brush == Brush::Pen)
        .filter_map(|(index, stroke)| Some((index, bounds([stroke])?)))
        .collect();
    spans.sort_by(|(_, a), (_, b)| (a.min_y + a.max_y).total_cmp(&(b.min_y + b.max_y)));
    let mut lines: Vec<(Vec<usize>, f32, f32)> = Vec::new();
    for (index, span) in spans {
        if let Some((members, top, bottom)) = lines.last_mut() {
            let overlap = bottom.min(span.max_y) - top.max(span.min_y);
            let smaller = (*bottom - *top).min(span.max_y - span.min_y);
            if overlap >= smaller / 2.0 {
                members.push(index);
                *top = top.min(span.min_y);
                *bottom = bottom.max(span.max_y);
                continue;
            }
        }
        lines.push((vec![index], span.min_y, span.max_y));
    }
    lines
        .into_iter()
        .map(|(mut members, _, _)| {
            members.sort_unstable();
            members
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kritzel_core::Color;

    #[test]
    fn content_bounds_hold_strokes_and_text_boxes() {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        stroke.push(StrokePoint {
            x: -50.0,
            y: 10.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: Some((0.0, 0.0)),
        });
        let text = TextBox {
            x: 100.0,
            y: 20.0,
            width: 80.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: String::from("Hi"),
            layer: 0,
        };
        let bounds = content_bounds([&stroke], [], [(&text, 30.0)]).unwrap();
        assert_eq!(
            bounds,
            Bounds {
                min_x: -51.0,
                min_y: 9.0,
                max_x: 180.0,
                max_y: 50.0,
            }
        );
        assert_eq!(content_bounds([], [], []), None);
    }

    #[test]
    fn an_endless_page_is_exported_around_its_shown_content() {
        let mut page = Page::new(PageSize::A4);
        page.endless = true;
        page.origin = (-2_000.0, -2_000.0);
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for (x, y) in [(-100.0, -50.0), (100.0, 50.0)] {
            stroke.push(StrokePoint {
                x,
                y,
                pressure: 1.0,
                time_ms: 0,
                tilt: Some((0.0, 0.0)),
            });
        }
        page.strokes.push(stroke.clone());
        stroke.layer = 1;
        page.strokes.push(Stroke {
            points: vec![StrokePoint {
                x: 5_000.0,
                y: 5_000.0,
                pressure: 1.0,
                time_ms: 0,
                tilt: Some((0.0, 0.0)),
            }],
            ..stroke
        });
        let hidden = Layer {
            name: None,
            visible: false,
        };
        let layers = [Layer::default(), hidden];
        let (origin, size) = export_area(&page, &layers, |_| 0.0);
        assert_eq!(origin, (-101.0 - EXPORT_MARGIN, -51.0 - EXPORT_MARGIN));
        assert_eq!(size.width, 202.0 + 2.0 * EXPORT_MARGIN);
        assert_eq!(size.height, 102.0 + 2.0 * EXPORT_MARGIN);
    }

    #[test]
    fn a_page_that_is_not_endless_is_exported_whole() {
        let mut page = Page::new(PageSize::A4);
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        stroke.push(StrokePoint {
            x: 10.0,
            y: 10.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: Some((0.0, 0.0)),
        });
        page.strokes.push(stroke);
        let area = export_area(&page, &[Layer::default()], |_| 0.0);
        assert_eq!(area, ((0.0, 0.0), PageSize::A4));
    }

    #[test]
    fn upper_layers_come_last_and_highlighters_first_in_each_layer() {
        let stroke = |layer, brush| {
            let mut stroke = Stroke::new(4.0, Color::BLACK);
            stroke.layer = layer;
            stroke.brush = brush;
            stroke
        };
        let upper_pen = stroke(1, Brush::Pen);
        let lower_pen = stroke(0, Brush::Pen);
        let upper_highlighter = stroke(1, Brush::Highlighter);
        let lower_highlighter = stroke(0, Brush::Highlighter);

        let order = drawing_order([
            &upper_pen,
            &lower_pen,
            &upper_highlighter,
            &lower_highlighter,
        ]);
        let expected = [
            &lower_highlighter,
            &lower_pen,
            &upper_highlighter,
            &upper_pen,
        ];
        assert!(order.iter().zip(expected).all(|(a, b)| std::ptr::eq(*a, b)));
    }

    #[test]
    fn full_pressure_gives_full_width() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(width_at(&stroke, &pressed(1.0)), 4.0);
    }

    #[test]
    fn harder_pressure_gives_wider_line() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert!(width_at(&stroke, &pressed(0.8)) > width_at(&stroke, &pressed(0.2)));
    }

    #[test]
    fn no_pressure_still_gives_visible_line() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(width_at(&stroke, &pressed(0.0)), 4.0 * MIN_WIDTH_FACTOR);
    }

    #[test]
    fn shapes_pass_through_their_corners() {
        let rectangle = shape_points(ShapeKind::Rectangle, (0.0, 0.0), (30.0, 20.0));
        for corner in [(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)] {
            assert!(rectangle.contains(&corner));
        }
        assert_eq!(rectangle.first(), rectangle.last());
        // Edges are split into short pieces.
        assert!(rectangle.windows(2).all(|pair| {
            (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1) <= SHAPE_STEP + 1e-4
        }));

        let ellipse = shape_points(ShapeKind::Ellipse, (0.0, 0.0), (40.0, 20.0));
        assert!(ellipse.iter().all(|&(x, y)| {
            let (dx, dy) = ((x - 20.0) / 20.0, (y - 10.0) / 10.0);
            (dx * dx + dy * dy - 1.0).abs() < 1e-3
        }));

        let arrow = shape_points(ShapeKind::Arrow, (0.0, 0.0), (100.0, 0.0));
        assert_eq!(
            arrow.iter().filter(|&&point| point == (100.0, 0.0)).count(),
            2
        );
    }

    #[test]
    fn reshaping_redraws_the_points_and_keeps_the_look() {
        let mut stroke = Stroke::new(3.0, Color::rgb(1, 2, 3));
        stroke.layer = 2;
        let shape = Shape {
            kind: ShapeKind::Line,
            from: (0.0, 0.0),
            to: (10.0, 0.0),
        };
        let line = reshaped(&stroke, shape);
        let longer = reshaped(
            &line,
            Shape {
                to: (20.0, 5.0),
                ..shape
            },
        );
        assert_eq!(longer.shape.unwrap().to, (20.0, 5.0));
        assert_eq!(longer.points.last().map(|p| (p.x, p.y)), Some((20.0, 5.0)));
        assert_eq!(
            (longer.width, longer.color, longer.layer),
            (3.0, stroke.color, 2)
        );
    }

    #[test]
    fn smoothed_curve_passes_through_every_sample() {
        let points: Vec<StrokePoint> = [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0)]
            .map(|(x, y)| StrokePoint {
                x,
                y,
                pressure: 1.0,
                time_ms: 0,
                tilt: None,
            })
            .to_vec();
        let smoothed = smoothed(&points);
        assert!(smoothed.len() > points.len());
        for point in &points {
            assert!(smoothed.contains(point));
        }
        assert!(super::smoothed(&[]).is_empty());
    }

    #[test]
    fn width_factor_and_pressure_are_inverse() {
        for pressure in [0.0, 0.25, 0.5, 1.0] {
            let factor = width_factor(pressure);
            assert!((pressure_for_width_factor(factor) - pressure).abs() < 1e-6);
        }
        assert_eq!(pressure_for_width_factor(0.0), 0.0);
        assert_eq!(pressure_for_width_factor(2.0), 1.0);
    }

    #[test]
    fn pressure_out_of_range_is_clamped() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        assert_eq!(
            width_at(&stroke, &pressed(1.5)),
            width_at(&stroke, &pressed(1.0))
        );
        assert_eq!(
            width_at(&stroke, &pressed(-0.5)),
            width_at(&stroke, &pressed(0.0))
        );
    }

    /// A horizontal stroke from (0, 0) to (10, 0), 2 wide at full pressure.
    fn line() -> Stroke {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for x in [0.0, 10.0] {
            stroke.push(StrokePoint {
                x,
                y: 0.0,
                pressure: 1.0,
                time_ms: 0,
                tilt: None,
            });
        }
        stroke
    }

    #[test]
    fn eraser_on_the_line_hits() {
        assert!(hits(&line(), 5.0, 0.0, 0.5));
    }

    #[test]
    fn line_width_counts() {
        // 1.0 is half the line width, 0.5 the eraser radius.
        assert!(hits(&line(), 5.0, 1.4, 0.5));
        assert!(!hits(&line(), 5.0, 1.6, 0.5));
    }

    #[test]
    fn beyond_the_end_is_measured_to_the_end_point() {
        assert!(hits(&line(), 11.0, 0.0, 0.5));
        assert!(!hits(&line(), 12.0, 0.0, 0.5));
    }

    #[test]
    fn single_point_stroke_can_be_hit() {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        stroke.push(StrokePoint {
            x: 3.0,
            y: 3.0,
            pressure: 1.0,
            time_ms: 0,
            tilt: None,
        });
        assert!(hits(&stroke, 3.0, 4.0, 0.5));
        assert!(!hits(&stroke, 3.0, 5.0, 0.5));
    }

    #[test]
    fn empty_stroke_is_never_hit() {
        assert!(!hits(&Stroke::new(2.0, Color::BLACK), 0.0, 0.0, 10.0));
    }

    #[test]
    fn highlighter_ignores_pressure() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Highlighter;
        assert_eq!(width_at(&stroke, &pressed(0.1)), 10.0);
    }

    #[test]
    fn a_pen_held_for_writing_keeps_its_width() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        let leaning = StrokePoint {
            tilt: Some((0.3, 0.2)),
            ..pressed(1.0)
        };
        assert_eq!(width_at(&stroke, &leaning), 4.0);
    }

    #[test]
    fn a_pen_lying_flat_draws_wider() {
        let stroke = Stroke::new(4.0, Color::BLACK);
        let flat = StrokePoint {
            tilt: Some((0.0, -1.0)),
            ..pressed(1.0)
        };
        let half = StrokePoint {
            tilt: Some((0.0, (TILT_START + TILT_FULL) / 2.0)),
            ..pressed(1.0)
        };
        assert_eq!(width_at(&stroke, &flat), 4.0 * MAX_TILT_FACTOR);
        assert!(width_at(&stroke, &half) > 4.0);
        assert!(width_at(&stroke, &half) < width_at(&stroke, &flat));
        let mut highlighter = stroke.clone();
        highlighter.brush = Brush::Highlighter;
        assert_eq!(width_at(&highlighter, &flat), 4.0);
    }

    #[test]
    fn a_fountain_pen_is_wide_along_its_lean_and_thin_across() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Fountain;
        // Leaning to the right, as far as for normal writing.
        let leaning = |x: f32, y: f32| StrokePoint {
            tilt: Some((0.5, 0.0)),
            ..at(x, y)
        };
        let along = width_between(&stroke, &leaning(0.0, 0.0), &leaning(5.0, 0.0));
        let across = width_between(&stroke, &leaning(0.0, 0.0), &leaning(0.0, 5.0));
        assert_eq!(along, width_at(&stroke, &leaning(0.0, 0.0)));
        assert!((across - along * THINNEST_NIB).abs() < 1e-5);
        // Its tilt does not widen it as it widens the pen.
        let flat = StrokePoint {
            tilt: Some((1.0, 0.0)),
            ..pressed(1.0)
        };
        assert_eq!(width_at(&stroke, &flat), 10.0);
    }

    #[test]
    fn a_fountain_pen_starts_no_wider_than_its_line() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Fountain;
        // Up to the right, across the usual nib: its thinnest line.
        let thin = width_between(&stroke, &at(0.0, 0.0), &at(5.0, -5.0));
        assert!(dot_width(&stroke, &at(0.0, 0.0)) <= thin + 1e-5);
        stroke.brush = Brush::Pen;
        assert_eq!(
            dot_width(&stroke, &at(0.0, 0.0)),
            width_at(&stroke, &at(0.0, 0.0))
        );
    }

    #[test]
    fn where_a_fountain_pen_rests_it_stays_thin() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Fountain;
        // Up to the right, across the usual nib, with a rest in between.
        let points = [at(0.0, 0.0), at(5.0, -5.0), at(5.0, -5.0), at(10.0, -10.0)];
        let thin = width_between(&stroke, &points[0], &points[1]);
        for width in point_widths(&stroke, &points) {
            assert!((width - thin).abs() < 1e-5, "{width} instead of {thin}");
        }
        // The eraser does not reach further at the rest than elsewhere.
        stroke.points = points.to_vec();
        let beside = thin / 2.0 + 0.5;
        assert!(!hits(&stroke, 5.0 + beside, -5.0 + beside, 0.0));
    }

    #[test]
    fn the_nib_turns_smoothly_as_the_pen_starts_to_lean() {
        // A left hand leans the pen to the lower left: across the usual nib.
        let lean = |amount: f32| (-amount, amount);
        let down_right = (1.0, 1.0);
        let mut previous = nib_factor(down_right, lean(0.0));
        for step in 1..=40 {
            let factor = nib_factor(down_right, lean(step as f32 * 0.005));
            assert!((factor - previous).abs() < 0.1, "jumps at step {step}");
            previous = factor;
        }
        assert!((previous - THINNEST_NIB).abs() < 1e-5);
    }

    #[test]
    fn an_upright_fountain_pen_keeps_the_usual_nib() {
        let upright = (0.0, 0.0);
        let down_right = nib_factor((1.0, 1.0), upright);
        let up_right = nib_factor((1.0, -1.0), upright);
        assert!((down_right - 1.0).abs() < 1e-5);
        assert!((up_right - THINNEST_NIB).abs() < 1e-5);
        // Which way along the lean does not matter.
        assert_eq!(nib_factor((-1.0, -1.0), upright), down_right);
    }

    #[test]
    fn point_widths_follow_the_pieces_beside_each_point() {
        let mut stroke = Stroke::new(10.0, Color::BLACK);
        stroke.brush = Brush::Fountain;
        let points = [at(0.0, 0.0), at(5.0, 5.0), at(10.0, 0.0)];
        let widths = point_widths(&stroke, &points);
        let first = width_between(&stroke, &points[0], &points[1]);
        let second = width_between(&stroke, &points[1], &points[2]);
        assert_eq!(widths, [first, (first + second) / 2.0, second]);
        stroke.brush = Brush::Pen;
        assert_eq!(
            point_widths(&stroke, &points),
            [width_at(&stroke, &points[0]); 3]
        );
    }

    /// A point at (0, 0) with `pressure` and the pen upright.
    fn pressed(pressure: f32) -> StrokePoint {
        StrokePoint {
            pressure,
            ..at(0.0, 0.0)
        }
    }

    fn at(x: f32, y: f32) -> StrokePoint {
        StrokePoint {
            x,
            y,
            pressure: 0.5,
            time_ms: 0,
            tilt: None,
        }
    }

    #[test]
    fn curve_starts_and_ends_at_the_samples() {
        let points = curve(at(0.0, 0.0), at(10.0, 0.0), at(20.0, 10.0), at(30.0, 10.0));
        assert_eq!(points.first(), Some(&at(10.0, 0.0)));
        assert_eq!(points.last(), Some(&at(20.0, 10.0)));
    }

    #[test]
    fn curve_on_a_straight_line_stays_straight() {
        let points = curve(at(0.0, 0.0), at(10.0, 0.0), at(20.0, 0.0), at(30.0, 0.0));
        assert!(points.iter().all(|point| point.y == 0.0));
    }

    #[test]
    fn curve_bends_towards_its_neighbors() {
        // Going up and coming back down: the middle of the curve between
        // the two upper samples lies above them, not on the straight chord.
        let points = curve(at(0.0, 0.0), at(10.0, 10.0), at(20.0, 10.0), at(30.0, 0.0));
        let middle = points[points.len() / 2];
        assert!(middle.y > 10.0);
    }

    #[test]
    fn long_curves_are_split_into_short_pieces() {
        let points = curve(at(0.0, 0.0), at(0.0, 0.0), at(15.0, 0.0), at(15.0, 0.0));
        assert_eq!(points.len(), 11);
    }

    #[test]
    fn pressure_changes_evenly() {
        let mut to = at(3.0, 0.0);
        to.pressure = 1.0;
        let mut from = at(0.0, 0.0);
        from.pressure = 0.0;
        let points = curve(from, from, to, to);
        assert_eq!(points[1].pressure, 0.5);
    }

    /// A square lasso from (0, 0) to (10, 10).
    const SQUARE: [(f32, f32); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];

    fn stroke_through(points: &[(f32, f32)]) -> Stroke {
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for &(x, y) in points {
            stroke.push(at(x, y));
        }
        stroke
    }

    #[test]
    fn lasso_captures_a_stroke_inside() {
        let stroke = stroke_through(&[(2.0, 2.0), (5.0, 5.0), (8.0, 3.0)]);
        assert!(lasso_captures(&stroke, &SQUARE));
    }

    #[test]
    fn lasso_captures_a_stroke_mostly_inside() {
        let stroke = stroke_through(&[(2.0, 2.0), (5.0, 5.0), (12.0, 5.0)]);
        assert!(lasso_captures(&stroke, &SQUARE));
    }

    #[test]
    fn lasso_leaves_a_stroke_mostly_outside() {
        let stroke = stroke_through(&[(5.0, 5.0), (15.0, 5.0), (20.0, 5.0)]);
        assert!(!lasso_captures(&stroke, &SQUARE));
    }

    #[test]
    fn bounds_include_the_line_width() {
        let stroke = stroke_through(&[(2.0, 3.0), (8.0, 5.0)]);
        let bounds = bounds([&stroke]).unwrap();
        assert_eq!(
            bounds,
            Bounds {
                min_x: 1.0,
                min_y: 2.0,
                max_x: 9.0,
                max_y: 6.0
            }
        );
        assert!(bounds.contains(5.0, 4.0));
        assert!(!bounds.contains(10.0, 4.0));
    }

    #[test]
    fn no_strokes_have_no_bounds() {
        assert_eq!(bounds([]), None);
    }

    /// A pen stroke from (x, y) to (x + 10, y + height).
    fn word(x: f32, y: f32, height: f32) -> Stroke {
        let mut stroke = Stroke::new(1.0, Color::BLACK);
        for (x, y) in [(x, y), (x + 10.0, y + height)] {
            stroke.points.push(StrokePoint {
                x,
                y,
                pressure: 0.5,
                time_ms: 0,
                tilt: None,
            });
        }
        stroke
    }

    #[test]
    fn strokes_side_by_side_form_one_line() {
        let strokes = [word(0.0, 100.0, 10.0), word(20.0, 102.0, 10.0)];
        assert_eq!(lines(&strokes), [vec![0, 1]]);
    }

    #[test]
    fn lines_are_found_top_to_bottom() {
        let strokes = [
            word(0.0, 200.0, 10.0),
            word(0.0, 100.0, 10.0),
            word(30.0, 201.0, 10.0),
        ];
        assert_eq!(lines(&strokes), [vec![1], vec![0, 2]]);
    }

    #[test]
    fn a_dot_above_a_letter_stays_in_its_line() {
        // A tall letter and the dot of an i next to it.
        let strokes = [word(0.0, 100.0, 14.0), word(12.0, 101.0, 1.0)];
        assert_eq!(lines(&strokes), [vec![0, 1]]);
    }

    #[test]
    fn highlighter_strokes_are_no_handwriting() {
        let mut marker = word(0.0, 100.0, 10.0);
        marker.brush = Brush::Highlighter;
        assert!(lines(&[marker]).is_empty());
    }
}
