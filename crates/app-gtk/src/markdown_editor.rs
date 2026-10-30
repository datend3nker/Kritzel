//! The text field for a text box's Markdown, with a live preview like
//! Obsidian's: headings, emphasis, code, links and highlights look
//! formatted while typing, and their Markdown signs are hidden except in
//! the line with the cursor, where they can be edited.
//!
//! Formulas outside the cursor's line show typeset, as a picture over
//! their hidden source.
//!
//! The text stays the Markdown source; only how the field shows it
//! changes. A switch above the field turns to source mode, plain Markdown
//! in a monospace font, as in Obsidian; the choice is kept. The page under
//! the field shows the full result, with tables and diagrams (see
//! `canvas`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use adw::gtk::{self, gdk, glib, pango};
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::TextBox;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

/// How much of its size the placeholder character of a typeset formula
/// keeps, so that it is no more than a dot under the picture.
const SIGN_SCALE: f64 = 0.01;

/// Names of the tags the preview uses.
const HIDDEN: &str = "hidden";

/// The text field, and a bar with the mode switch and the text size. The
/// canvas puts the field right over the text box and the bar above it.
pub struct MarkdownEditor {
    /// The mode switch and the size.
    pub bar: gtk::CenterBox,
    pub view: gtk::TextView,
    /// The size of the text box's normal text, in points.
    pub size: gtk::SpinButton,
    /// Sets the field's font size, see [`set_font_size`].
    font: gtk::CssProvider,
    /// The size `font` was last set to, see [`set_font_size`].
    font_pixels: std::cell::Cell<f64>,
    /// Styles the text again, see [`set_font_size`].
    restyle: Rc<dyn Fn()>,
}

/// Shows the field's text `pixels` high, so it matches the page at the
/// current zoom.
///
/// Changing the style makes the field lay out its text again and ask for
/// room again, which places it again: so only a size that changed is set.
/// Typeset formulas depend on the size, so the text is styled again once
/// the new size has taken effect.
pub fn set_font_size(editor: &MarkdownEditor, pixels: f64) {
    if (editor.font_pixels.get() - pixels).abs() < 0.01 {
        return;
    }
    editor.font_pixels.set(pixels);
    editor.font.load_from_data(&format!(
        "textview.inline-text {{ font-size: {pixels:.2}px; }}"
    ));
    let restyle = editor.restyle.clone();
    glib::idle_add_local_once(move || restyle());
}

/// Builds the text field with `markdown` in it, for a text box with text
/// of `size` points.
pub fn new(markdown: &str, size: f32) -> MarkdownEditor {
    // A GtkSourceView buffer, since libspelling checks those.
    let buffer = sourceview5::Buffer::new(None);
    create_tags(&buffer);
    buffer.set_text(markdown);
    let source_view = sourceview5::View::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .css_classes(["inline-text"])
        .build();
    // The size follows the zoom, which only the canvas knows.
    let font = gtk::CssProvider::new();
    #[allow(deprecated)]
    source_view
        .style_context()
        .add_provider(&font, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    // Misspelled words are underlined; their context menu offers
    // corrections and the language, which follows the user's locale.
    let checker = libspelling::Checker::default();
    let adapter = libspelling::TextBufferAdapter::new(&buffer, &checker);
    source_view.set_extra_menu(Some(&adapter.menu_model()));
    source_view.insert_action_group("spelling", Some(&adapter));
    adapter.set_enabled(true);
    let view = source_view.upcast::<gtk::TextView>();
    let source_mode = Rc::new(Cell::new(crate::settings::get().markdown_source_mode));
    let preview = Rc::new(RefCell::new(Preview::default()));
    let restyle = {
        let source_mode = source_mode.clone();
        let preview = preview.clone();
        let view = view.downgrade();
        move || {
            if let Some(view) = view.upgrade() {
                style(&view, source_mode.get(), &preview);
            }
        }
    };
    // Laid out for the first time once it is on screen.
    view.connect_map({
        let preview = preview.clone();
        move |view| place_formulas(view, &preview.borrow())
    });
    restyle();
    let restyle_later: Rc<dyn Fn()> = Rc::new(restyle.clone());
    view.add_controller(indent_keys(&buffer));
    view.add_controller(complete_keys(&buffer));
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

    let (smallest, largest) = (*TextBox::SIZES.start(), *TextBox::SIZES.end());
    let size = gtk::SpinButton::builder()
        .adjustment(&gtk::Adjustment::new(
            f64::from(size),
            f64::from(smallest),
            f64::from(largest),
            1.0,
            4.0,
            0.0,
        ))
        .digits(0)
        .numeric(true)
        // Translators: tooltip of the text size field of a text box.
        .tooltip_text(gettext("Text Size"))
        .build();
    size.update_property(&[gtk::accessible::Property::Label(&gettext("Text Size"))]);
    let size_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    // Translators: label before the text size field of a text box.
    let label = gtk::Label::new(Some(&gettext("Size")));
    label.add_css_class("dim-label");
    size_row.append(&label);
    size_row.append(&size);

    let bar = gtk::CenterBox::builder()
        .center_widget(&switch)
        .end_widget(&size_row)
        .build();
    bar.add_css_class("inline-text-bar");
    MarkdownEditor {
        bar,
        view,
        size,
        font,
        font_pixels: std::cell::Cell::new(0.0),
        restyle: restyle_later,
    }
}

/// The Markdown in `buffer`, with the signs the live preview hides.
/// Always read the text with this: GTK leaves hidden text out otherwise.
pub fn markdown(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

/// How far Tab moves a list item in, in spaces. Matches the width the
/// text box draws for one level of a list.
const LIST_INDENT: usize = 4;

/// Whether `line` starts a list item: a bullet or a number, then a space.
fn is_list_item(line: &str) -> bool {
    let rest = line.trim_start();
    let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let marker = if after_digits.len() < rest.len() {
        after_digits.strip_prefix(['.', ')'])
    } else {
        rest.strip_prefix(['-', '*', '+'])
    };
    marker.is_some_and(|after| after.starts_with(' '))
}

/// Number of bytes Shift+Tab takes off the start of `line`: up to one
/// level of spaces, or one tab.
fn outdent_width(line: &str) -> usize {
    if line.starts_with('\t') {
        return 1;
    }
    line.bytes()
        .take(LIST_INDENT)
        .take_while(|b| *b == b' ')
        .count()
}

/// Tab moves the list items in the selection (or at the cursor) one level
/// in, Shift+Tab one level out. Anywhere else Tab does what it does in a
/// text field.
fn indent_keys(buffer: &sourceview5::Buffer) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    let buffer = buffer.clone();
    keys.connect_key_pressed(move |_, key, _, state| {
        let outdent = match key {
            gdk::Key::Tab if !state.contains(gdk::ModifierType::SHIFT_MASK) => false,
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab => true,
            _ => return glib::Propagation::Proceed,
        };
        let (start, end) = buffer.selection_bounds().unwrap_or_else(|| {
            (
                buffer.iter_at_mark(&buffer.get_insert()),
                buffer.iter_at_mark(&buffer.get_insert()),
            )
        });
        let lines = start.line()..=end.line();
        let line_start = |line| buffer.iter_at_line(line).expect("a line of the buffer");
        let is_item = |line| {
            let from = line_start(line);
            let mut to = from;
            to.forward_to_line_end();
            is_list_item(&buffer.slice(&from, &to, true))
        };
        if !lines.clone().any(is_item) {
            return glib::Propagation::Proceed;
        }
        buffer.begin_user_action();
        for line in lines.filter(|line| is_item(*line)) {
            let mut from = line_start(line);
            if outdent {
                let mut to = from;
                to.forward_to_line_end();
                let width = outdent_width(&buffer.slice(&from, &to, true));
                let mut cut = from;
                cut.forward_chars(width as i32);
                buffer.delete(&mut from, &mut cut);
            } else {
                buffer.insert(&mut from, &" ".repeat(LIST_INDENT));
            }
        }
        buffer.end_user_action();
        glib::Propagation::Stop
    });
    keys
}

/// A change a typed key makes in place of the key's own text: the
/// characters after the cursor it replaces, the text put there, and how
/// far the cursor goes back from the end of that text.
#[derive(Debug, PartialEq)]
struct Completion {
    delete_after: usize,
    insert: String,
    back: usize,
}

impl Completion {
    fn new(delete_after: usize, insert: &str, back: usize) -> Self {
        Self {
            delete_after,
            insert: insert.to_owned(),
            back,
        }
    }
}

/// The closing character of a bracket.
fn closer(opener: char) -> Option<char> {
    match opener {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// Markdown signs that open and close with the same character.
fn is_marker(c: char) -> bool {
    matches!(c, '*' | '_' | '~' | '`' | '$')
}

/// What typing `typed` does in a line, split at the cursor into `before`
/// and `after`: close a bracket or emphasis right away, step over a
/// closing character that is already there, and turn the second dollar
/// sign or the third backtick on a line of their own into a block.
/// `None` leaves the key alone.
fn completion(before: &str, after: &str, typed: char) -> Option<Completion> {
    let prev = before.chars().next_back();
    let next = after.chars().next();
    let closes_here = next.is_none_or(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}'));

    if let Some(close) = closer(typed) {
        return closes_here.then(|| Completion::new(0, &format!("{typed}{close}"), 1));
    }
    if matches!(typed, ')' | ']' | '}') {
        return (next == Some(typed)).then(|| Completion::new(1, &typed.to_string(), 0));
    }
    if !is_marker(typed) {
        return None;
    }
    // `$` then `$`, or two backticks then a third, alone on the line.
    let alone = before.trim_start();
    if typed == '$' && alone == "$" && after == "$" {
        return Some(Completion::new(1, "$\n\n$$", 3));
    }
    if typed == '`' && alone == "``" && after == "``" {
        return Some(Completion::new(2, "`\n\n```", 4));
    }
    // A marker typed between the two halves of a pair makes a longer pair.
    if prev == Some(typed) && next == Some(typed) {
        return Some(Completion::new(0, &typed.to_string().repeat(2), 1));
    }
    if next == Some(typed) {
        return Some(Completion::new(1, &typed.to_string(), 0));
    }
    // A bullet (`* item`) and a marker inside a word (`snake_case`) are not
    // the start of a pair.
    let starts_pair = !before.trim().is_empty() || typed != '*';
    let after_word = prev.is_some_and(char::is_alphanumeric);
    (closes_here && starts_pair && !after_word)
        .then(|| Completion::new(0, &typed.to_string().repeat(2), 1))
}

/// Whether Backspace after `before` and before `after` removes an empty
/// pair, such as `()` or `$$`, whole.
fn removes_pair(before: &str, after: &str) -> bool {
    match (before.chars().next_back(), after.chars().next()) {
        (Some(open), Some(close)) => {
            closer(open) == Some(close) || (open == close && matches!(open, '`' | '$'))
        }
        _ => false,
    }
}

/// What Enter does in a list item or quote: `Some` of the text the new line
/// starts with, or `None` when the line is no item. `before` is the line up
/// to the cursor. An item with nothing after its marker gives `Some("")`:
/// Enter ends the list there.
fn list_continuation(before: &str) -> Option<String> {
    let indent_len = before.len() - before.trim_start().len();
    let (indent, rest) = before.split_at(indent_len);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let (marker, after_marker) = if digits > 0 {
        let (number, tail) = rest.split_at(digits);
        let delimiter = tail.chars().next().filter(|c| matches!(c, '.' | ')'))?;
        let next: u64 = number.parse().ok()?;
        (format!("{}{delimiter}", next + 1), &tail[1..])
    } else {
        let bullet = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '-' | '*' | '+' | '>'))?;
        (bullet.to_string(), &rest[1..])
    };
    let content = after_marker.strip_prefix(' ')?;
    if content.trim().is_empty() {
        return Some(String::new());
    }
    Some(format!("{indent}{marker} "))
}

/// Closes brackets and Markdown signs when they are opened, continues
/// lists on Enter, and removes empty pairs with Backspace. The keys are
/// handled before the text field sees them.
fn complete_keys(buffer: &sourceview5::Buffer) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let buffer = buffer.clone();
    keys.connect_key_pressed(move |_, key, _, state| {
        if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
            return glib::Propagation::Proceed;
        }
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let line_start = buffer
            .iter_at_line(cursor.line())
            .expect("a line of the buffer");
        let mut line_end = cursor;
        if !line_end.ends_line() {
            line_end.forward_to_line_end();
        }
        let before = buffer.slice(&line_start, &cursor, true).to_string();
        let after = buffer.slice(&cursor, &line_end, true).to_string();
        let handled = match key {
            gdk::Key::Return | gdk::Key::KP_Enter
                if !state.contains(gdk::ModifierType::SHIFT_MASK) =>
            {
                match list_continuation(&before) {
                    // Nothing after the marker: the list ends, the marker goes.
                    Some(next) if next.is_empty() && after.is_empty() => {
                        let mut from = line_start;
                        buffer.delete(&mut from, &mut line_end);
                        true
                    }
                    Some(next) if !next.is_empty() => {
                        buffer.insert_at_cursor(&format!("\n{next}"));
                        true
                    }
                    _ => false,
                }
            }
            gdk::Key::BackSpace
                if buffer.selection_bounds().is_none() && removes_pair(&before, &after) =>
            {
                let mut from = cursor;
                from.backward_char();
                let mut to = cursor;
                to.forward_char();
                buffer.delete(&mut from, &mut to);
                true
            }
            _ => match key.to_unicode() {
                Some(typed) => type_char(&buffer, &before, &after, typed),
                None => false,
            },
        };
        if handled {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    keys
}

/// Applies what typing `typed` does, if anything. A selection is put
/// between the sign and its closing half instead of being replaced.
fn type_char(buffer: &sourceview5::Buffer, before: &str, after: &str, typed: char) -> bool {
    if let Some((start, end)) = buffer.selection_bounds() {
        let close = closer(typed).or_else(|| is_marker(typed).then_some(typed));
        let Some(close) = close else { return false };
        buffer.begin_user_action();
        let start_mark = buffer.create_mark(None, &start, true);
        buffer.insert(
            &mut buffer.iter_at_mark(&buffer.create_mark(None, &end, false)),
            &close.to_string(),
        );
        buffer.insert(&mut buffer.iter_at_mark(&start_mark), &typed.to_string());
        let (from, to) = (
            buffer.iter_at_mark(&start_mark),
            buffer.iter_at_mark(&start_mark),
        );
        let mut from = from;
        from.forward_char();
        let mut to = to;
        to.forward_chars(end.offset() - start.offset() + 1);
        buffer.select_range(&from, &to);
        buffer.end_user_action();
        return true;
    }
    let Some(edit) = completion(before, after, typed) else {
        return false;
    };
    buffer.begin_user_action();
    let mut from = buffer.iter_at_mark(&buffer.get_insert());
    if edit.delete_after > 0 {
        let mut to = from;
        to.forward_chars(edit.delete_after as i32);
        buffer.delete(&mut from, &mut to);
    }
    buffer.insert_at_cursor(&edit.insert);
    let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
    cursor.backward_chars(edit.back as i32);
    buffer.place_cursor(&cursor);
    buffer.end_user_action();
    true
}

/// The tags of the preview, which `style` sets anew. Other tags, such as
/// libspelling's for misspelled words, stay.
const TAGS: [&str; 10] = [
    "h1", "h2", "h3", "strong", "emphasis", "strike", "code", "math", "link", HIDDEN,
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
    // The marker colors of the page, with dark text so they read in dark
    // mode too. The first is the usual yellow.
    let hex = |(red, green, blue): (u8, u8, u8)| format!("#{red:02x}{green:02x}{blue:02x}");
    add(gtk::TextTag::builder()
        .name("mark")
        .background("#f8e45c")
        .foreground("#000000")
        .build());
    for number in 1..=kritzel_text::COLORS {
        add(gtk::TextTag::builder()
            .name(MARK_TAGS[number])
            .background(hex(kritzel_text::marker_color(number)))
            .foreground("#000000")
            .build());
        add(gtk::TextTag::builder()
            .name(COLOR_TAGS[number])
            .foreground(hex(kritzel_text::text_color(number)))
            .build());
    }
    add(gtk::TextTag::builder().name(HIDDEN).invisible(true).build());
}

/// A Markdown sign, such as `**`, and the element it belongs to, both as
/// byte ranges of the text.
type Sign = (Range<usize>, Range<usize>);

fn remove_tags(buffer: &gtk::TextBuffer) {
    let (start, end) = (buffer.start_iter(), buffer.end_iter());
    for tag in TAGS
        .into_iter()
        .chain(MARK_TAGS)
        .chain(COLOR_TAGS.into_iter().skip(1))
    {
        buffer.remove_tag_by_name(tag, &start, &end);
    }
}

/// One piece of styling: a tag over a range of the text, in bytes.
struct Styled {
    tag: &'static str,
    range: Range<usize>,
}

/// What the live preview keeps between stylings.
#[derive(Default)]
struct Preview {
    /// The formulas shown typeset now.
    shown: Vec<ShownFormula>,
    /// Pictures on the field that show no formula now, hidden, to be used
    /// again.
    unused: Vec<gtk::Picture>,
    /// Formulas typeset so far, by formula, color and font size, up to
    /// `MAX_TYPESET`.
    made: HashMap<(Formula, [u8; 3], u32, i32), Option<Typeset>>,
    /// The tags that make room for a picture, by letter spacing and extra
    /// line height. They stay in the tag table and are used again, so
    /// styling anew does not fill the table on every key press.
    room_tags: HashMap<(i32, i32), gtk::TextTag>,
}

/// How many typeset formulas `Preview::made` keeps before it starts over.
const MAX_TYPESET: usize = 256;

/// A formula in the text: its source between the dollar signs, and whether
/// it is a display formula (`$$…$$`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Formula {
    source: String,
    display: bool,
}

/// A typeset formula, ready to show: its picture and its size in logical
/// pixels.
#[derive(Clone)]
struct Typeset {
    texture: gdk::Texture,
    width: f64,
    height: f64,
}

/// A formula shown typeset over its source. The source is hidden except
/// for its first character, which a tag makes see-through and as wide
/// as the picture, so the text makes room for it. The picture lies
/// over that character, found by a mark that follows edits. The text
/// itself stays unchanged, so undo and spell checking work as usual.
struct ShownFormula {
    picture: gtk::Picture,
    mark: gtk::TextMark,
    size: (f64, f64),
}

/// Formats the field's text again and hides the signs outside the cursor's
/// line, or in source mode shows plain monospace text.
fn style(view: &gtk::TextView, source_mode: bool, preview: &Rc<RefCell<Preview>>) {
    let buffer = view.buffer();
    view.set_monospace(source_mode);
    let text = markdown(&buffer);
    let Analysis {
        styles,
        signs,
        formulas,
    } = match source_mode {
        true => Analysis::default(),
        false => analyze(&text),
    };
    // Positions in GTK are characters, in the parser bytes.
    let char_at = |byte: usize| text[..byte.min(text.len())].chars().count() as i32;
    let iter_at = |byte: usize| buffer.iter_at_offset(char_at(byte));
    let cursor_line = buffer.iter_at_mark(&buffer.get_insert()).line();
    let off_cursor_line = |range: &Range<usize>| {
        let (first, last) = (iter_at(range.start).line(), iter_at(range.end).line());
        !(first..=last).contains(&cursor_line)
    };

    clear_formulas(view, preview);
    remove_tags(&buffer);
    for styled in &styles {
        buffer.apply_tag_by_name(
            styled.tag,
            &iter_at(styled.range.start),
            &iter_at(styled.range.end),
        );
    }
    for (sign, block) in signs {
        if off_cursor_line(&block) {
            buffer.apply_tag_by_name(HIDDEN, &iter_at(sign.start), &iter_at(sign.end));
        }
    }
    for (range, formula) in &formulas {
        if off_cursor_line(range)
            && let Some(typeset) = typeset(view, formula, preview)
        {
            show_formula(
                view,
                &iter_at(range.start),
                &iter_at(range.end),
                &typeset,
                preview,
            );
        }
    }
    // The text is laid out again in the background; the pictures follow
    // once that is done.
    glib::idle_add_local_once({
        let view = view.downgrade();
        let preview = Rc::downgrade(preview);
        move || {
            if let (Some(view), Some(preview)) = (view.upgrade(), preview.upgrade()) {
                place_formulas(&view, &preview.borrow());
            }
        }
    });
}

/// Shows `typeset` over the formula from `start` to `end`, see
/// `ShownFormula`.
fn show_formula(
    view: &gtk::TextView,
    start: &gtk::TextIter,
    end: &gtk::TextIter,
    typeset: &Typeset,
    preview: &RefCell<Preview>,
) {
    let buffer = view.buffer();
    let mut first_end = *start;
    first_end.forward_char();
    buffer.apply_tag_by_name(HIDDEN, &first_end, end);
    buffer.remove_tag_by_name(HIDDEN, start, &first_end);

    // The first character, a dollar sign, is shrunk to a dot (GTK ignores
    // the alpha of a tag's color, so it cannot be made see-through), widened
    // to the picture's width, and its line made tall enough.
    let layout = view.create_pango_layout(Some("$"));
    if let Some(mut font) = view.pango_context().font_description() {
        font.set_size(((f64::from(font.size()) * SIGN_SCALE) as i32).max(1));
        layout.set_font_description(Some(&font));
    }
    let (sign_width, line_height) = layout.pixel_size();
    let spacing = (typeset.width - f64::from(sign_width)).max(0.0) * f64::from(pango::SCALE);
    let extra = ((typeset.height - f64::from(line_height)) / 2.0)
        .max(0.0)
        .ceil() as i32;
    let tag = preview
        .borrow_mut()
        .room_tags
        .entry((spacing as i32, extra))
        .or_insert_with(|| {
            let tag = gtk::TextTag::builder()
                .foreground_rgba(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0))
                .scale(SIGN_SCALE)
                .letter_spacing(spacing as i32)
                .pixels_above_lines(extra)
                .pixels_below_lines(extra)
                .build();
            buffer.tag_table().add(&tag);
            tag
        })
        .clone();
    buffer.apply_tag(&tag, start, &first_end);

    let unused = preview.borrow_mut().unused.pop();
    let picture = unused.unwrap_or_else(|| {
        let picture = gtk::Picture::builder()
            .can_shrink(true)
            .can_target(false)
            .build();
        view.add_overlay(&picture, 0, 0);
        picture
    });
    picture.set_paintable(Some(&typeset.texture));
    picture.set_size_request(typeset.width.ceil() as i32, typeset.height.ceil() as i32);
    picture.set_visible(true);
    preview.borrow_mut().shown.push(ShownFormula {
        picture,
        mark: buffer.create_mark(None, start, true),
        size: (typeset.width, typeset.height),
    });
}

/// Moves the pictures over the characters that keep room for them.
fn place_formulas(view: &gtk::TextView, preview: &Preview) {
    let buffer = view.buffer();
    for shown in &preview.shown {
        if shown.mark.is_deleted() {
            continue;
        }
        let place = view.iter_location(&buffer.iter_at_mark(&shown.mark));
        let (_, height) = shown.size;
        let y = f64::from(place.y()) + (f64::from(place.height()) - height) / 2.0;
        view.move_overlay(&shown.picture, place.x(), y.round() as i32);
    }
}

/// Takes away every typeset formula, showing their sources again.
fn clear_formulas(view: &gtk::TextView, preview: &RefCell<Preview>) {
    let buffer = view.buffer();
    let mut preview = preview.borrow_mut();
    let preview = &mut *preview;
    for shown in preview.shown.drain(..) {
        shown.picture.set_visible(false);
        preview.unused.push(shown.picture);
        buffer.delete_mark(&shown.mark);
    }
    let (start, end) = buffer.bounds();
    for tag in preview.room_tags.values() {
        buffer.remove_tag(tag, &start, &end);
    }
}

/// `formula` typeset in the field's text color and font size, or `None` if
/// it cannot be typeset. Each is typeset once and kept.
fn typeset(view: &gtk::TextView, formula: &Formula, preview: &RefCell<Preview>) -> Option<Typeset> {
    let color = view.color();
    let rgb = [color.red(), color.green(), color.blue()].map(|part| (part * 255.0).round() as u8);
    let font = view.pango_context().font_description()?;
    let points = font.size() as f32 / pango::SCALE as f32;
    // Logical pixels; sizes not given in pixels are in points at 96 dpi.
    let size = if font.is_size_absolute() {
        points
    } else {
        points * 96.0 / 72.0
    };
    let scale = view.scale_factor();
    let key = (formula.clone(), rgb, size.to_bits(), scale);
    if let Some(made) = preview.borrow().made.get(&key) {
        return made.clone();
    }
    // Drawn at the screen's resolution and shown at its size in logical
    // pixels, so it stays sharp on HiDPI screens.
    let made =
        kritzel_text::typeset_formula(&formula.source, size, formula.display).and_then(|typeset| {
            let raster =
                kritzel_render::formula_raster(&typeset, scale as f32, (rgb[0], rgb[1], rgb[2]))?;
            Some(Typeset {
                texture: crate::canvas::texture_from(&raster),
                width: f64::from(typeset.width),
                height: f64::from(typeset.ascent + typeset.descent),
            })
        });
    let made_so_far = &mut preview.borrow_mut().made;
    if made_so_far.len() >= MAX_TYPESET {
        made_so_far.clear();
    }
    made_so_far.insert(key, made.clone());
    made
}

/// What the live preview found in the text, see `analyze`.
#[derive(Default)]
struct Analysis {
    styles: Vec<Styled>,
    signs: Vec<Sign>,
    /// Formulas with the range of their source, dollar signs included.
    formulas: Vec<(Range<usize>, Formula)>,
}

/// The styling of `text`, and its Markdown signs, each with the range of
/// the element it belongs to: the signs show while the cursor is on one of
/// the element's lines.
fn analyze(text: &str) -> Analysis {
    let mut styles = Vec::new();
    let mut signs = Vec::new();
    let mut formulas = Vec::new();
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
            Event::InlineMath(ref source) | Event::DisplayMath(ref source) => {
                styles.push(Styled {
                    tag: "math",
                    range: range.clone(),
                });
                let dollars = leading('$');
                sign_pair(&mut signs, &range, dollars, dollars);
                formulas.push((
                    range.clone(),
                    Formula {
                        source: source.to_string(),
                        display: matches!(event, Event::DisplayMath(_)),
                    },
                ));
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
    Analysis {
        styles,
        signs,
        formulas,
    }
}

/// A sign of `before` bytes at the start of `range` and one of `after`
/// bytes at its end.
fn sign_pair(signs: &mut Vec<Sign>, range: &Range<usize>, before: usize, after: usize) {
    if range.len() >= before + after {
        signs.push((range.start..range.start + before, range.clone()));
        signs.push((range.end - after..range.end, range.clone()));
    }
}

/// Names of the tags for text in the colors of `kritzel_text`, counted from
/// 1; the first is not used.
const COLOR_TAGS: [&str; kritzel_text::COLORS + 1] = [
    "", "color-1", "color-2", "color-3", "color-4", "color-5", "color-6", "color-7",
];

/// Names of the tags for markers in those colors; the first is the usual
/// marker.
const MARK_TAGS: [&str; kritzel_text::COLORS + 1] = [
    "mark", "mark-1", "mark-2", "mark-3", "mark-4", "mark-5", "mark-6", "mark-7",
];

/// Finds `==highlights==`, `=={red}highlights==` and `{red}colored{/red}`
/// text in a piece of text starting at byte `offset`. A sign without its
/// partner stays as it is.
fn highlights(source: &str, offset: usize, styles: &mut Vec<Styled>, signs: &mut Vec<Sign>) {
    // Where the open highlight and the open colored text began, with the
    // length of their opening signs and their colors.
    let mut mark: Option<(usize, usize, usize)> = None;
    let mut colored: Option<(usize, usize, usize)> = None;
    let mut at = 0;
    while at < source.len() {
        let Some((sign, len)) = kritzel_text::sign_at(&source[at..]) else {
            at += source[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        match (sign, mark, colored) {
            (kritzel_text::Sign::Highlight { color }, None, _) => mark = Some((at, len, color)),
            (kritzel_text::Sign::Highlight { .. }, Some((start, open_len, color)), _) => {
                let range = offset + start..offset + at + len;
                add_styled(styles, signs, MARK_TAGS[color], range, open_len, len);
                mark = None;
            }
            (kritzel_text::Sign::Color(color), _, _) => colored = Some((at, len, color)),
            (kritzel_text::Sign::EndColor, _, Some((start, open_len, color))) => {
                let range = offset + start..offset + at + len;
                add_styled(styles, signs, COLOR_TAGS[color], range, open_len, len);
                colored = None;
            }
            (kritzel_text::Sign::EndColor, _, None) => {}
        }
        at += len;
    }
}

/// Styles `range` with `tag` and hides its signs of `before` and `after`
/// bytes at the start and end.
fn add_styled(
    styles: &mut Vec<Styled>,
    signs: &mut Vec<Sign>,
    tag: &'static str,
    range: Range<usize>,
    before: usize,
    after: usize,
) {
    styles.push(Styled {
        tag,
        range: range.clone(),
    });
    sign_pair(signs, &range, before, after);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_items_are_found() {
        for item in ["- a", "  * b", "+ c", "1. d", "    12) e"] {
            assert!(is_list_item(item), "{item}");
        }
        for other in ["", "text", "-a", "1.a", "**bold**", "-"] {
            assert!(!is_list_item(other), "{other}");
        }
    }

    #[test]
    fn brackets_and_signs_close_themselves() {
        let done = |before, after, typed| completion(before, after, typed);
        assert_eq!(done("a ", "", '('), Some(Completion::new(0, "()", 1)));
        assert_eq!(done("a ", "", '*'), Some(Completion::new(0, "**", 1)));
        assert_eq!(done("a ", "", '$'), Some(Completion::new(0, "$$", 1)));
        // Not in front of a word, in a word, or as a bullet.
        assert_eq!(done("a ", "word", '('), None);
        assert_eq!(done("snake", "", '_'), None);
        assert_eq!(done("", "", '*'), None);
        assert_eq!(done("a", "", 'b'), None);
    }

    #[test]
    fn closing_characters_are_stepped_over() {
        assert_eq!(completion("(a", ")", ')'), Some(Completion::new(1, ")", 0)));
        assert_eq!(
            completion("**a", "**", '*'),
            Some(Completion::new(1, "*", 0))
        );
        assert_eq!(completion("(a", "", ')'), None);
    }

    #[test]
    fn doubled_signs_make_longer_pairs_and_blocks() {
        assert_eq!(completion("*", "*", '*'), Some(Completion::new(0, "**", 1)));
        assert_eq!(
            completion("$", "$", '$'),
            Some(Completion::new(1, "$\n\n$$", 3))
        );
        assert_eq!(
            completion("``", "``", '`'),
            Some(Completion::new(2, "`\n\n```", 4))
        );
        // Mid-line a doubled dollar sign stays inline math.
        assert_eq!(
            completion("a $", "$", '$'),
            Some(Completion::new(0, "$$", 1))
        );
    }

    #[test]
    fn backspace_removes_empty_pairs() {
        assert!(removes_pair("a(", ")"));
        assert!(removes_pair("`", "`"));
        assert!(!removes_pair("(", "]"));
        assert!(!removes_pair("*", "*"));
        assert!(!removes_pair("", ")"));
    }

    #[test]
    fn enter_continues_lists() {
        assert_eq!(list_continuation("- a").as_deref(), Some("- "));
        assert_eq!(list_continuation("  * a").as_deref(), Some("  * "));
        assert_eq!(list_continuation("9. a").as_deref(), Some("10. "));
        assert_eq!(list_continuation("> a").as_deref(), Some("> "));
        assert_eq!(list_continuation("- ").as_deref(), Some(""));
        assert_eq!(list_continuation("text"), None);
        assert_eq!(list_continuation("**bold**"), None);
        assert_eq!(list_continuation("-a"), None);
    }

    #[test]
    fn outdenting_takes_one_level() {
        assert_eq!(outdent_width("        - a"), LIST_INDENT);
        assert_eq!(outdent_width("  - a"), 2);
        assert_eq!(outdent_width("\t- a"), 1);
        assert_eq!(outdent_width("- a"), 0);
    }

    /// The signs of `text` as the text they hide.
    fn signs(text: &str) -> Vec<&str> {
        analyze(text)
            .signs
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
        let styles = analyze("## Topic\n**x**").styles;
        let tags: Vec<&str> = styles.iter().map(|styled| styled.tag).collect();
        assert_eq!(tags, ["h2", "strong"]);
    }

    #[test]
    fn formulas_are_found_with_their_source() {
        let text = "a $x^2$ b\n\n$$\\frac{1}{2}$$";
        let formulas = analyze(text).formulas;
        let found: Vec<(&str, &str, bool)> = formulas
            .iter()
            .map(|(range, formula)| {
                (
                    &text[range.clone()],
                    formula.source.as_str(),
                    formula.display,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("$x^2$", "x^2", false),
                ("$$\\frac{1}{2}$$", "\\frac{1}{2}", true)
            ]
        );
    }
}
