//! Conversion between Markdown and HTML, for the clipboard: pasted HTML
//! from a browser or office app becomes the Markdown of a text box, and
//! copied text boxes go out as HTML next to their Markdown.

use pulldown_cmark::{Options, Parser, html};

/// The Markdown for `html`, as pasted from another app: headings, emphasis,
/// lists, links, code and tables stay. Anything it cannot convert is left
/// out; HTML that cannot be read at all comes back as an empty string.
pub fn markdown_from_html(html: &str) -> String {
    // Scripts, styles and the like carry no text for the note.
    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["script", "style", "head", "meta", "link", "title"])
        .build();
    converter
        .convert(html)
        .map(|markdown| markdown.trim().to_owned())
        .unwrap_or_default()
}

/// `markdown` as HTML, with the extensions the text boxes know: tables,
/// task lists, strikethrough and footnotes.
pub fn html_from_markdown(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut output = String::new();
    html::push_html(&mut output, Parser::new_ext(markdown, options));
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_page_keeps_headings_emphasis_and_lists() {
        let html = "<html><head><title>x</title><style>p{}</style></head><body>\
                    <h1>Title</h1><p>Some <b>bold</b> and <i>italic</i> text.</p>\
                    <ul><li>one</li><li>two</li></ul></body></html>";
        let markdown = markdown_from_html(html);
        assert!(markdown.starts_with("# Title"), "{markdown}");
        assert!(markdown.contains("**bold**"), "{markdown}");
        assert!(
            markdown.contains("*italic*") || markdown.contains("_italic_"),
            "{markdown}"
        );
        assert!(
            markdown.contains("one") && markdown.contains("two"),
            "{markdown}"
        );
        assert!(!markdown.contains("p{}"), "{markdown}");
    }

    #[test]
    fn markdown_goes_out_as_html() {
        let html = html_from_markdown("## Topic\n\n- [x] done\n\n~~old~~");
        assert!(html.contains("<h2>Topic</h2>"), "{html}");
        assert!(html.contains("checkbox"), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
    }
}
