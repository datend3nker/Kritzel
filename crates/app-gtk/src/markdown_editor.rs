//! The text field for a text box's Markdown, with a live preview like
//! Obsidian's: headings, emphasis, code, links and highlights look
//! formatted while typing, and their Markdown signs are hidden except in
//! the line with the cursor, where they can be edited.
//!
//! The text stays the Markdown source; only how the field shows it
//! changes. A switch above the field turns to source mode, plain Markdown
//! in a monospace font, as in Obsidian; the choice is kept. The page under the field shows the full result, with tables
//! and typeset formulas (see `canvas`).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use adw::gtk::{self, pango};
use adw::prelude::*;
use gettextrs::gettext;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

/// Names of the tags the preview uses.
const HIDDEN: &str = "hidden";

/// The text field and the mode switch above it.
pub struct MarkdownEditor {
    /// Holds the switch and the field; put this on screen.
    pub widget: gtk::Box,
    pub view: gtk::TextView,
}

/// Builds the text field with `markdown` in it, `width` logical pixels
/// wide at least.
pub fn new(markdown: &str, width: i32) -> MarkdownEditor {
    // A GtkSourceView buffer, since libspelling checks those.
    let buffer = sourceview5::Buffer::new(None);
    create_tags(&buffer);
    buffer.set_text(markdown);
    let source_view = sourceview5::View::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    // Misspelled words are underlined; their context menu offers
    // corrections and the language, which follows the user's locale.
    let checker = libspelling::Checker::default();
    let adapter = libspelling::TextBufferAdapter::new(&buffer, &checker);
    source_view.set_extra_menu(Some(&adapter.menu_model()));
    source_view.insert_action_group("spelling", Some(&adapter));
    adapter.set_enabled(true);
    let view = source_view.upcast::<gtk::TextView>();
    let source_mode = Rc::new(Cell::new(crate::settings::get().markdown_source_mode));
    let restyle = {
        let source_mode = source_mode.clone();
        let view = view.downgrade();
        move || {
            if let Some(view) = view.upgrade() {
                style(&view, source_mode.get());
            }
        }
    };
    restyle();
    buffer.connect_changed({
        let restyle = restyle.clone();
        move |_| restyle()
    });
    // Moving the cursor to another line shows that line's signs.
    buffer.connect_mark_set({
        let restyle = restyle.clone();
        move |_, _, mark| {
            if mark.name().as_deref() == Some("insert") {
                restyle();
            }
        }
    });

    // Translators: a mode of the text field that shows Markdown formatted,
    // with its signs only where the cursor is, as in Obsidian.
    let live = gtk::ToggleButton::with_label(&gettext("Live Preview"));
    // Translators: a mode of the text field that shows plain Markdown.
    let source = gtk::ToggleButton::with_label(&gettext("Source"));
    source.set_group(Some(&live));
    if source_mode.get() {
        source.set_active(true);
    } else {
        live.set_active(true);
    }
    source.connect_toggled(move |button| {
        let on = button.is_active();
        source_mode.set(on);
        crate::settings::update(|settings| settings.markdown_source_mode = on);
        restyle();
    });
    let switch = gtk::Box::builder()
        .css_classes(["linked"])
        .halign(gtk::Align::Center)
        .build();
    switch.append(&live);
    switch.append(&source);

    let widget = gtk::Box::new(gtk::Orientation::Vertical, 6);
    widget.append(&switch);
    widget.append(
        &gtk::ScrolledWindow::builder()
            .child(&view)
            .min_content_width(width.max(320))
            .min_content_height(160)
            .vexpand(true)
            .build(),
    );
    MarkdownEditor { widget, view }
}

/// The Markdown in `buffer`, with the signs the live preview hides.
/// Always read the text with this: GTK leaves hidden text out otherwise.
pub fn markdown(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

/// The tags of the preview, which `style` sets anew. Other tags, such as
/// libspelling's for misspelled words, stay.
const TAGS: [&str; 11] = [
    "h1", "h2", "h3", "strong", "emphasis", "strike", "code", "math", "link", "mark", HIDDEN,
];

fn create_tags(buffer: &impl IsA<gtk::TextBuffer>) {
    let table = buffer.tag_table();
    let add = |tag: gtk::TextTag| {
        table.add(&tag);
    };
    for (name, scale) in [("h1", 1.6), ("h2", 1.35), ("h3", 1.15)] {
        add(gtk::TextTag::builder()
            .name(name)
            .scale(scale)
            .weight(700)
            .build());
    }
    add(gtk::TextTag::builder().name("strong").weight(700).build());
    add(gtk::TextTag::builder()
        .name("emphasis")
        .style(pango::Style::Italic)
        .build());
    add(gtk::TextTag::builder()
        .name("strike")
        .strikethrough(true)
        .build());
    add(gtk::TextTag::builder()
        .name("code")
        .family("monospace")
        .build());
    add(gtk::TextTag::builder()
        .name("math")
        .family("monospace")
        .style(pango::Style::Italic)
        .build());
    add(gtk::TextTag::builder()
        .name("link")
        .underline(pango::Underline::Single)
        .build());
    // The marker yellow of the page, with dark text so it reads in dark
    // mode too.
    add(gtk::TextTag::builder()
        .name("mark")
        .background("#f8e45c")
        .foreground("#000000")
        .build());
    add(gtk::TextTag::builder().name(HIDDEN).invisible(true).build());
}

/// A Markdown sign, such as `**`, and the element it belongs to, both as
/// byte ranges of the text.
type Sign = (Range<usize>, Range<usize>);

fn remove_tags(buffer: &gtk::TextBuffer) {
    let (start, end) = (buffer.start_iter(), buffer.end_iter());
    for tag in TAGS {
        buffer.remove_tag_by_name(tag, &start, &end);
    }
}

/// One piece of styling: a tag over a range of the text, in bytes.
struct Styled {
    tag: &'static str,
    range: Range<usize>,
}

/// Formats the field's text again and hides the signs outside the cursor's
/// line, or in source mode shows plain monospace text.
fn style(view: &gtk::TextView, source_mode: bool) {
    let buffer = view.buffer();
    view.set_monospace(source_mode);
    if source_mode {
        remove_tags(&buffer);
        return;
    }
    let text = markdown(&buffer);
    let (styles, signs) = analyze(&text);
    // Positions in GTK are characters, in the parser bytes.
    let char_at = |byte: usize| text[..byte.min(text.len())].chars().count() as i32;
    let iter_at = |byte: usize| buffer.iter_at_offset(char_at(byte));

    remove_tags(&buffer);
    for styled in &styles {
        buffer.apply_tag_by_name(
            styled.tag,
            &iter_at(styled.range.start),
            &iter_at(styled.range.end),
        );
    }
    let cursor_line = buffer.iter_at_mark(&buffer.get_insert()).line();
    for (sign, block) in signs {
        let (first, last) = (iter_at(block.start).line(), iter_at(block.end).line());
        if (first..=last).contains(&cursor_line) {
            continue;
        }
        buffer.apply_tag_by_name(HIDDEN, &iter_at(sign.start), &iter_at(sign.end));
    }
}

/// The styling of `text`, and its Markdown signs, each with the range of
/// the element it belongs to: the signs show while the cursor is on one of
/// the element's lines.
fn analyze(text: &str) -> (Vec<Styled>, Vec<Sign>) {
    let mut styles = Vec::new();
    let mut signs = Vec::new();
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_GFM;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let source = &text[range.clone()];
        let leading = |sign: char| source.chars().take_while(|c| *c == sign).count();
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let tag = match level as usize {
                    1 => "h1",
                    2 => "h2",
                    _ => "h3",
                };
                styles.push(Styled {
                    tag,
                    range: range.clone(),
                });
                let hashes = leading('#');
                if hashes > 0 {
                    // The hashes and the space after them.
                    let end = (range.start + hashes + 1).min(range.end);
                    signs.push((range.start..end, range.clone()));
                }
            }
            Event::Start(Tag::Strong) => {
                styles.push(Styled {
                    tag: "strong",
                    range: range.clone(),
                });
                sign_pair(&mut signs, &range, 2, 2);
            }
            Event::Start(Tag::Emphasis) => {
                styles.push(Styled {
                    tag: "emphasis",
                    range: range.clone(),
                });
                sign_pair(&mut signs, &range, 1, 1);
            }
            Event::Start(Tag::Strikethrough) => {
                styles.push(Styled {
                    tag: "strike",
                    range: range.clone(),
                });
                let tildes = leading('~');
                sign_pair(&mut signs, &range, tildes, tildes);
            }
            Event::Code(_) => {
                styles.push(Styled {
                    tag: "code",
                    range: range.clone(),
                });
                let ticks = leading('`');
                sign_pair(&mut signs, &range, ticks, ticks);
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                styles.push(Styled {
                    tag: "math",
                    range: range.clone(),
                });
                let dollars = leading('$');
                sign_pair(&mut signs, &range, dollars, dollars);
            }
            Event::Start(Tag::Link { link_type, .. }) => {
                styles.push(Styled {
                    tag: "link",
                    range: range.clone(),
                });
                if matches!(link_type, LinkType::WikiLink { .. }) {
                    // `[[target|label]]` shows the label, `[[target]]` the
                    // target.
                    let open = source.find('|').map_or(2, |bar| bar + 1);
                    sign_pair(&mut signs, &range, open, 2);
                } else if let Some(middle) = source.rfind("](") {
                    sign_pair(&mut signs, &range, 1, source.len() - middle);
                }
            }
            Event::Text(_) => highlights(source, range.start, &mut styles, &mut signs),
            _ => {}
        }
    }
    (styles, signs)
}

/// A sign of `before` bytes at the start of `range` and one of `after`
/// bytes at its end.
fn sign_pair(signs: &mut Vec<Sign>, range: &Range<usize>, before: usize, after: usize) {
    if range.len() >= before + after {
        signs.push((range.start..range.start + before, range.clone()));
        signs.push((range.end - after..range.end, range.clone()));
    }
}

/// Finds `==highlights==` in a piece of text starting at byte `offset`.
fn highlights(source: &str, offset: usize, styles: &mut Vec<Styled>, signs: &mut Vec<Sign>) {
    let marks: Vec<usize> = source.match_indices("==").map(|(at, _)| at).collect();
    for pair in marks.chunks_exact(2) {
        let range = offset + pair[0]..offset + pair[1] + 2;
        styles.push(Styled {
            tag: "mark",
            range: range.clone(),
        });
        signs.push((range.start..range.start + 2, range.clone()));
        signs.push((range.end - 2..range.end, range.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signs of `text` as the text they hide.
    fn signs(text: &str) -> Vec<&str> {
        analyze(text)
            .1
            .into_iter()
            .map(|(sign, _)| &text[sign])
            .collect()
    }

    #[test]
    fn signs_of_formatting_are_found() {
        assert_eq!(signs("# Title"), ["# "]);
        assert_eq!(signs("**bold** and *it*"), ["**", "**", "*", "*"]);
        assert_eq!(signs("~~old~~ `code`"), ["~~", "~~", "`", "`"]);
        assert_eq!(signs("$x^2$"), ["$", "$"]);
        assert_eq!(signs("[site](https://x.org)"), ["[", "](https://x.org)"]);
        assert_eq!(signs("[[Note|label]]"), ["[[Note|", "]]"]);
        assert_eq!(signs("a ==b== c"), ["==", "=="]);
    }

    #[test]
    fn styles_cover_the_elements() {
        let (styles, _) = analyze("## Topic\n**x**");
        let tags: Vec<&str> = styles.iter().map(|styled| styled.tag).collect();
        assert_eq!(tags, ["h2", "strong"]);
    }
}
