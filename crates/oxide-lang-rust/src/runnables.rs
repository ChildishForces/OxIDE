//! Where a Rust file can be run (D-142, ADR 0006): a top-level `fn main`,
//! each `#[test]` function (any `#[…test]` attribute, e.g.
//! `#[tokio::test]`), and each inline `mod` holding tests. Paths are
//! within the file (the inline `mod` blocks around an item, then its
//! name); which crate target the file is in, and the command, are the
//! profile's (Cargo). The scan is line-based with brace counting, which is
//! enough for rustfmt'd code.

use std::path::Path;

use oxide_workbench::language::{Runnable, RunnableKind};

/// The name after `fn ` on a line (`pub async fn name(`), if any.
fn fn_name(line: &str) -> Option<&str> {
    let i = line.find("fn ")?;
    let before = line[..i].trim();
    if !before
        .split_whitespace()
        .all(|w| ["pub", "pub(crate)", "async", "const", "unsafe", "extern"].contains(&w))
    {
        return None;
    }
    let rest = &line[i + 3..];
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&rest[..end])
}

/// `mod name {` on a line.
fn mod_name(line: &str) -> Option<&str> {
    let l = line.trim_start();
    let l = l.strip_prefix("pub ").unwrap_or(l);
    let rest = l.strip_prefix("mod ")?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    rest[end..]
        .trim_start()
        .starts_with('{')
        .then_some(&rest[..end])
}

/// The runnables in `text`, by line.
pub fn find(_file: &Path, text: &str) -> Vec<Runnable> {
    let mut out = Vec::new();
    // Inline modules open: (name, the brace depth inside it, its line,
    // whether it has tests).
    let mut mods: Vec<(String, i32, usize, bool)> = Vec::new();
    let mut depth = 0i32;
    let mut test_attr = false;
    let path_to = |mods: &[(String, i32, usize, bool)], name: &str| -> Vec<String> {
        mods.iter()
            .map(|m| m.0.clone())
            .chain([name.to_string()])
            .collect()
    };
    // Block doc comments' lines aren't code (D-631).
    let mut docs = DocScan::default();
    for (i, line) in text.lines().enumerate() {
        if docs.line(line).is_some_and(|d| d.block) {
            continue;
        }
        let t = line.trim();
        if t.starts_with("#[") && t.contains("test") && t.ends_with(']') {
            test_attr = true;
        } else if let Some(name) = fn_name(t) {
            if test_attr {
                out.push(Runnable {
                    line: i,
                    kind: RunnableKind::Test {
                        path: path_to(&mods, name),
                    },
                });
                for m in &mut mods {
                    m.3 = true;
                }
            } else if name == "main" && mods.is_empty() && depth == 0 {
                out.push(Runnable {
                    line: i,
                    kind: RunnableKind::Main,
                });
            }
            test_attr = false;
        } else if let Some(name) = mod_name(t) {
            mods.push((name.to_string(), depth + 1, i, false));
            test_attr = false;
        } else if !t.is_empty() && !t.starts_with("//") && !t.starts_with("#[") {
            test_attr = false;
        }
        for c in line.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    // A module closing: runnable if it had tests.
                    while mods.last().is_some_and(|m| depth < m.1) {
                        let (name, _, at, tests) = mods.pop().unwrap();
                        if tests {
                            out.push(Runnable {
                                line: at,
                                kind: RunnableKind::TestGroup {
                                    path: path_to(&mods, &name),
                                },
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out.extend(doctests(text));
    out.sort_by_key(|r| r.line);
    out
}

/// A doctest's path (D-624) starts with this, then rustdoc's line (the
/// opening fence's, 1-based), then the item's path within the file
/// (`Point::origin`; none for a file's own `//!` docs).
pub const DOCTEST: &str = "\u{0}doctest";

/// Whether a code block's info string (after the fence) is a Rust test,
/// as rustdoc reads it: no language or `rust`, with its attributes, and
/// not `ignore`d.
fn rust_block(info: &str) -> bool {
    info.split([',', ' ', '\t'])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .all(|w| {
            matches!(
                w,
                "rust"
                    | "should_panic"
                    | "no_run"
                    | "compile_fail"
                    | "test_harness"
                    | "standalone_crate"
                    | "allow_fail"
            ) || w.starts_with("edition")
                || (w.starts_with('{') && w.ends_with('}'))
        })
}

/// What a declaration line names for rustdoc, and whether it opens a
/// scope whose members' docs are under it (impl, trait, struct, enum,
/// union, inline mod): `impl<T> Trait for Foo<T>` is `Foo<T>`, as rustdoc
/// prints an impl's type.
fn item_name(t: &str) -> Option<(String, bool)> {
    let mut words = t.trim_start();
    // Visibility and qualifiers first.
    loop {
        let before = words;
        for q in ["pub ", "async ", "unsafe ", "extern \"C\" ", "default "] {
            words = words.strip_prefix(q).unwrap_or(words);
        }
        if words.starts_with("pub(") {
            words = words.split_once(") ").map_or(words, |(_, r)| r);
        }
        // `const fn` (a `const` item stays one).
        if let Some(rest) = words.strip_prefix("const ")
            && (rest.starts_with("fn ") || rest.starts_with("unsafe "))
        {
            words = rest;
        }
        if words == before {
            break;
        }
    }
    let ident = |s: &str| -> Option<String> {
        let end = s
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(s.len());
        (end > 0).then(|| s[..end].to_string())
    };
    if let Some(rest) = words.strip_prefix("impl") {
        if !(rest.starts_with(' ') || rest.starts_with('<')) {
            return None;
        }
        // Past the impl's own generics.
        let mut rest = rest.trim_start();
        if rest.starts_with('<') {
            let mut depth = 0;
            let mut end = 0;
            for (i, c) in rest.char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = rest[end..].trim_start();
        }
        let ty = rest.rsplit_once(" for ").map_or(rest, |(_, ty)| ty);
        let ty = ty.split(" where").next().unwrap_or(ty);
        let ty = ty.trim_end_matches('{').trim();
        let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
        return (!ty.is_empty()).then_some((ty, true));
    }
    for (kw, scope) in [
        ("fn ", false),
        ("struct ", true),
        ("enum ", true),
        ("union ", true),
        ("trait ", true),
        ("mod ", true),
        ("type ", false),
        ("const ", false),
        ("static ", false),
        ("macro_rules! ", false),
    ] {
        if let Some(rest) = words.strip_prefix(kw) {
            let rest = rest.strip_prefix("mut ").unwrap_or(rest);
            let open = scope && !t.trim_end().ends_with(';');
            return ident(rest).map(|n| (n, open));
        }
    }
    // A field or a variant, inside a struct or enum.
    ident(words).map(|n| (n, false))
}

/// A line of a doc comment (D-624, D-631): its text (after `///` or
/// `//!`, a `#[doc = "…"]`'s string, or a `/** */` block's line with its
/// leading `*` dropped), where that text starts in the line (in chars),
/// whether it documents the scope it's in (`//!`, `#![doc]`, `/*!`),
/// whether it's a block comment's, and how many lines fewer rustdoc
/// counts to it: a block whose first line is blank (`/**` alone) has it
/// dropped, so rustdoc's `(line N)` for its examples is one less.
#[derive(Clone, Debug, PartialEq)]
pub struct DocLine {
    pub text: String,
    pub start: usize,
    pub inner: bool,
    pub block: bool,
    pub shift: usize,
}

/// Reads doc comments a line at a time: `///`, `//!`, `#[doc = "…"]`,
/// `#![doc = "…"]`, and `/** … */` and `/*! … */` blocks over lines.
#[derive(Default)]
pub struct DocScan {
    /// Inside a block doc comment: whether it's inner, and its shift.
    block: Option<(bool, usize)>,
}

impl DocScan {
    /// The doc text on `line`, if it's a doc comment's.
    pub fn line(&mut self, line: &str) -> Option<DocLine> {
        let chars = |s: &str| s.chars().count();
        let lead = chars(line) - chars(line.trim_start());
        let t = line.trim_start();
        if let Some((inner, shift)) = self.block {
            // A line of a block: its leading `*` (and a space) dropped.
            let (body, ended) = match t.find("*/") {
                Some(e) => (&t[..e], true),
                None => (t, false),
            };
            if ended {
                self.block = None;
            }
            let (text, skip) = match body.strip_prefix('*') {
                Some(r) => (r, 1),
                None => (body, 0),
            };
            return Some(DocLine {
                text: text.to_string(),
                start: lead + skip,
                inner,
                block: true,
                shift,
            });
        }
        for (open, inner) in [("/**", false), ("/*!", true)] {
            if let Some(rest) = t.strip_prefix(open)
                && !(open == "/**" && (rest.starts_with('*') || rest.starts_with('/')))
            {
                let text = match rest.find("*/") {
                    Some(e) => &rest[..e],
                    None => {
                        self.block = Some((inner, usize::from(rest.trim().is_empty())));
                        rest
                    }
                };
                return Some(DocLine {
                    text: text.to_string(),
                    start: lead + 3,
                    inner,
                    block: true,
                    shift: 0,
                });
            }
        }
        for (prefix, inner) in [("///", false), ("//!", true)] {
            if let Some(rest) = t.strip_prefix(prefix)
                && !(prefix == "///" && rest.starts_with('/'))
            {
                return Some(DocLine {
                    text: rest.to_string(),
                    start: lead + 3,
                    inner,
                    block: false,
                    shift: 0,
                });
            }
        }
        // `#[doc = "…"]`, `#![doc = r"…"]`.
        let (inner, rest) = match t.strip_prefix("#![") {
            Some(r) => (true, r),
            None => (false, t.strip_prefix("#[")?),
        };
        let rest = rest.trim_start().strip_prefix("doc")?.trim_start();
        let rest = rest.strip_prefix('=')?.trim_start();
        let at = lead + chars(t) - chars(rest);
        let (text, open) = string_literal(rest)?;
        Some(DocLine {
            text,
            start: at + open,
            inner,
            block: false,
            shift: 0,
        })
    }
}

/// A string literal's value at the start of `s` (`"…"` with its escapes,
/// or a raw `r"…"`, `r#"…"#`), and how many chars open it.
fn string_literal(s: &str) -> Option<(String, usize)> {
    if let Some(raw) = s.strip_prefix('r') {
        let hashes = raw.chars().take_while(|c| *c == '#').count();
        let body = raw[hashes..].strip_prefix('"')?;
        let close = format!("\"{}", "#".repeat(hashes));
        let end = body.find(&close)?;
        return Some((body[..end].to_string(), hashes + 2));
    }
    let body = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((out, 1)),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

/// A doc example's lines (D-631), for rustdoc's `(line N)`: its opening
/// fence's 0-based line in the file, and the lines after it up to its
/// closing fence, as doc lines.
pub fn example_lines(text: &str, line: usize) -> Option<(usize, Vec<DocLine>)> {
    let mut scan = DocScan::default();
    let mut lines = text.lines().enumerate();
    let mut fence = None;
    for (i, l) in lines.by_ref() {
        let Some(d) = scan.line(l) else {
            if i + 1 > line {
                return None;
            }
            continue;
        };
        if i + 1 == line + d.shift {
            d.text.trim_start().starts_with("```").then_some(())?;
            fence = Some(i);
            break;
        }
    }
    let mut out = Vec::new();
    for (_, l) in lines {
        let d = scan.line(l)?;
        if d.text.trim_start().starts_with("```") {
            break;
        }
        out.push(d);
    }
    Some((fence?, out))
}

/// The doc comments' code examples (D-624): a `Test` runnable on each
/// Rust block's opening fence, its path [`DOCTEST`], rustdoc's line, then
/// the documented item's path in the file. Outer docs (`///`, `/** */`,
/// `#[doc = "…"]`) name the item after them, inner ones (`//!`, `/*! */`,
/// `#![doc = "…"]`) the scope they're in.
fn doctests(text: &str) -> Vec<Runnable> {
    let mut out = Vec::new();
    // Scopes open: (name, the depth inside it); one waiting for its `{`.
    let mut scopes: Vec<(String, i32)> = Vec::new();
    let mut waiting: Option<String> = None;
    let mut depth = 0i32;
    // Fences of the outer docs read so far: their 0-based line, and
    // rustdoc's (0-based).
    let mut pending: Vec<(usize, usize)> = Vec::new();
    let mut in_code = false;
    let mut docs = DocScan::default();
    let path_of = |scopes: &[(String, i32)], name: Option<&str>, line: usize| -> Vec<String> {
        [DOCTEST.to_string(), (line + 1).to_string()]
            .into_iter()
            .chain(scopes.iter().map(|s| s.0.clone()))
            .chain(name.map(str::to_string))
            .collect()
    };
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if let Some(d) = docs.line(line) {
            let inner = d.inner;
            // rustdoc's line for it.
            let at = i - d.shift;
            let r = d.text.trim_start();
            if let Some(info) = r.strip_prefix("```") {
                if in_code {
                    in_code = false;
                } else {
                    in_code = true;
                    if rust_block(info.trim_start_matches('`')) {
                        if inner {
                            out.push(Runnable {
                                line: i,
                                kind: RunnableKind::Test {
                                    path: path_of(&scopes, None, at),
                                },
                            });
                        } else {
                            pending.push((i, at));
                        }
                    }
                }
            }
            continue;
        }
        in_code = false;
        if t.is_empty() || t.starts_with("#[") || t.starts_with("//") {
            continue;
        }
        let item = item_name(t);
        if !pending.is_empty() {
            if let Some((name, _)) = &item {
                for (line, at) in pending.drain(..) {
                    out.push(Runnable {
                        line,
                        kind: RunnableKind::Test {
                            path: path_of(&scopes, Some(name), at),
                        },
                    });
                }
            }
            pending.clear();
        }
        if let Some((name, true)) = item {
            waiting = Some(name);
        }
        for c in line.chars() {
            match c {
                '{' => {
                    depth += 1;
                    if let Some(name) = waiting.take() {
                        scopes.push((name, depth));
                    }
                }
                '}' => {
                    depth -= 1;
                    while scopes.last().is_some_and(|s| depth < s.1) {
                        scopes.pop();
                    }
                }
                ';' if waiting.is_some() => {
                    // `struct Unit;`, `mod name;`: nothing opens.
                    waiting = None;
                }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn main_tests_and_test_modules() {
        let src = "fn main() {\n    run();\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert!(true);\n    }\n\n    #[tokio::test]\n    async fn later() {}\n}\n";
        assert_eq!(
            find(Path::new("main.rs"), src),
            [
                Runnable {
                    line: 0,
                    kind: RunnableKind::Main
                },
                Runnable {
                    line: 5,
                    kind: RunnableKind::TestGroup {
                        path: path(&["tests"])
                    }
                },
                Runnable {
                    line: 9,
                    kind: RunnableKind::Test {
                        path: path(&["tests", "adds"])
                    }
                },
                Runnable {
                    line: 14,
                    kind: RunnableKind::Test {
                        path: path(&["tests", "later"])
                    }
                },
            ]
        );
    }

    /// Doc examples (D-624): each Rust block's fence, with the item it
    /// documents as rustdoc names it; text, other languages and `ignore`
    /// aren't tests.
    #[test]
    fn doc_examples_are_doctests() {
        let src = r#"//! Crate docs.
//! ```
//! assert!(true);
//! ```

/// Adds.
///
/// ```
/// assert_eq!(add(1, 1), 2);
/// ```
///
/// ```text
/// not code
/// ```
#[inline]
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

impl<T: Clone> Display for Wrapper<T>
where
    T: Debug,
{
    /// ```no_run
    /// x();
    /// ```
    fn fmt(&self) {}
}

pub enum E {
    /// ```
    /// let _ = E::A;
    /// ```
    A,
}

/// ```ignore
/// skipped
/// ```
pub struct Unit;

mod inner {
    /// ```rust,should_panic
    /// panic!();
    /// ```
    pub const fn f() {}
}
"#;
        let docs: Vec<(usize, Vec<String>)> = find(Path::new("lib.rs"), src)
            .into_iter()
            .filter_map(|r| match r.kind {
                RunnableKind::Test { path } if path[0] == DOCTEST => {
                    Some((r.line, path[1..].to_vec()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            docs,
            [
                (1, path(&["2"])),
                (7, path(&["8", "add"])),
                (23, path(&["24", "Wrapper<T>", "fmt"])),
                (30, path(&["31", "E", "A"])),
                (42, path(&["43", "inner", "f"])),
            ]
        );
    }

    /// Examples in `#[doc = "…"]` attributes and `/** */` blocks too
    /// (D-631), at rustdoc's lines (a block's first line, when blank,
    /// isn't counted); a block's code isn't the file's.
    #[test]
    fn attribute_and_block_examples_are_doctests() {
        let src = r#"#![doc = "```"]
#![doc = "x();"]
#![doc = "```"]

#[doc = "Attr."]
#[doc = r"```rust"]
#[doc = "assert_eq!(7, 8);"]
#[doc = "```"]
pub fn four() {}

/**
 * Block.
 *
 * ```
 * fn main() {}
 * ```
 */
pub fn five() {}

/** Plain
```
fn main() {
    #[test]
    fn t() {}
}
```
*/
pub fn six() {}

#[doc(hidden)]
/*! not a fence
```text
x
```
*/
"#;
        let all = find(Path::new("lib.rs"), src);
        let docs: Vec<(usize, Vec<String>)> = all
            .iter()
            .filter_map(|r| match &r.kind {
                RunnableKind::Test { path } if path[0] == DOCTEST => {
                    Some((r.line, path[1..].to_vec()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            docs,
            [
                (0, path(&["1"])),
                (5, path(&["6", "four"])),
                (13, path(&["13", "five"])),
                (20, path(&["21", "six"])),
            ]
        );
        assert_eq!(all.len(), 4, "nothing in the blocks runs");
        let (fence, lines) = example_lines(src, 13).unwrap();
        assert_eq!(fence, 13);
        assert_eq!(lines.len(), 1);
        assert_eq!(
            (lines[0].text.as_str(), lines[0].start),
            (" fn main() {}", 2)
        );
        let (_, lines) = example_lines(src, 6).unwrap();
        assert_eq!(
            (lines[0].text.as_str(), lines[0].start),
            ("assert_eq!(7, 8);", 9)
        );
    }

    #[test]
    fn a_plain_fn_or_a_nested_main_is_not_runnable() {
        assert!(find(Path::new("a.rs"), "fn helper() {}\n").is_empty());
        assert!(find(Path::new("a.rs"), "mod m {\n    fn main() {}\n}\n").is_empty());
    }
}
