//! Cursors that preview the tool: a dot in the pen's color and width, or a
//! ring the size of the eraser.

use adw::gtk::{gdk, glib};
use kritzel_core::Color;

/// Gray of the thin ring around every cursor, so it stays visible on white
/// paper and on light colors.
const OUTLINE: [u8; 4] = [128, 128, 128, 200];

/// Cursors smaller than this would be hard to see; in logical pixels.
const MIN_DIAMETER: f64 = 3.0;

/// What a cursor shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A filled dot, like the stroke the pen will draw.
    Dot(Color),
    /// An empty ring, like the area the eraser removes.
    Ring,
}

/// Creates a cursor of `shape` that is `diameter` logical pixels wide, with
/// its hot spot in the middle.
pub fn new(shape: Shape, diameter: f64) -> gdk::Cursor {
    let (size, pixels) = pixels(shape, diameter.max(MIN_DIAMETER));
    let texture = gdk::MemoryTexture::new(
        size as i32,
        size as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(pixels),
        size * 4,
    );
    let center = (size / 2) as i32;
    gdk::Cursor::from_texture(&texture, center, center, None)
}

/// The cursor image as premultiplied RGBA, row by row, and its side length.
///
/// The edges are smoothed: each pixel is covered by the share of the shape
/// that falls into it, estimated from its distance to the center.
fn pixels(shape: Shape, diameter: f64) -> (usize, Vec<u8>) {
    let radius = diameter / 2.0;
    // One pixel of room on each side for the outline.
    let size = diameter.ceil() as usize + 2;
    let center = size as f64 / 2.0;
    let mut pixels = vec![0; size * size * 4];
    for row in 0..size {
        for column in 0..size {
            let dx = column as f64 + 0.5 - center;
            let dy = row as f64 + 0.5 - center;
            let distance = (dx * dx + dy * dy).sqrt();
            // How much of the pixel lies inside the shape, and inside the
            // one pixel wide ring just outside it.
            let inside = (radius - distance + 0.5).clamp(0.0, 1.0);
            let ring = (radius + 1.0 - distance + 0.5).clamp(0.0, 1.0) - inside;

            let fill = match shape {
                Shape::Dot(color) => [color.red, color.green, color.blue, 255],
                Shape::Ring => [0, 0, 0, 0],
            };
            let pixel = over(scale(OUTLINE, ring), scale(fill, inside));
            let start = (row * size + column) * 4;
            pixels[start..start + 4].copy_from_slice(&pixel);
        }
    }
    (size, pixels)
}

/// `color` with its alpha multiplied by `coverage`, premultiplied.
fn scale(color: [u8; 4], coverage: f64) -> [u8; 4] {
    let alpha = f64::from(color[3]) / 255.0 * coverage;
    let channel = |value: u8| (f64::from(value) * alpha).round() as u8;
    [
        channel(color[0]),
        channel(color[1]),
        channel(color[2]),
        (alpha * 255.0).round() as u8,
    ]
}

/// Premultiplied `top` drawn over premultiplied `bottom`.
fn over(bottom: [u8; 4], top: [u8; 4]) -> [u8; 4] {
    let rest = 1.0 - f64::from(top[3]) / 255.0;
    std::array::from_fn(|i| (f64::from(top[i]) + f64::from(bottom[i]) * rest).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(size: usize, pixels: &[u8], column: usize, row: usize) -> [u8; 4] {
        let start = (row * size + column) * 4;
        pixels[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn dot_is_filled_with_its_color() {
        let red = Color::rgb(255, 0, 0);
        let (size, pixels) = pixels(Shape::Dot(red), 10.0);
        assert_eq!(pixel(size, &pixels, size / 2, size / 2), [255, 0, 0, 255]);
    }

    #[test]
    fn ring_is_empty_inside_and_outlined() {
        let (size, pixels) = pixels(Shape::Ring, 10.0);
        assert_eq!(pixel(size, &pixels, size / 2, size / 2)[3], 0);
        // Just outside the radius of 5 lies the outline.
        assert!(pixel(size, &pixels, size / 2 + 5, size / 2)[3] > 0);
    }

    #[test]
    fn corners_are_transparent() {
        let (size, pixels) = pixels(Shape::Dot(Color::BLACK), 10.0);
        assert_eq!(pixel(size, &pixels, 0, 0), [0, 0, 0, 0]);
    }
}
