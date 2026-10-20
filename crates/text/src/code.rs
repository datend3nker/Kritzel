//! Highlighting of code blocks with a language, such as ```` ```rust ````
//! (roadmap E14.3).
//!
//! A small tokenizer instead of a full grammar per language: comments,
//! strings, numbers and the keywords common to many languages get their
//! color. That covers what notes usually hold, short snippets, without a
//! large library of grammars.

use crate::Ink;

/// Words that are keywords in at least one common language.
const KEYWORDS: &[&str] = &[
    "and",
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "def",
    "default",
    "defer",
    "do",
    "elif",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "fn",
    "for",
    "from",
    "func",
    "function",
    "go",
    "if",
    "impl",
    "import",
    "in",
    "interface",
    "is",
    "lambda",
    "let",
    "loop",
    "match",
    "mod",
    "mut",
    "new",
    "nil",
    "None",
    "not",
    "null",
    "or",
    "package",
    "pass",
    "pub",
    "raise",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "trait",
    "True",
    "False",
    "true",
    "try",
    "type",
    "use",
    "var",
    "void",
    "where",
    "while",
    "with",
    "yield",
];

/// How a language starts a comment that runs to the end of the line.
fn comment_starts(language: &str) -> &'static [&'static str] {
    match language {
        "python" | "py" | "sh" | "bash" | "zsh" | "shell" | "toml" | "yaml" | "yml" | "ruby"
        | "rb" | "r" | "perl" | "make" | "makefile" | "dockerfile" => &["#"],
        "sql" | "lua" | "haskell" | "hs" => &["--"],
        "tex" | "latex" | "matlab" | "octave" => &["%"],
        "c" | "cpp" | "c++" | "rust" | "rs" | "go" | "java" | "javascript" | "js"
        | "typescript" | "ts" | "kotlin" | "swift" | "csharp" | "cs" | "dart" | "scala" => &["//"],
        _ => &["//", "#"],
    }
}

/// `text` split into pieces, each with the ink it is drawn in, or `None`
/// for the normal text color.
pub(crate) fn highlight<'a>(text: &'a str, language: &str) -> Vec<(&'a str, Option<Ink>)> {
    let comments = comment_starts(language);
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (length, ink) = next_token(rest, comments);
        pieces.push((&rest[..length], ink));
        rest = &rest[length..];
    }
    pieces
}

/// The length in bytes of the token at the start of `text`, and its ink.
fn next_token(text: &str, comments: &[&str]) -> (usize, Option<Ink>) {
    let first = text.chars().next().expect("text is not empty");
    if comments.iter().any(|start| text.starts_with(start)) {
        return (text.find('\n').unwrap_or(text.len()), Some(Ink::Comment));
    }
    if first == '"' || first == '\'' {
        return (string_length(text, first), Some(Ink::String));
    }
    if first.is_ascii_digit() {
        let length = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
            .unwrap_or(text.len());
        return (length, Some(Ink::Number));
    }
    if first.is_alphabetic() || first == '_' {
        let length = text
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let ink = KEYWORDS.contains(&&text[..length]).then_some(Ink::Keyword);
        return (length, ink);
    }
    (first.len_utf8(), None)
}

/// The length of the string starting at `text` with `quote`, up to and
/// with its closing quote, or to the end of the line if it has none.
fn string_length(text: &str, quote: char) -> usize {
    let mut escaped = false;
    for (index, c) in text.char_indices().skip(1) {
        match c {
            '\n' => return index,
            '\\' if !escaped => escaped = true,
            c if c == quote && !escaped => return index + c.len_utf8(),
            _ => escaped = false,
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inked<'a>(text: &'a str, language: &str) -> Vec<(&'a str, Ink)> {
        highlight(text, language)
            .into_iter()
            .filter_map(|(piece, ink)| Some((piece, ink?)))
            .collect()
    }

    #[test]
    fn rust_code_gets_colors() {
        let code = "let x = \"hi\\\"\"; // note\nfn f() -> u8 { 42 }";
        assert_eq!(
            inked(code, "rust"),
            [
                ("let", Ink::Keyword),
                ("\"hi\\\"\"", Ink::String),
                ("// note", Ink::Comment),
                ("fn", Ink::Keyword),
                ("42", Ink::Number),
            ]
        );
    }

    #[test]
    fn python_comments_start_with_a_hash() {
        assert_eq!(
            inked("x = 1  # one", "python"),
            [("1", Ink::Number), ("# one", Ink::Comment)]
        );
        // In Rust, `#` is not a comment.
        assert!(inked("#[test]", "rust").is_empty());
    }

    #[test]
    fn pieces_cover_the_whole_text() {
        let text = "for i in range(3): print('ä')";
        let pieces = highlight(text, "python");
        assert_eq!(
            pieces.iter().map(|(piece, _)| *piece).collect::<String>(),
            text
        );
    }
}
