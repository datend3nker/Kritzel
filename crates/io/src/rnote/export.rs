//! Export of documents as `.rnote` files, the counterpart of the import in
//! the parent module (ADR 0011).
//!
//! The pages are stacked into one canvas with Rnote's "continuous vertical"
//! layout. Strokes are written as the smoothed curve Kritzel draws, so they
//! look the same in Rnote.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use kritzel_core::{Brush, Color, Document, Paper, Stroke, StrokePoint, TextBox};
use serde_json::{Value, json};

/// The Rnote version written into the file. Rnote picks how to read a
/// file by its version; the format written here is the one of 0.13 and
/// newer.
const WRITTEN_VERSION: &str = "0.13.0";

/// Pixels per inch of Rnote's canvas.
const DPI: f64 = 96.0;

/// Rnote pixels per Kritzel point.
const SCALE: f64 = DPI / 72.0;

/// Opacity of highlighter strokes. Kritzel multiplies them with what is
/// below, Rnote draws them see-through.
const HIGHLIGHTER_ALPHA: f64 = 0.5;

/// The document as an `.rnote` file. PDF backgrounds and what lies on
/// hidden layers are left out, as in the PDF export.
pub fn export(document: &Document) -> Vec<u8> {
    let pages = document.pages();
    // An endless page is exported around its content.
    let areas: Vec<_> = pages
        .iter()
        .map(|page| {
            kritzel_ink::export_area(page, document.layers(), |text| {
                kritzel_text::box_height(&text.markdown, text.width, text.size)
            })
        })
        .collect();
    // Rnote has one page size. The largest keeps every page's content on
    // its own page; smaller pages get a margin.
    let page_width = areas.iter().map(|(_, size)| size.width).fold(0.0, f32::max);
    let page_height = areas
        .iter()
        .map(|(_, size)| size.height)
        .fold(0.0, f32::max);
    let page_width = f64::from(page_width) * SCALE;
    let page_height = f64::from(page_height) * SCALE;

    // Rnote keeps the strokes in a list and, at the same positions, when
    // each was made and its layer. The first entry is empty, like in files
    // Rnote writes.
    let mut strokes = vec![json!({"value": null, "version": 0})];
    let mut chronos = vec![json!({"value": null, "version": 0})];
    let mut add = |stroke: Value, layer: Value| {
        let time = chronos.len();
        strokes.push(json!({"value": stroke, "version": 1}));
        chronos.push(json!({"value": {"t": time, "layer": layer}, "version": 1}));
    };
    for (index, (page, ((left, top), _))) in pages.iter().zip(&areas).enumerate() {
        let page_top = index as f64 * page_height;
        let to_canvas = |x: f32, y: f32| {
            [
                round(f64::from(x - left) * SCALE),
                round(f64::from(y - top) * SCALE + page_top),
            ]
        };
        let shown = |layer| document.layer_shown(layer);
        for stroke in page.strokes.iter().filter(|stroke| shown(stroke.layer)) {
            let layer = match stroke.brush {
                Brush::Pen | Brush::Fountain => json!({"user_layer": 0}),
                Brush::Highlighter => json!("highlighter"),
            };
            add(brush_stroke(stroke, to_canvas), layer);
        }
        for text in page.texts.iter().filter(|text| shown(text.layer)) {
            add(text_stroke(text, to_canvas), json!({"user_layer": 0}));
        }
    }

    let chrono_counter = chronos.len() - 1;
    let file = json!({
        "version": WRITTEN_VERSION,
        "data": {"engine_snapshot": {
            "document": {
                "config": {
                    "format": {
                        "width": round(page_width),
                        "height": round(page_height),
                        "dpi": DPI,
                        "orientation": if page_width > page_height { "landscape" } else { "portrait" },
                        "border_color": {"r": 0.871, "g": 0.867, "b": 0.855, "a": 1.0},
                        "show_borders": true,
                        "show_origin_indicator": true,
                    },
                    "background": background(pages.first().map_or(Paper::Blank, |page| page.paper)),
                    "layout": "continuous_vertical",
                },
                "x": 0.0,
                "y": 0.0,
                "width": round(page_width),
                "height": round(pages.len() as f64 * page_height),
            },
            "camera": {"offset": [0.0, 0.0], "size": [800.0, 600.0], "zoom": 1.0},
            "stroke_components": strokes,
            "chrono_components": chronos,
            "chrono_counter": chrono_counter,
        }},
    });

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&serde_json::to_vec(&file).expect("JSON values always serialize"))
        .expect("writing to a Vec cannot fail");
    encoder.finish().expect("writing to a Vec cannot fail")
}

/// A pen, fountain pen or highlighter stroke as an Rnote brush stroke.
fn brush_stroke(stroke: &Stroke, to_canvas: impl Fn(f32, f32) -> [f64; 2]) -> Value {
    // Rnote multiplies the width by the pressure ("linear"); the share of
    // the full width each point has in Kritzel as pressure keeps it as wide
    // as in Kritzel. Rnote has neither tilt nor nibs, and its pressure goes
    // up to one only. A stroke that a tilted pen made wider is written
    // wider, with the pressure scaled down to match.
    let smoothed = kritzel_ink::smoothed(&stroke.points);
    // A highlighter has the same width everywhere, as has a line without
    // width, which cannot be divided by.
    let factors: Vec<f32> = if stroke.brush == Brush::Highlighter || stroke.width <= 0.0 {
        vec![1.0; smoothed.len()]
    } else {
        kritzel_ink::point_widths(stroke, &smoothed)
            .into_iter()
            .map(|width| width / stroke.width)
            .collect()
    };
    let widest = factors.iter().copied().fold(1.0, f32::max);
    let element = |point: &StrokePoint, factor: f32| {
        json!({
            "pos": to_canvas(point.x, point.y),
            "pressure": round(f64::from(factor / widest)),
        })
    };
    let start = match smoothed.first() {
        Some(start) => element(start, factors[0]),
        None => json!({"pos": [0.0, 0.0], "pressure": 1.0}),
    };
    let segments: Vec<Value> = (smoothed.iter().zip(&factors).skip(1))
        .map(|(point, &factor)| json!({"lineto": {"end": element(point, factor)}}))
        .collect();
    let (alpha, curve) = match stroke.brush {
        Brush::Pen | Brush::Fountain => (1.0, "linear"),
        Brush::Highlighter => (HIGHLIGHTER_ALPHA, "const"),
    };
    json!({"brushstroke": {
        "path": {"start": start, "segments": segments},
        "style": {"smooth": {
            "stroke_width": round(f64::from(stroke.width * widest) * SCALE),
            "stroke_color": color(stroke.color, alpha),
            "fill_color": null,
            "pressure_curve": curve,
        }},
    }})
}

/// A text box as an Rnote text stroke. Rnote has no Markdown, so the text
/// is written as it reads, without Markdown syntax.
fn text_stroke(text: &TextBox, to_canvas: impl Fn(f32, f32) -> [f64; 2]) -> Value {
    let [x, y] = to_canvas(text.x, text.y);
    json!({"textstroke": {
        "text": kritzel_text::plain_text(&text.markdown),
        // A 3×3 matrix, column by column: a move to (x, y).
        "transform": {"affine": [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, 1.0]},
        "text_style": {
            "font_family": "sans-serif",
            "font_size": round(f64::from(text.size) * SCALE),
            "font_weight": 400,
            "font_style": "regular",
            "color": color(Color::BLACK, 1.0),
            "max_width": round(f64::from(text.width) * SCALE),
            "alignment": "start",
            "ranged_text_attributes": [],
        },
    }})
}

/// The paper as Rnote's page background. Rnote has one for all pages.
fn background(paper: Paper) -> Value {
    let pattern = match paper {
        Paper::Blank => "none",
        Paper::Lined => "lines",
        Paper::Squared => "grid",
        Paper::Dotted => "dots",
        // Rnote has no templates; their lines come closest.
        Paper::Cornell => "lines",
        Paper::Planner => "none",
    };
    let spacing = round(f64::from(paper.spacing().unwrap_or(24.0)) * SCALE);
    json!({
        "color": color(Color::rgb(255, 255, 255), 1.0),
        "pattern": pattern,
        "pattern_size": [spacing, spacing],
        "pattern_color": color(kritzel_core::PAPER_PATTERN_COLOR, 1.0),
    })
}

fn color(color: Color, alpha: f64) -> Value {
    let channel = |value: u8| round(f64::from(value) / 255.0);
    json!({
        "r": channel(color.red),
        "g": channel(color.green),
        "b": channel(color.blue),
        "a": alpha,
    })
}

/// Rounds to three decimals, like Rnote does, to keep files small.
fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rnote::import;
    use kritzel_core::{Page, PageSize};

    fn point(x: f32, y: f32, pressure: f32) -> StrokePoint {
        StrokePoint {
            x,
            y,
            pressure,
            time_ms: 0,
            tilt: None,
        }
    }

    /// Two pages: a pen stroke and a text box on the first, a highlighter
    /// on the second.
    fn sample_document() -> Document {
        let mut first = Page::new(PageSize::A4);
        first.paper = Paper::Squared;
        let mut pen = Stroke::new(2.0, Color::rgb(200, 20, 20));
        for (x, y, pressure) in [(10.0, 10.0, 0.2), (40.0, 30.0, 0.6), (80.0, 15.0, 1.0)] {
            pen.push(point(x, y, pressure));
        }
        first.strokes.push(pen);
        first.texts.push(TextBox {
            x: 50.0,
            y: 100.0,
            width: 200.0,
            size: TextBox::DEFAULT_SIZE,
            markdown: "Hello".to_owned(),
            layer: 0,
        });
        let mut second = Page::new(PageSize::A4);
        second.paper = Paper::Squared;
        let mut highlighter = Stroke::new(12.0, Color::rgb(255, 230, 0));
        highlighter.brush = Brush::Highlighter;
        highlighter.push(point(10.0, 50.0, 1.0));
        highlighter.push(point(100.0, 50.0, 1.0));
        second.strokes.push(highlighter);
        Document::from_pages(vec![first, second]).unwrap()
    }

    #[test]
    fn a_fountain_pen_exports_as_a_pen_with_its_widths() {
        let mut page = Page::new(PageSize::A4);
        let mut nib = Stroke::new(6.0, Color::BLACK);
        nib.brush = Brush::Fountain;
        for (x, y) in [(10.0, 10.0), (40.0, 40.0), (70.0, 10.0)] {
            nib.push(point(x, y, 1.0));
        }
        page.strokes.push(nib);
        let document = Document::from_pages(vec![page]).unwrap();
        let imported = import(&export(&document)).unwrap();
        let back = &imported.document.pages()[0].strokes[0];
        assert_eq!(back.brush, Brush::Pen);
        // Down to the right is the nib's full width, up to the right thin.
        let first = back.points.first().unwrap();
        let last = back.points.last().unwrap();
        assert!(kritzel_ink::width_at(back, first) > kritzel_ink::width_at(back, last));
    }

    #[test]
    fn a_tilted_pen_keeps_its_width_in_rnote() {
        let mut page = Page::new(PageSize::A4);
        let mut pen = Stroke::new(2.0, Color::BLACK);
        pen.push(point(10.0, 10.0, 1.0));
        pen.push(StrokePoint {
            tilt: Some((0.0, 1.0)),
            ..point(60.0, 10.0, 1.0)
        });
        page.strokes.push(pen.clone());
        let document = Document::from_pages(vec![page]).unwrap();
        let imported = import(&export(&document)).unwrap();
        let back = &imported.document.pages()[0].strokes[0];
        for sample in &pen.points {
            let same = back.points.iter().find(|point| {
                (point.x - sample.x).abs() < 0.01 && (point.y - sample.y).abs() < 0.01
            });
            let same = same.unwrap_or_else(|| panic!("{sample:?} is missing"));
            let (width, expected) = (
                kritzel_ink::width_at(back, same),
                kritzel_ink::width_at(&pen, sample),
            );
            assert!(
                (width - expected).abs() < 0.01,
                "{width} instead of {expected}"
            );
        }
    }

    #[test]
    fn exported_file_imports_again() {
        let document = sample_document();
        let imported = import(&export(&document)).unwrap();
        assert_eq!(imported.left_out, Default::default());
        let pages = imported.document.pages();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].paper, Paper::Squared);
        let size = pages[0].size;
        assert!((size.width - PageSize::A4.width).abs() < 0.01);
        assert!((size.height - PageSize::A4.height).abs() < 0.01);

        let original = &document.pages()[0].strokes[0];
        let pen = &pages[0].strokes[0];
        assert_eq!((pen.color, pen.brush), (original.color, Brush::Pen));
        assert!((pen.width - original.width).abs() < 0.01);
        // The curve passes through every sample, with the same width.
        for sample in &original.points {
            let found = pen.points.iter().any(|point| {
                (point.x - sample.x).abs() < 0.01
                    && (point.y - sample.y).abs() < 0.01
                    && (point.pressure - sample.pressure).abs() < 0.01
            });
            assert!(found, "{sample:?} is missing");
        }

        let text = &pages[0].texts[0];
        assert_eq!(text.markdown, "Hello");
        assert!((text.x - 50.0).abs() < 0.01 && (text.y - 100.0).abs() < 0.01);
        assert!((text.width - 200.0).abs() < 0.01);

        let highlighter = &pages[1].strokes[0];
        assert_eq!(highlighter.brush, Brush::Highlighter);
        assert!((highlighter.points[0].y - 50.0).abs() < 0.01);
    }

    #[test]
    fn hidden_layers_are_left_out() {
        let mut document = sample_document();
        let hidden = document.add_layer().unwrap();
        document.set_layer(
            hidden,
            kritzel_core::Layer {
                name: None,
                visible: false,
            },
        );
        let mut secret = Stroke::new(2.0, Color::BLACK);
        secret.layer = hidden;
        secret.push(point(20.0, 20.0, 1.0));
        document.add_stroke(0, secret);
        let pages_before = sample_document();
        let imported = import(&export(&document)).unwrap().document;
        assert_eq!(
            imported.pages()[0].strokes.len(),
            pages_before.pages()[0].strokes.len()
        );
    }

    #[test]
    fn rnote_text_comes_back_unchanged() {
        let file = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/rnote/v0-14-2.rnote"
        ))
        .unwrap();
        let first = import(&file).unwrap().document;
        let second = import(&export(&first)).unwrap().document;
        let text = |document: &Document| document.pages()[0].texts[0].markdown.clone();
        assert_eq!(text(&second), text(&first));
        assert!(text(&first).contains("\\# Not a heading"));
    }

    #[test]
    fn content_left_of_an_endless_page_comes_onto_the_exported_page() {
        let mut document = Document::with_page(PageSize::A4, Paper::Blank, true);
        let mut stroke = Stroke::new(2.0, Color::BLACK);
        for (x, y) in [(-400.0, -200.0), (-300.0, -100.0)] {
            stroke.push(StrokePoint {
                x,
                y,
                pressure: 1.0,
                time_ms: 0,
                tilt: Some((0.0, 0.0)),
            });
        }
        document.add_stroke(0, stroke);
        let imported = import(&export(&document)).unwrap().document;
        let page = &imported.pages()[0];
        let points = &page.strokes[0].points;
        assert!(points.iter().all(|point| point.x >= 0.0 && point.y >= 0.0));
        assert!(page.size.width < 200.0, "{:?}", page.size);
    }

    #[test]
    fn pages_of_different_sizes_use_the_largest() {
        let small = Page::new(PageSize::A4);
        let wide = Page::new(PageSize {
            width: 800.0,
            height: 600.0,
        });
        let document = Document::from_pages(vec![small, wide]).unwrap();
        let imported = import(&export(&document)).unwrap();
        let size = imported.document.pages()[0].size;
        assert!((size.width - 800.0).abs() < 0.01);
        assert!((size.height - PageSize::A4.height).abs() < 0.01);
        assert_eq!(imported.document.pages().len(), 2);
    }
}
