//! Moving and scaling what lies on a page.

use crate::{ImageBox, Stroke, TextBox};

/// Scaling about a point, then moving: how a selection is moved and
/// resized. Lines and text grow with the scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// The point that stays in place while scaling, in points.
    pub about: (f32, f32),
    /// Greater than zero and finite, see `is_valid`: the caller keeps a
    /// resize handle from passing the point it scales about. `stroke` and
    /// `text` panic otherwise, since the result could not be saved and
    /// loaded.
    pub scale: f32,
    /// How far everything moves after scaling, in points.
    pub offset: (f32, f32),
}

impl Transform {
    /// Moving by `offset`, without scaling.
    pub fn moving(offset: (f32, f32)) -> Self {
        Self {
            about: (0.0, 0.0),
            scale: 1.0,
            offset,
        }
    }

    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let (ax, ay) = self.about;
        (
            ax + (x - ax) * self.scale + self.offset.0,
            ay + (y - ay) * self.scale + self.offset.1,
        )
    }

    pub fn stroke(&self, stroke: &Stroke) -> Stroke {
        self.check_scale();
        let mut stroke = stroke.clone();
        stroke.width *= self.scale;
        for point in &mut stroke.points {
            (point.x, point.y) = self.point(point.x, point.y);
        }
        if let Some(shape) = &mut stroke.shape {
            shape.from = self.point(shape.from.0, shape.from.1);
            shape.to = self.point(shape.to.0, shape.to.1);
        }
        stroke
    }

    /// The picture moved and scaled: its middle moves like a point and its
    /// size grows. It keeps its angle.
    pub fn image(&self, image: &ImageBox) -> ImageBox {
        self.check_scale();
        let (width, height) = (image.width * self.scale, image.height * self.scale);
        let (center_x, center_y) = self.point(image.center().0, image.center().1);
        ImageBox {
            x: center_x - width / 2.0,
            y: center_y - height / 2.0,
            width,
            height,
            ..image.clone()
        }
    }

    /// The text box moved and scaled: its corner, width and text size.
    /// The text size stays within `TextBox::SIZES`. Where that limits it,
    /// the width grows only as much as the text size, so the lines break
    /// in the same places; the box then fills less or more of the scaled
    /// selection.
    pub fn text(&self, text: &TextBox) -> TextBox {
        self.check_scale();
        let (x, y) = self.point(text.x, text.y);
        let (smallest, largest) = (*TextBox::SIZES.start(), *TextBox::SIZES.end());
        let size = (text.size * self.scale).clamp(smallest, largest);
        TextBox {
            x,
            y,
            width: text.width * size / text.size,
            size,
            ..text.clone()
        }
    }

    /// Whether every number is finite and the scale greater than zero.
    pub fn is_valid(&self) -> bool {
        let (ax, ay) = self.about;
        let (ox, oy) = self.offset;
        [ax, ay, ox, oy, self.scale].iter().all(|n| n.is_finite()) && self.scale > 0.0
    }

    fn check_scale(&self) {
        assert!(self.is_valid(), "{self:?} is not a valid transform");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, StrokePoint};

    #[test]
    fn a_transform_scales_about_its_point_then_moves() {
        let transform = Transform {
            about: (10.0, 10.0),
            scale: 2.0,
            offset: (5.0, 0.0),
        };
        assert_eq!(transform.point(10.0, 10.0), (15.0, 10.0));
        assert_eq!(transform.point(20.0, 15.0), (35.0, 20.0));
        let mut stroke = Stroke::new(3.0, Color::BLACK);
        stroke.push(StrokePoint {
            x: 20.0,
            y: 15.0,
            pressure: 0.5,
            time_ms: 7,
            tilt: Some((0.0, 0.0)),
        });
        let scaled = transform.stroke(&stroke);
        assert_eq!(scaled.width, 6.0);
        assert_eq!((scaled.points[0].x, scaled.points[0].y), (35.0, 20.0));
        assert_eq!(scaled.points[0].pressure, 0.5);

        let text = TextBox {
            x: 10.0,
            y: 10.0,
            width: 100.0,
            size: 100.0,
            markdown: String::from("Hi"),
            layer: 0,
        };
        let scaled = transform.text(&text);
        assert_eq!((scaled.x, scaled.y), (15.0, 10.0));
        // The text size stops at the largest; the width grows as much.
        assert_eq!(scaled.size, *TextBox::SIZES.end());
        assert_eq!(scaled.width, 144.0);
    }

    #[test]
    fn a_transform_needs_finite_numbers_and_a_positive_scale() {
        let moving = Transform::moving((1.0, 2.0));
        assert!(moving.is_valid());
        assert!(
            !Transform {
                scale: 0.0,
                ..moving
            }
            .is_valid()
        );
        assert!(
            !Transform {
                scale: -1.0,
                ..moving
            }
            .is_valid()
        );
        assert!(
            !Transform {
                offset: (f32::NAN, 0.0),
                ..moving
            }
            .is_valid()
        );
        assert!(
            !Transform {
                about: (f32::INFINITY, 0.0),
                ..moving
            }
            .is_valid()
        );
    }
}
