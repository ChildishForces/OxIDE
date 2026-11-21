//! Semantic highlighting (D-078): the language server's semantic tokens,
//! layered over tree-sitter's colours (ADR 0005). tree-sitter colours a
//! file at once and on every keystroke; the server adds what only analysis
//! knows (a call to a macro vs a function, a trait vs a struct, a constant,
//! an unresolved name) a few ms to a few hundred ms later.
//!
//! - Tokens arrive in LSP positions (line, UTF-16 column) and become byte
//!   columns per row, each with a highlight capture from the profile's
//!   `semantic_capture`, so the theme colours both layers alike.
//! - **Edits** drop the tokens on the rows they touch (tree-sitter's colours
//!   show there until fresh tokens arrive) and shift the rows below.
//! - Where a token has a capture it overrides the grammar's colour; a
//!   capture with no theme colour means the plain text colour.

use std::ops::Range;

use oxide_lsp::SemanticToken;
use oxide_render::Color;
use oxide_syntax::Rope;
use oxide_text::TextChange;

/// Coloured byte ranges per row.
pub type Rows = Vec<Vec<(Range<usize>, Color)>>;

/// Convert tokens (sorted, as servers send them) to captured byte ranges
/// per row of `rope`. `capture` gives a token's capture from its type and
/// modifier bits; tokens without one are dropped.
pub fn token_rows(
    rope: &Rope,
    tokens: &[SemanticToken],
    mut capture: impl FnMut(u32, u32) -> Option<&'static str>,
) -> Vec<Vec<(Range<usize>, &'static str)>> {
    let lines = rope.len_lines();
    let mut out = vec![Vec::new(); lines];
    let mut i = 0;
    while i < tokens.len() {
        let row = tokens[i].line as usize;
        let mut end = i;
        while end < tokens.len() && tokens[end].line == tokens[i].line {
            end += 1;
        }
        if row < lines {
            out[row] = line_tokens(rope, row, &tokens[i..end], &mut capture);
        }
        i = end;
    }
    out
}

/// One row's tokens (sorted by start) as byte ranges, walking the line's
/// characters once.
fn line_tokens(
    rope: &Rope,
    row: usize,
    tokens: &[SemanticToken],
    capture: &mut impl FnMut(u32, u32) -> Option<&'static str>,
) -> Vec<(Range<usize>, &'static str)> {
    let line = rope.line(row);
    let mut chars = line.chars().take_while(|&c| c != '\n' && c != '\r');
    let (mut u16, mut byte) = (0u32, 0usize);
    // Byte column at UTF-16 column `target` (clamped to the line's end).
    let mut advance = |target: u32| {
        while u16 < target {
            let Some(c) = chars.next() else { break };
            u16 += c.len_utf16() as u32;
            byte += c.len_utf8();
        }
        byte
    };
    let mut out = Vec::new();
    for t in tokens {
        let Some(name) = capture(t.ty, t.mods) else {
            advance(t.start + t.length);
            continue;
        };
        let a = advance(t.start);
        let b = advance(t.start + t.length);
        if a < b {
            out.push((a..b, name));
        }
    }
    out
}

/// Keep `rows` aligned with the text through `changes` (in order): rows an
/// edit touches lose their tokens; rows below move with the edit.
pub fn edited(rows: &mut Rows, changes: &[TextChange]) {
    if rows.is_empty() {
        return;
    }
    for c in changes {
        let first = c.start_point.0.min(rows.len());
        let last = (c.old_end_point.0 + 1).min(rows.len());
        let new_rows = c.text.matches('\n').count() + 1;
        rows.splice(
            first..last.max(first),
            std::iter::repeat_n(Vec::new(), new_rows),
        );
    }
}

/// `top` painted over `base` (both sorted and non-overlapping): base spans
/// are cut where top spans cover them.
pub fn overlay(
    base: Vec<(Range<usize>, Color)>,
    top: &[(Range<usize>, Color)],
) -> Vec<(Range<usize>, Color)> {
    if top.is_empty() {
        return base;
    }
    let mut out = Vec::with_capacity(base.len() + top.len());
    let mut t = 0;
    for (range, color) in base {
        let mut start = range.start;
        // Skip top spans that end before this one starts.
        while t < top.len() && top[t].0.end <= start {
            t += 1;
        }
        let mut k = t;
        while start < range.end {
            match top.get(k) {
                Some((r, _)) if r.start < range.end => {
                    if r.start > start {
                        out.push((start..r.start, color));
                    }
                    start = start.max(r.end);
                    k += 1;
                }
                _ => {
                    out.push((start..range.end, color));
                    break;
                }
            }
        }
    }
    out.extend(top.iter().cloned());
    out.sort_by_key(|(r, _)| r.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Color = Color::hex(0x111111);
    const B: Color = Color::hex(0x222222);

    fn tok(line: u32, start: u32, length: u32, ty: u32) -> SemanticToken {
        SemanticToken {
            line,
            start,
            length,
            ty,
            mods: 0,
        }
    }

    #[test]
    fn tokens_become_byte_columns() {
        // 'é' is 2 bytes and 1 UTF-16 unit; '😀' is 4 bytes and 2 units.
        let rope = Rope::from_str("let é = 1;\n😀 foo\nlast");
        let tokens = [
            tok(0, 0, 3, 0),
            tok(0, 4, 1, 1),
            tok(1, 3, 3, 1),
            tok(2, 0, 9, 1),
        ];
        let rows = token_rows(&rope, &tokens, |ty, _| {
            Some(["keyword", "variable"][ty as usize])
        });
        assert_eq!(rows[0], vec![(0..3, "keyword"), (4..6, "variable")]);
        assert_eq!(rows[1], vec![(5..8, "variable")]);
        assert_eq!(rows[2], vec![(0..4, "variable")], "clamped to the line");
    }

    #[test]
    fn tokens_without_a_capture_are_dropped() {
        let rope = Rope::from_str("a + b");
        let tokens = [tok(0, 0, 1, 0), tok(0, 2, 1, 1), tok(0, 4, 1, 0)];
        let rows = token_rows(&rope, &tokens, |ty, _| (ty == 0).then_some("variable"));
        assert_eq!(rows[0], vec![(0..1, "variable"), (4..5, "variable")]);
    }

    #[test]
    fn edits_clear_touched_rows_and_shift_the_rest() {
        let mut rows: Rows = (0..4).map(|i| vec![(0..1, Color::hex(i))]).collect();
        // Insert "x\ny" on row 1: row 1 splits into two touched rows.
        edited(
            &mut rows,
            &[TextChange {
                start: (1, 0),
                end: (1, 0),
                text: "x\ny".into(),
                start_byte: 0,
                old_end_byte: 0,
                start_point: (1, 0),
                old_end_point: (1, 0),
            }],
        );
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], vec![(0..1, Color::hex(0))]);
        assert!(rows[1].is_empty() && rows[2].is_empty());
        assert_eq!(rows[3], vec![(0..1, Color::hex(2))]);
        // Delete rows 0..=2 down to one row.
        edited(
            &mut rows,
            &[TextChange {
                start: (0, 0),
                end: (2, 0),
                text: String::new(),
                start_byte: 0,
                old_end_byte: 0,
                start_point: (0, 0),
                old_end_point: (2, 0),
            }],
        );
        assert_eq!(rows.len(), 3);
        assert!(rows[0].is_empty());
        assert_eq!(rows[1], vec![(0..1, Color::hex(2))]);
    }

    #[test]
    fn overlay_cuts_base_spans() {
        let base = vec![(0..10, A), (12..14, A)];
        let top = [(2..4, B), (6..7, B), (9..13, B)];
        assert_eq!(
            overlay(base, &top),
            vec![
                (0..2, A),
                (2..4, B),
                (4..6, A),
                (6..7, B),
                (7..9, A),
                (9..13, B),
                (13..14, A),
            ]
        );
        assert_eq!(overlay(vec![(0..3, A)], &[(0..3, B)]), vec![(0..3, B)]);
        assert_eq!(overlay(vec![], &[(1..2, B)]), vec![(1..2, B)]);
    }
}
