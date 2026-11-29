//! Editing that reads the text's brackets and commas, without a syntax
//! tree (D-587): the matching brace, the code block around the caret, the
//! element of a list to swap with its neighbour, the brackets a line
//! leaves open, and a pasted block's indent. Strings in double quotes are
//! skipped; anything else is read as code.

use std::ops::Range;

use ropey::Rope;

/// The brackets these read when a language gives none.
pub const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

fn opener(brackets: &[(char, char)], c: char) -> Option<char> {
    brackets.iter().find(|(o, _)| *o == c).map(|(_, cl)| *cl)
}

fn closer(brackets: &[(char, char)], c: char) -> Option<char> {
    brackets.iter().find(|(_, cl)| *cl == c).map(|(o, _)| *o)
}

/// Whether char `i` is inside a `"…"` string on its line.
fn in_string(rope: &Rope, i: usize) -> bool {
    let line = rope.char_to_line(i);
    let start = rope.line_to_char(line);
    let mut odd = false;
    let mut escaped = false;
    for c in rope.slice(start..i).chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            odd = !odd;
        }
    }
    odd
}

/// The bracket matching the one at `at` (or, failing that, just before
/// it), IntelliJ's Move Caret to Matching Brace: where it is.
pub fn matching_bracket(rope: &Rope, at: usize, brackets: &[(char, char)]) -> Option<usize> {
    let len = rope.len_chars();
    let at_bracket = |i: usize| {
        let c = rope.char(i);
        (opener(brackets, c).is_some() || closer(brackets, c).is_some()) && !in_string(rope, i)
    };
    let i = if at < len && at_bracket(at) {
        at
    } else if at > 0 && at_bracket(at - 1) {
        at - 1
    } else {
        return None;
    };
    let c = rope.char(i);
    if let Some(close) = opener(brackets, c) {
        let mut depth = 0usize;
        for j in i + 1..len {
            let d = rope.char(j);
            if d == c && !in_string(rope, j) {
                depth += 1;
            } else if d == close && !in_string(rope, j) {
                if depth == 0 {
                    return Some(j);
                }
                depth -= 1;
            }
        }
    } else if let Some(open) = closer(brackets, c) {
        let mut depth = 0usize;
        for j in (0..i).rev() {
            let d = rope.char(j);
            if d == c && !in_string(rope, j) {
                depth += 1;
            } else if d == open && !in_string(rope, j) {
                if depth == 0 {
                    return Some(j);
                }
                depth -= 1;
            }
        }
    }
    None
}

/// The innermost opener before `at` that isn't closed before it (any of
/// `brackets`, or only `only` if given).
pub fn enclosing_open(
    rope: &Rope,
    at: usize,
    brackets: &[(char, char)],
    only: Option<char>,
) -> Option<usize> {
    let mut stack: Vec<char> = Vec::new();
    for j in (0..at.min(rope.len_chars())).rev() {
        let c = rope.char(j);
        if closer(brackets, c).is_some() && !in_string(rope, j) {
            stack.push(c);
        } else if let Some(close) = opener(brackets, c)
            && !in_string(rope, j)
        {
            match stack.last() {
                Some(&top) if top == close => {
                    stack.pop();
                }
                _ if only.is_none_or(|o| o == c) => return Some(j),
                // Another kind of bracket left open: look further out.
                _ => {}
            }
        }
    }
    None
}

/// The innermost closer at or after `at` that wasn't opened after it.
pub fn enclosing_close(
    rope: &Rope,
    at: usize,
    brackets: &[(char, char)],
    only: Option<char>,
) -> Option<usize> {
    let mut stack: Vec<char> = Vec::new();
    for j in at..rope.len_chars() {
        let c = rope.char(j);
        if opener(brackets, c).is_some() && !in_string(rope, j) {
            stack.push(c);
        } else if let Some(open) = closer(brackets, c)
            && !in_string(rope, j)
        {
            match stack.last() {
                Some(&top) if top == open => {
                    stack.pop();
                }
                _ if only.is_none_or(|o| o == c) => return Some(j),
                _ => {}
            }
        }
    }
    None
}

/// The comma-separated element at `at` in the innermost brackets around
/// it, and its neighbour (the next one if `forward`, else the one
/// before), each without the space around it, for Move Element Left /
/// Right. `None` without a neighbour.
pub fn element_and_neighbour(
    rope: &Rope,
    at: usize,
    brackets: &[(char, char)],
    forward: bool,
) -> Option<(Range<usize>, Range<usize>)> {
    let open = enclosing_open(rope, at, brackets, None)?;
    let close = enclosing_close(rope, at, brackets, None)?;
    // Top-level commas between them.
    let mut cuts = vec![open];
    let mut depth = 0usize;
    for j in open + 1..close {
        let c = rope.char(j);
        if in_string(rope, j) {
            continue;
        }
        if opener(brackets, c).is_some() {
            depth += 1;
        } else if closer(brackets, c).is_some() {
            depth = depth.saturating_sub(1);
        } else if c == ',' && depth == 0 {
            cuts.push(j);
        }
    }
    cuts.push(close);
    let trimmed = |a: usize, b: usize| {
        let mut s = a + 1;
        let mut e = b;
        while s < e && rope.char(s).is_whitespace() {
            s += 1;
        }
        while e > s && rope.char(e - 1).is_whitespace() {
            e -= 1;
        }
        s..e
    };
    let elements: Vec<Range<usize>> = cuts
        .windows(2)
        .map(|w| trimmed(w[0], w[1]))
        .filter(|r| !r.is_empty())
        .collect();
    let i = elements.iter().position(|r| r.start <= at && at <= r.end)?;
    let j = if forward { i + 1 } else { i.checked_sub(1)? };
    let other = elements.get(j)?.clone();
    Some((elements[i].clone(), other))
}

/// The closers for the brackets `line` leaves open, innermost first.
pub fn unclosed(line: &str, brackets: &[(char, char)]) -> String {
    let mut stack: Vec<char> = Vec::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ if quoted => {}
            _ => {
                if let Some(close) = opener(brackets, c) {
                    stack.push(close);
                } else if closer(brackets, c).is_some() && stack.last() == Some(&c) {
                    stack.pop();
                }
            }
        }
    }
    stack.iter().rev().collect()
}

fn indent_of(line: &str) -> &str {
    let n = line.len() - line.trim_start_matches([' ', '\t']).len();
    &line[..n]
}

/// A multi-line `text` pasted where the line so far is `before` (the
/// caret's line up to it) on a line indented `indent`: its lines moved to
/// that indent, keeping their indents relative to each other (IntelliJ's
/// "indent pasted block"). The first line keeps its own place.
pub fn reindent_pasted(text: &str, before: &str, indent: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 2 {
        return text.to_string();
    }
    let at_indent = before.chars().all(|c| c == ' ' || c == '\t');
    // Copied from its line's start: the first line's indent counts too.
    let first_counts = lines[0].starts_with([' ', '\t']);
    let base = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| (*i > 0 || first_counts) && !l.trim().is_empty())
        .map(|(_, l)| indent_of(l).len())
        .min()
        .unwrap_or(0);
    let target = if at_indent { before } else { indent };
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if i == 0 {
            // The caret stands at the target indent already.
            if at_indent {
                out.push_str(l.trim_start_matches([' ', '\t']));
            } else {
                out.push_str(l);
            }
        } else if l.trim().is_empty() {
            // Blank lines (and the end after a final newline) stay blank.
        } else {
            out.push_str(target);
            out.push_str(&l[base.min(indent_of(l).len())..]);
        }
    }
    out
}

/// The lines of `new` that differ from `old` (0-based, in order): those
/// added or changed since it was `old` (D-593).
pub fn changed_lines(old: &str, new: &str) -> Vec<usize> {
    use imara_diff::{Algorithm, Diff, InternedInput};
    let input = InternedInput::new(old, new);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .flat_map(|h| h.after.start as usize..h.after.end as usize)
        .collect()
}

/// The trailing spaces and tabs on `lines` of `rope` (D-593), as char
/// ranges to delete, in the lines' order.
pub fn trailing_space_edits(rope: &Rope, lines: &[usize]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for &l in lines {
        if l >= rope.len_lines() {
            continue;
        }
        let line = rope.line(l);
        let mut len = line.len_chars();
        while len > 0 && matches!(line.char(len - 1), '\n' | '\r') {
            len -= 1;
        }
        let mut end = len;
        while end > 0 && matches!(line.char(end - 1), ' ' | '\t') {
            end -= 1;
        }
        if end < len {
            let start = rope.line_to_char(l);
            out.push(start + end..start + len);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> Rope {
        Rope::from_str(s)
    }

    #[test]
    fn matching_brackets_either_way() {
        let t = r("f(a, (b), \")\") {x}");
        assert_eq!(
            matching_bracket(&t, 1, &BRACKETS),
            Some(13),
            "past the string's `)`"
        );
        assert_eq!(
            matching_bracket(&t, 14, &BRACKETS),
            Some(1),
            "just after the closer"
        );
        assert_eq!(matching_bracket(&t, 5, &BRACKETS), Some(7));
        assert_eq!(matching_bracket(&t, 3, &BRACKETS), None, "not at a bracket");
        assert_eq!(matching_bracket(&t, 15, &BRACKETS), Some(17));
    }

    #[test]
    fn the_block_around_the_caret() {
        let t = r("fn a() { if x { y(1) } z }");
        // In `y(1)`: the `{` of the `if` (not the call's `(`).
        assert_eq!(enclosing_open(&t, 18, &BRACKETS, Some('{')), Some(14));
        assert_eq!(enclosing_close(&t, 18, &BRACKETS, Some('}')), Some(21));
        // From just before it, the function's.
        assert_eq!(enclosing_open(&t, 14, &BRACKETS, Some('{')), Some(7));
        assert_eq!(enclosing_close(&t, 22, &BRACKETS, Some('}')), Some(25));
        assert_eq!(enclosing_open(&t, 2, &BRACKETS, Some('{')), None);
    }

    #[test]
    fn elements_and_their_neighbours() {
        let t = r("f(a, g(b, c), \"d,e\")");
        let s = |x: Range<usize>| t.slice(x).to_string();
        let (a, b) = element_and_neighbour(&t, 2, &BRACKETS, true).unwrap();
        assert_eq!((s(a), s(b)), ("a".into(), "g(b, c)".into()));
        let (a, b) = element_and_neighbour(&t, 15, &BRACKETS, false).unwrap();
        assert_eq!((s(a), s(b)), ("\"d,e\"".into(), "g(b, c)".into()));
        // Inside `g(…)`: its own arguments.
        let (a, b) = element_and_neighbour(&t, 7, &BRACKETS, true).unwrap();
        assert_eq!((s(a), s(b)), ("b".into(), "c".into()));
        assert!(element_and_neighbour(&t, 2, &BRACKETS, false).is_none());
    }

    #[test]
    fn changed_lines_and_trailing_spaces() {
        assert_eq!(changed_lines("a\nb\nc\n", "a\nB  \nc\nd \n"), [1, 3]);
        let t = r("x  \ny\t\nz\r\n  \n");
        assert_eq!(
            trailing_space_edits(&t, &[0, 1, 2, 3, 9]),
            [1..3, 5..6, 10..12]
        );
    }

    #[test]
    fn brackets_a_line_leaves_open() {
        assert_eq!(unclosed("let x = f(a, [b", &BRACKETS), "])");
        assert_eq!(unclosed("g(\"(\")", &BRACKETS), "");
        assert_eq!(unclosed("fn a() {", &BRACKETS), "}");
    }

    #[test]
    fn pasted_blocks_take_the_caret_line_indent() {
        let block = "    if a {\n        b();\n    }";
        // At an indent of 8: every line moves in by 4, relative kept.
        assert_eq!(
            reindent_pasted(block, "        ", "        "),
            "if a {\n            b();\n        }"
        );
        // Copied from mid-line (the first line without its indent).
        assert_eq!(
            reindent_pasted("x(\n            1,\n        )", "    let y = ", "    "),
            "x(\n        1,\n    )"
        );
        assert_eq!(reindent_pasted("one line", "  ", "  "), "one line");
    }
}
