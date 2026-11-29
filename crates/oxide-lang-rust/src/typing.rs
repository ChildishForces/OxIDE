//! Rust's own typing (D-583), before the usual pairs: raw strings' `#`s
//! and string prefixes, as intellij-rust's `RsRawLiteralHashesInserter`
//! and quote handler do.
//!
//! - `#` typed between a raw string's `r` and its opening quote adds one
//!   after its closing quote too: `r|"a"` → `r#|"a"#`.
//! - `"` typed after a string prefix (`r`, `b`, `c`, `br`, `cr`, with a
//!   raw string's `#`s) pairs, with the closing `#`s: `r#|` → `r#"|"#`.
//!   (The usual pairs don't pair a quote after a letter.)

use oxide_text::Typed;
use ropey::Rope;

/// Rust's [`oxide_text::TypedHook`].
pub fn typed(rope: &Rope, at: usize, c: char) -> Option<Typed> {
    match c {
        '#' => hash(rope, at),
        '"' => quote(rope, at),
        _ => None,
    }
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The string prefix ending at `end` (before any `#`s): where it starts
/// and whether it's raw, if the letters there are one and start a token.
fn prefix(rope: &Rope, end: usize) -> Option<(usize, bool)> {
    let mut start = end;
    while start > 0 && ident(rope.char(start - 1)) {
        start -= 1;
    }
    let word: String = rope.slice(start..end).chars().collect();
    let raw = match word.as_str() {
        "r" | "br" | "cr" => true,
        "b" | "c" => false,
        _ => return None,
    };
    Some((start, raw))
}

/// `#`s before `at`.
fn hashes_before(rope: &Rope, at: usize) -> usize {
    (0..at).rev().take_while(|&i| rope.char(i) == '#').count()
}

fn hash(rope: &Rope, at: usize) -> Option<Typed> {
    let before = hashes_before(rope, at);
    let (_, raw) = prefix(rope, at - before)?;
    if !raw {
        return None;
    }
    let len = rope.len_chars();
    let after = (at..len).take_while(|&i| rope.char(i) == '#').count();
    let open = at + after;
    if open >= len || rope.char(open) != '"' {
        return None;
    }
    // The closing quote with as many `#`s as the opening has now.
    let n = before + after;
    let close = (open + 1..len).find(|&i| {
        rope.char(i) == '"' && (1..=n).all(|k| i + k < len && rope.char(i + k) == '#')
    })?;
    let end = close + 1 + n;
    Some(Typed {
        edits: vec![(at..at, "#".into()), (end..end, "#".into())],
        caret: at + 1,
    })
}

fn quote(rope: &Rope, at: usize) -> Option<Typed> {
    let n = hashes_before(rope, at);
    let (_, raw) = prefix(rope, at - n)?;
    if n > 0 && !raw {
        return None;
    }
    // Only where nothing but space or a closer follows, as pairs go.
    let free = at >= rope.len_chars() || {
        let next = rope.char(at);
        next.is_whitespace() || matches!(next, ')' | ']' | '}' | ',' | ';')
    };
    if !free {
        return None;
    }
    Some(Typed {
        edits: vec![(at..at, format!("\"\"{}", "#".repeat(n)))],
        caret: at + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types `c` where `|` is in `before` and shows the result the same
    /// way (`None` for the usual typing).
    fn typing(before: &str, c: char) -> Option<String> {
        let at = before.chars().position(|ch| ch == '|').unwrap();
        let text: String = before.chars().filter(|&ch| ch != '|').collect();
        let mut rope = Rope::from_str(&text);
        let t = typed(&rope, at, c)?;
        let mut edits = t.edits;
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, s) in edits {
            rope.remove(r.clone());
            rope.insert(r.start, &s);
        }
        rope.insert_char(t.caret, '|');
        Some(rope.to_string())
    }

    #[test]
    fn a_hash_in_a_raw_string_pairs_after_its_close() {
        assert_eq!(
            typing("let s = r|\"a\";", '#').as_deref(),
            Some("let s = r#|\"a\"#;")
        );
        // A bare `"` inside isn't its close.
        assert_eq!(
            typing("r#|\"a \"b\" c\"#", '#').as_deref(),
            Some("r##|\"a \"b\" c\"##")
        );
        assert_eq!(typing("br|\"x\"", '#').as_deref(), Some("br#|\"x\"#"));
        // Not a raw string: a comment's `#`, a byte string, an ident.
        assert_eq!(typing("x|", '#'), None);
        assert_eq!(typing("b|\"x\"", '#'), None);
        assert_eq!(typing("bar|\"x\"", '#'), None);
        // Unclosed: typed as usual.
        assert_eq!(typing("r|\"abc", '#'), None);
    }

    #[test]
    fn a_quote_after_a_string_prefix_pairs() {
        assert_eq!(
            typing("let s = r#|", '"').as_deref(),
            Some("let s = r#\"|\"#")
        );
        assert_eq!(typing("f(b|)", '"').as_deref(), Some("f(b\"|\")"));
        assert_eq!(typing("cr##|", '"').as_deref(), Some("cr##\"|\"##"));
        // Not a prefix, or something follows: the usual.
        assert_eq!(typing("for|", '"'), None);
        assert_eq!(typing("b#|", '"'), None);
        assert_eq!(typing("r|x", '"'), None);
        assert_eq!(typing("|", '"'), None);
    }
}
