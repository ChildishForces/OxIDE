//! The gutter's ▶ in JavaScript and TypeScript test files (D-372): each
//! `describe`/`suite` (a group) and `it`/`test`/`specify` (a test) called
//! with a literal name, nested as the callbacks are. The same calls serve
//! Jest, Vitest, `node:test` and `bun:test`. A small scanner, not a parse:
//! it skips comments, strings and template literals and follows braces,
//! so it's cheap on a worker thread and fine with half-typed code.

use std::path::Path;

use oxide_workbench::language::{Runnable, RunnableKind};

const GROUPS: &[&str] = &["describe", "suite", "context"];
const TESTS: &[&str] = &["it", "test", "specify"];
/// Modifiers between the name and the call (`it.only`, `test.each(…)`).
const MODIFIERS: &[&str] = &[
    "only",
    "skip",
    "todo",
    "concurrent",
    "each",
    "failing",
    "serial",
    "sequential",
    "if",
    "skipIf",
    "runIf",
    "fails",
];

/// A file's runnables: its tests and groups, if it's a test file.
pub fn find(path: &Path, text: &str) -> Vec<Runnable> {
    if !crate::run::is_test_file(path, text) {
        return Vec::new();
    }
    scan(text)
}

/// The calls in `text`, nested by braces.
pub fn scan(text: &str) -> Vec<Runnable> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    // Open groups: (name, the brace depth their call was at).
    let mut groups: Vec<(String, usize)> = Vec::new();
    let mut depth = 0usize;
    let mut line = 0usize;
    let mut i = 0;
    // Whether the previous significant byte lets an identifier start a
    // call here (not `x.it(`, not `foo.describe(`).
    let mut after_dot = false;
    while i < b.len() {
        let c = b[i];
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    if b[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i += 2;
            }
            b'"' | b'\'' | b'`' => {
                let (_, end, lines) = string_at(b, i);
                line += lines;
                i = end;
                after_dot = false;
            }
            b'{' => {
                depth += 1;
                i += 1;
                after_dot = false;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                while groups.last().is_some_and(|(_, d)| *d >= depth) {
                    groups.pop();
                }
                i += 1;
                after_dot = false;
            }
            b'.' => {
                after_dot = true;
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' || c == b'$' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$')
                {
                    i += 1;
                }
                let word = &text[start..i];
                let was_after_dot = after_dot;
                after_dot = false;
                let group = GROUPS.contains(&word);
                if was_after_dot || !(group || TESTS.contains(&word)) {
                    continue;
                }
                let call_line = line;
                if let Some((name, next, lines)) = call_name(b, text, i) {
                    line += lines;
                    i = next;
                    let mut path: Vec<String> = groups.iter().map(|(n, _)| n.clone()).collect();
                    path.push(name.clone());
                    out.push(Runnable {
                        line: call_line,
                        kind: if group {
                            RunnableKind::TestGroup { path }
                        } else {
                            RunnableKind::Test { path }
                        },
                    });
                    if group {
                        groups.push((name, depth));
                    }
                }
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                after_dot = false;
                i += 1;
            }
        }
    }
    out
}

/// After a test function's name at `i`: its modifiers (`.only`,
/// `.each([...])`), `(`, and a literal name. The name, where scanning goes
/// on (just past the name), and the newlines crossed.
fn call_name(b: &[u8], text: &str, mut i: usize) -> Option<(String, usize, usize)> {
    let mut lines = 0;
    let skip_ws = |i: &mut usize, lines: &mut usize| {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            if b[*i] == b'\n' {
                *lines += 1;
            }
            *i += 1;
        }
    };
    loop {
        skip_ws(&mut i, &mut lines);
        if b.get(i) == Some(&b'.') {
            i += 1;
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if !MODIFIERS.contains(&&text[start..i]) {
                return None;
            }
            skip_ws(&mut i, &mut lines);
            // `.each([...])(` / `.skipIf(cond)(`: its arguments, then the call.
            if b.get(i) == Some(&b'(')
                && matches!(
                    &text[start..i].trim_end(),
                    &("each" | "if" | "skipIf" | "runIf")
                )
            {
                let (next, l) = balanced(b, i)?;
                lines += l;
                i = next;
            }
            continue;
        }
        if b.get(i) == Some(&b'`') {
            // `test.each`...``: a tagged table, then the call.
            let (_, end, l) = string_at(b, i);
            lines += l;
            i = end;
            continue;
        }
        break;
    }
    if b.get(i) != Some(&b'(') {
        return None;
    }
    i += 1;
    skip_ws(&mut i, &mut lines);
    match b.get(i) {
        Some(b'"' | b'\'' | b'`') => {
            let (name, end, l) = string_at(b, i);
            Some((name?, end, lines + l))
        }
        _ => None,
    }
}

/// A string literal at `i`: its text (`None` for a template with `${}`),
/// where it ends, and the newlines in it.
fn string_at(b: &[u8], i: usize) -> (Option<String>, usize, usize) {
    let quote = b[i];
    let mut j = i + 1;
    let mut lines = 0;
    let mut text = Vec::new();
    let mut plain = true;
    while j < b.len() && b[j] != quote {
        match b[j] {
            b'\\' if j + 1 < b.len() => {
                text.push(b[j + 1]);
                j += 2;
                continue;
            }
            b'\n' if quote != b'`' => break,
            b'\n' => lines += 1,
            b'$' if quote == b'`' && b.get(j + 1) == Some(&b'{') => {
                plain = false;
                // Past the substitution, its braces balanced.
                if let Some((next, l)) = balanced(b, j + 1) {
                    lines += l;
                    j = next;
                    continue;
                }
            }
            _ => {}
        }
        text.push(b[j]);
        j += 1;
    }
    let s = String::from_utf8_lossy(&text).into_owned();
    (plain.then_some(s), (j + 1).min(b.len()), lines)
}

/// Past the bracketed group at `i` (`(`, `[` or `{`), brackets balanced and
/// strings skipped; the newlines crossed.
fn balanced(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut j = i;
    let mut lines = 0;
    while j < b.len() {
        match b[j] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((j + 1, lines));
                }
            }
            b'"' | b'\'' | b'`' => {
                let (_, end, l) = string_at(b, j);
                lines += l;
                j = end;
                continue;
            }
            b'\n' => lines += 1,
            _ => {}
        }
        j += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(usize, bool, String)> {
        scan(text)
            .into_iter()
            .map(|r| match r.kind {
                RunnableKind::Test { path } => (r.line, false, path.join(" > ")),
                RunnableKind::TestGroup { path } => (r.line, true, path.join(" > ")),
                RunnableKind::Main => (r.line, false, "main".into()),
                RunnableKind::Command { command } => (r.line, false, command),
                RunnableKind::Entry { name } => (r.line, false, name),
            })
            .collect()
    }

    /// Groups and tests, nested by their callbacks; modifiers and `each`
    /// tables; comments, strings and other calls named `test` ignored.
    #[test]
    fn tests_and_groups_are_found_nested() {
        let text = r#"import { describe, it, test, expect } from "vitest";
// it("commented out", () => {});
describe("add", () => {
  it("adds", () => { expect(1 + 2).toBe(3); });
  it.only("only this", async () => {});
  test.each([[1, 2], [3, 4]])("pairs %i", (a, b) => {});
  describe.skip('nested', () => {
    it(`deep`, () => {
      const s = "it('not a test')";
      regex.test(s);
    });
  });
});
test("top level", () => {});
it(`dynamic ${name}`, () => {});
"#;
        assert_eq!(
            found(text),
            [
                (2, true, "add".to_string()),
                (3, false, "add > adds".to_string()),
                (4, false, "add > only this".to_string()),
                (5, false, "add > pairs %i".to_string()),
                (6, true, "add > nested".to_string()),
                (7, false, "add > nested > deep".to_string()),
                (13, false, "top level".to_string()),
            ]
        );
    }

    /// Only test files have a ▶: by name, folder or test import.
    #[test]
    fn only_test_files() {
        let t = "test('x', () => {})";
        assert_eq!(find(Path::new("/p/src/a.test.ts"), t).len(), 1);
        assert_eq!(find(Path::new("/p/src/a.spec.jsx"), t).len(), 1);
        assert_eq!(find(Path::new("/p/__tests__/a.js"), t).len(), 1);
        assert_eq!(
            find(Path::new("/p/src/a.ts"), t).len(),
            0,
            "not a test file"
        );
        let imported = "import { test } from \"node:test\";\ntest('x', () => {})";
        assert_eq!(find(Path::new("/p/src/check.mjs"), imported).len(), 1);
    }
}
