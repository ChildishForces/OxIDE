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
//!   capture with no theme colour means the plain text colour. Styles
//!   (underline for mutable bindings, strikethrough for deprecated items)
//!   add to the grammar's (D-079).

use std::ops::Range;

use oxide_lsp::SemanticToken;
use oxide_syntax::Rope;
use oxide_text::TextChange;

use crate::syntax_theme::Highlight;

/// Styled byte ranges per row.
pub type Rows = Vec<Vec<(Range<usize>, Highlight)>>;

/// Convert tokens (sorted, as servers send them) to styled byte ranges per
/// row of `rope`. `style` gives a token's look from its type and modifier
/// bits; tokens without one are dropped.
pub fn token_rows<T: Clone>(
    rope: &Rope,
    tokens: &[SemanticToken],
    mut style: impl FnMut(u32, u32) -> Option<T>,
) -> Vec<Vec<(Range<usize>, T)>> {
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
            out[row] = line_tokens(rope, row, &tokens[i..end], &mut style);
        }
        i = end;
    }
    out
}

/// One row's tokens (sorted by start) as byte ranges, walking the line's
/// characters once.
fn line_tokens<T>(
    rope: &Rope,
    row: usize,
    tokens: &[SemanticToken],
    style: &mut impl FnMut(u32, u32) -> Option<T>,
) -> Vec<(Range<usize>, T)> {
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
        let Some(name) = style(t.ty, t.mods) else {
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

/// Styles at byte ranges of `rope`'s text, in the order given (a later one
/// painted over an earlier one where they overlap), as styled rows: a
/// range over several lines is split at each, without the line breaks
/// (annotators', D-1797046249). At most `max_pieces` row pieces are made;
/// the flag says the rest were left out. Only lines with text are
/// visited, so the work is bounded by the pieces made plus two lines a
/// range, however many empty lines a range spans. Styles here never
/// protect what's below them (`protect` is cleared).
pub fn byte_rows(
    rope: &Rope,
    styled: Vec<(Range<usize>, Highlight)>,
    max_pieces: usize,
) -> (Rows, bool) {
    // Each line's first byte and its text's length (without its break,
    // `\n` or `\r\n`), worked out once.
    let mut starts = Vec::with_capacity(rope.len_lines());
    let mut text_lens = Vec::with_capacity(rope.len_lines());
    let mut at = 0;
    for line in rope.lines() {
        let mut text_len = line.len_bytes();
        for _ in 0..2 {
            if text_len > 0 && matches!(line.byte(text_len - 1), b'\n' | b'\r') {
                text_len -= 1;
            }
        }
        starts.push(at);
        text_lens.push(text_len);
        at += line.len_bytes();
    }
    let line_of = |byte: usize| starts.partition_point(|&s| s <= byte).saturating_sub(1);
    // The lines with text, so a range over many empty lines skips them.
    let texts: Vec<usize> = (0..starts.len()).filter(|&i| text_lens[i] > 0).collect();
    // Each row's pieces, in the order given.
    let mut pieces: Rows = vec![Vec::new(); starts.len()];
    let (len, mut made, mut cut) = (rope.len_bytes(), 0, false);
    'ranges: for (r, h) in styled {
        let (start, end) = (r.start.min(len), r.end.min(len));
        if start >= end {
            continue;
        }
        let h = Highlight {
            protect: false,
            ..h
        };
        let (first, last) = (line_of(start), line_of(end - 1));
        let from = texts.partition_point(|&i| i < first);
        let to = texts.partition_point(|&i| i <= last);
        // Every line here but the first has a piece: a range spanning a
        // line with text covers some of it.
        for &row in &texts[from..to] {
            let a = start.max(starts[row]) - starts[row];
            let z = (end - starts[row]).min(text_lens[row]);
            if a < z {
                if made == max_pieces {
                    cut = true;
                    break 'ranges;
                }
                pieces[row].push((a..z, h));
                made += 1;
            }
        }
    }
    for row in &mut pieces {
        if row.len() < 2 {
            continue;
        }
        // Usually none overlap (brackets): sorted, they're the row as is.
        let mut sorted = row.clone();
        sorted.sort_by_key(|(r, _)| r.start);
        *row = if sorted.windows(2).all(|w| w[0].0.end <= w[1].0.start) {
            sorted
        } else {
            layered(row)
        };
    }
    (pieces, cut)
}

/// Overlapping pieces of a row, each painted over the ones before it, in
/// one sweep. None protects (`byte_rows` clears it), so a stretch's style
/// is the latest covering piece's colour (that has one) with every
/// covering piece's styles: kept as the pieces start and end, it costs
/// O(log n) a point, O(n log n) in all however deeply they overlap.
fn layered(row: &[(Range<usize>, Highlight)]) -> Vec<(Range<usize>, Highlight)> {
    let mut events: Vec<(usize, bool, usize)> = Vec::with_capacity(row.len() * 2);
    for (i, (r, _)) in row.iter().enumerate() {
        events.push((r.start, true, i));
        events.push((r.end, false, i));
    }
    events.sort_unstable_by_key(|e| e.0);
    // The covering pieces with a colour, by order, and how many cover
    // with each style (bold, italic, underline, strikethrough).
    let mut colored = std::collections::BTreeSet::new();
    let (mut covering, mut styles) = (0usize, [0usize; 4]);
    let mut out: Vec<(Range<usize>, Highlight)> = Vec::new();
    let mut k = 0;
    while k < events.len() {
        let at = events[k].0;
        while k < events.len() && events[k].0 == at {
            let (_, starts, i) = events[k];
            let h = row[i].1;
            if h.color.is_some() {
                if starts {
                    colored.insert(i);
                } else {
                    colored.remove(&i);
                }
            }
            let flags = [h.bold, h.italic, h.underline, h.strikethrough];
            for (n, on) in styles.iter_mut().zip(flags) {
                if on {
                    *n = if starts { *n + 1 } else { *n - 1 };
                }
            }
            covering = if starts { covering + 1 } else { covering - 1 };
            k += 1;
        }
        let Some(&(next, _, _)) = events.get(k) else {
            break;
        };
        if covering == 0 {
            continue;
        }
        let h = Highlight {
            color: colored.last().and_then(|&i| row[i].1.color),
            bold: styles[0] > 0,
            italic: styles[1] > 0,
            underline: styles[2] > 0,
            strikethrough: styles[3] > 0,
            protect: false,
        };
        match out.last_mut() {
            Some((r, last)) if r.end == at && *last == h => r.end = next,
            _ => out.push((at..next, h)),
        }
    }
    out
}

/// `top` painted over `base` (each sorted and non-overlapping): where
/// both cover a byte, `merge(Some(base), top)`; where only `top` does,
/// `merge(None, top)`. Equal neighbours are joined.
pub fn overlay<T: Copy + PartialEq>(
    base: &[(Range<usize>, T)],
    top: &[(Range<usize>, T)],
    merge: impl Fn(Option<T>, T) -> T,
) -> Vec<(Range<usize>, T)> {
    if top.is_empty() {
        return base.to_vec();
    }
    let mut cuts: Vec<usize> = base
        .iter()
        .chain(top)
        .flat_map(|(r, _)| [r.start, r.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(Range<usize>, T)> = Vec::with_capacity(base.len() + top.len());
    let (mut b, mut t) = (0, 0);
    for w in cuts.windows(2) {
        let (a, z) = (w[0], w[1]);
        while b < base.len() && base[b].0.end <= a {
            b += 1;
        }
        while t < top.len() && top[t].0.end <= a {
            t += 1;
        }
        let under = base.get(b).filter(|(r, _)| r.start <= a).map(|(_, v)| *v);
        let over = top.get(t).filter(|(r, _)| r.start <= a).map(|(_, v)| *v);
        let v = match (under, over) {
            (u, Some(o)) => merge(u, o),
            (Some(u), None) => u,
            (None, None) => continue,
        };
        match out.last_mut() {
            Some((r, last)) if r.end == a && *last == v => r.end = z,
            _ => out.push((a..z, v)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use oxide_render::Color;

    const A: u32 = 1;
    const B: u32 = 2;

    fn h(hex: u32) -> Highlight {
        Highlight {
            color: Some(Color::hex(hex)),
            ..Highlight::default()
        }
    }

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
        let mut rows: Rows = (0..4).map(|i| vec![(0..1, h(i))]).collect();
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
        assert_eq!(rows[0], vec![(0..1, h(0))]);
        assert!(rows[1].is_empty() && rows[2].is_empty());
        assert_eq!(rows[3], vec![(0..1, h(2))]);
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
        assert_eq!(rows[1], vec![(0..1, h(2))]);
    }

    #[test]
    fn overlay_cuts_base_spans() {
        let replace = |_: Option<u32>, t: u32| t;
        let base = vec![(0..10, A), (12..14, A)];
        let top = [(2..4, B), (6..7, B), (9..13, B)];
        assert_eq!(
            overlay(&base, &top, replace),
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
        assert_eq!(
            overlay(&[(0..3, A)], &[(0..3, B)], replace),
            vec![(0..3, B)]
        );
        assert_eq!(overlay(&[], &[(1..2, B)], replace), vec![(1..2, B)]);
    }

    #[test]
    fn overlay_merges_where_both_cover() {
        // Sum where both cover, to see which parts merged.
        let add = |u: Option<u32>, t: u32| u.unwrap_or(0) * 10 + t;
        assert_eq!(
            overlay(&[(0..4, A)], &[(2..6, B)], add),
            vec![(0..2, A), (2..4, 12), (4..6, B)]
        );
        // Adjacent equal results join.
        assert_eq!(
            overlay(&[(0..2, A), (2..4, A)], &[(1..3, A)], |_, t| t),
            vec![(0..4, A)]
        );
    }

    /// Annotators' ranges (D-1797046249): split at lines, line breaks
    /// left out, later ones over earlier ones.
    #[test]
    fn byte_rows_split_and_layer() {
        let rope = Rope::from_str("ab\r\ncd\nef");
        let (rows, cut) = byte_rows(
            &rope,
            vec![(1..7, h(A)), (5..6, h(B)), (8..99, h(B))],
            usize::MAX,
        );
        assert!(!cut);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], [(1..2, h(A))]);
        assert_eq!(rows[1], [(0..1, h(A)), (1..2, h(B))]);
        assert_eq!(rows[2], [(1..2, h(B))]);
        // The budget: pieces past it are left out, and it says so.
        let (rows, cut) = byte_rows(&rope, vec![(0..9, h(A)), (8..9, h(B))], 2);
        assert!(cut);
        assert_eq!(rows[1], [(0..2, h(A))]);
        assert!(rows[2].is_empty());
        // Many ranges over many empty lines visit only the lines with
        // text: this finishes at once rather than after 10^10 steps.
        let rope = Rope::from_str(&format!("a{}b", "\n".repeat(100_000)));
        let len = rope.len_bytes();
        let (rows, cut) = byte_rows(&rope, vec![(0..len, h(A)); 100_000], usize::MAX);
        assert!(!cut);
        assert_eq!(rows[0], [(0..1, h(A))]);
        assert_eq!(rows[100_000], [(0..1, h(A))]);
        assert!(rows[1..100_000].iter().all(Vec::is_empty));
    }

    /// Overlaps layer in the order given, whichever comes first in the
    /// row, and the result is what painting each over the last gives.
    #[test]
    fn layered_matches_painting_one_by_one() {
        let bold = Highlight {
            bold: true,
            ..Highlight::default()
        };
        let row = vec![
            (0..10, bold),
            (2..3, h(A)),
            (5..8, h(B)),
            (6..7, h(A)),
            (0..1, h(B)),
        ];
        let mut one_by_one = Vec::new();
        for p in &row {
            one_by_one = overlay(&one_by_one, std::slice::from_ref(p), |below, top| {
                top.over(below)
            });
        }
        assert_eq!(layered(&row), one_by_one);
        // A whole-line style under many small ones.
        let mut many = vec![(0..40_000, bold)];
        many.extend((0..10_000).map(|i| (i * 4..i * 4 + 1, h(A))));
        let out = layered(&many);
        assert_eq!(out.len(), 20_000);
        assert_eq!(out[0], (0..1, h(A).over(Some(bold))));
        // Deeply nested pieces (each inside the last) stay linear-ish:
        // the innermost stretch takes the last colour and every style.
        let n = 20_000;
        let nested: Vec<_> = (0..n)
            .map(|i| {
                (
                    i..2 * n - i,
                    match i {
                        0 => bold,
                        _ if i % 2 == 1 => h(B),
                        _ => h(A),
                    },
                )
            })
            .collect();
        let out = layered(&nested);
        assert_eq!(out.len(), 2 * n - 1);
        assert_eq!(out[n - 1], (n - 1..n + 1, h(B).over(Some(bold))));
    }
}
