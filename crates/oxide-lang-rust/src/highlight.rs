//! A tiny lexical highlighter for Rust. Stands in for real syntax
//! highlighting (tree-sitter + semantic tokens, D-072). Moved here from
//! `oxide-editor`: language code belongs in its language crate (D-070,
//! ADR 0006).

use std::ops::Range;

use oxide_render::Color;
use oxide_ui::theme;

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "Self", "self", "static",
    "struct", "super", "trait", "type", "unsafe", "use", "where", "while", "true", "false",
];

/// Byte-range color spans for one line.
pub fn rust_like(line: &str) -> Vec<(Range<usize>, Color)> {
    let mut spans = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            spans.push((i..b.len(), theme::syntax_fg("comment")));
            break;
        } else if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            spans.push((start..i, theme::syntax_fg("string")));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            spans.push((start..i, theme::syntax_fg("number")));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let color = if KEYWORDS.contains(&word) {
                Some(theme::syntax_fg("keyword"))
            } else if b.get(i) == Some(&b'(') || b.get(i) == Some(&b'!') {
                Some(theme::syntax_fg("function"))
            } else if word.as_bytes()[0].is_ascii_uppercase() {
                Some(theme::syntax_fg("type"))
            } else {
                None
            };
            if let Some(color) = color {
                spans.push((start..i, color));
            }
        } else {
            i += 1;
        }
    }
    spans
}
