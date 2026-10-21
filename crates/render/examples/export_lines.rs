//! Exports every line of handwriting in a notebook as a PNG image, for
//! comparing handwriting recognition models (roadmap E12.1).
//!
//! ```sh
//! cargo run -p kritzel-render --example export_lines -- notes.kritzel lines/
//! ```
//!
//! Writes `lines/<page>-<line>.png`, black ink on white, about 128 pixels
//! high, and next to each an empty `.txt` file. Type what the line says into
//! it; a model's output is then compared with it by character error rate.
//!
//! Spike code: lines are found by `kritzel_ink::lines`, which is simple.

use std::path::{Path, PathBuf};
use std::{env, fs, process};

use kritzel_core::Stroke;
use kritzel_render::Raster;

/// Height of a line image in pixels, about what line recognition models
/// are trained on.
const LINE_HEIGHT: f32 = 128.0;

/// Room around the ink, in points.
const PADDING: f32 = 4.0;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let [notebook, out_dir] = args.as_slice() else {
        eprintln!("usage: export_lines <notebook.kritzel> <output folder>");
        process::exit(2);
    };
    let document = kritzel_io::native::load(Path::new(notebook)).unwrap_or_else(|error| {
        eprintln!("could not open {notebook}: {error}");
        process::exit(1);
    });
    let out_dir = PathBuf::from(out_dir);
    fs::create_dir_all(&out_dir).expect("output folder can be created");

    let mut count = 0;
    for (page_number, page) in document.pages().iter().enumerate() {
        for (line_number, members) in kritzel_ink::lines(&page.strokes).iter().enumerate() {
            let strokes: Vec<&Stroke> = members.iter().map(|&index| &page.strokes[index]).collect();
            let Some(png) = line_image(&strokes) else {
                continue;
            };
            let name = format!("{:03}-{:03}", page_number + 1, line_number + 1);
            fs::write(out_dir.join(format!("{name}.png")), png).expect("image can be written");
            let truth = out_dir.join(format!("{name}.txt"));
            if !truth.exists() {
                fs::write(truth, "").expect("text file can be written");
            }
            count += 1;
        }
    }
    println!("{count} lines written to {}", out_dir.display());
}

/// `strokes` cut out with some room around them, scaled to `LINE_HEIGHT`.
fn line_image(strokes: &[&Stroke]) -> Option<Vec<u8>> {
    let bounds = kritzel_ink::bounds(strokes.iter().copied())?;
    let width = bounds.max_x - bounds.min_x + 2.0 * PADDING;
    let height = bounds.max_y - bounds.min_y + 2.0 * PADDING;
    let scale = LINE_HEIGHT / height;
    let mut raster = Raster::for_area(
        (width * scale).ceil() as u32,
        LINE_HEIGHT as u32,
        scale,
        (bounds.min_x - PADDING, bounds.min_y - PADDING),
    )?;
    raster.draw_strokes(strokes.iter().copied());
    Some(raster.encode_png())
}
