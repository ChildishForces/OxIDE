//! Optimize Imports' removal of unused imports where the language server
//! has no fix for it (D-1076: Rust Glancer). The compiler's `unused_imports`
//! warnings (from the external linter, Clippy or `cargo check`) say which:
//! each a range over an unused name or path. Each is taken out of its
//! `use`: a name from its `{…}` list, a group left empty from its parent,
//! a `use` left with nothing (and the attributes on it) as a whole. A
//! range whose text isn't a name its message gives (the file changed since
//! the check) is left alone. rustfmt sorts what's left when it reformats.

use std::ops::Range;

use oxide_syntax::tree_sitter::Node;

use crate::refactor::model::parse;

/// The edits (byte ranges of `text`) removing the imports `unused` marks:
/// each its range and the warning's message.
pub fn removals(text: &str, unused: &[(Range<usize>, String)]) -> Vec<(Range<usize>, String)> {
    let ranges: Vec<Range<usize>> = unused
        .iter()
        .filter(|(r, message)| {
            text.get(r.clone())
                .is_some_and(|t| names(message).iter().any(|n| *n == t.trim()))
        })
        .map(|(r, _)| r.clone())
        .collect();
    if ranges.is_empty() {
        return Vec::new();
    }
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let mut decls = Vec::new();
    collect(tree.root_node(), &mut decls);
    let mut out = Vec::new();
    let unused = |n: Node| {
        ranges
            .iter()
            .any(|r| r.start <= n.start_byte() && n.end_byte() <= r.end)
    };
    for decl in decls {
        let Some(arg) = decl.child_by_field_name("argument") else {
            continue;
        };
        match fate(arg, text, &unused) {
            Fate::Keep => {}
            Fate::Remove => out.push((whole_declaration(decl, text), String::new())),
            Fate::Rewrite(new) => out.push((arg.byte_range(), new)),
        }
    }
    out
}

/// The names a warning's message gives, in backticks: "unused imports:
/// `fmt` and `io`".
fn names(message: &str) -> Vec<&str> {
    message.split('`').skip(1).step_by(2).collect()
}

fn collect<'t>(n: Node<'t>, out: &mut Vec<Node<'t>>) {
    if n.kind() == "use_declaration" {
        out.push(n);
        return;
    }
    let mut c = n.walk();
    for child in n.named_children(&mut c) {
        collect(child, out);
    }
}

/// What becomes of a use tree.
enum Fate {
    Keep,
    Remove,
    Rewrite(String),
}

fn fate(n: Node, text: &str, unused: &dyn Fn(Node) -> bool) -> Fate {
    if unused(n) {
        return Fate::Remove;
    }
    match n.kind() {
        "use_list" => match list(n, text, unused) {
            None => Fate::Keep,
            Some(kept) if kept.is_empty() => Fate::Remove,
            Some(kept) => Fate::Rewrite(braced(&kept, n, text)),
        },
        "scoped_use_list" => {
            let Some(l) = n.child_by_field_name("list") else {
                return Fate::Keep;
            };
            let prefix = &text[n.start_byte()..l.start_byte()];
            match list(l, text, unused) {
                None => Fate::Keep,
                Some(kept) if kept.is_empty() => Fate::Remove,
                // `a::{b}` is `a::b`, and `a::{self}` is `a`.
                Some(kept) if kept.len() == 1 && kept[0] == "self" => {
                    Fate::Rewrite(prefix.trim_end_matches("::").to_string())
                }
                Some(kept) if kept.len() == 1 && !kept[0].contains('\n') => {
                    Fate::Rewrite(format!("{prefix}{}", kept[0]))
                }
                Some(kept) => Fate::Rewrite(format!("{prefix}{}", braced(&kept, l, text))),
            }
        }
        _ => Fate::Keep,
    }
}

/// A use list's items as they'll be, if any changed.
fn list(l: Node, text: &str, unused: &dyn Fn(Node) -> bool) -> Option<Vec<String>> {
    let mut c = l.walk();
    let mut kept = Vec::new();
    let mut changed = false;
    for item in l.named_children(&mut c) {
        if item.kind().contains("comment") {
            continue;
        }
        match fate(item, text, unused) {
            Fate::Keep => kept.push(text[item.byte_range()].to_string()),
            Fate::Remove => changed = true,
            Fate::Rewrite(t) => {
                kept.push(t);
                changed = true;
            }
        }
    }
    changed.then_some(kept)
}

/// `items` in braces, laid out as list `l` was: on one line, or one an
/// indented line.
fn braced(items: &[String], l: Node, text: &str) -> String {
    let original = &text[l.byte_range()];
    if !original.contains('\n') {
        return format!("{{{}}}", items.join(", "));
    }
    let indent = |at: usize| -> &str {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line = &text[start..];
        &line[..line.len() - line.trim_start().len()]
    };
    let mut c = l.walk();
    let first = l
        .named_children(&mut c)
        .next()
        .map_or(l.start_byte(), |n| n.start_byte());
    let inner = indent(first);
    let close = indent(l.end_byte() - 1);
    let mut out = String::from("{\n");
    for i in items {
        out.push_str(inner);
        out.push_str(i);
        out.push_str(",\n");
    }
    out.push_str(close);
    out.push('}');
    out
}

/// A `use` and the attributes on it, from its line's start to its line
/// break, where it's alone on its lines; else just its own text.
fn whole_declaration(decl: Node, text: &str) -> Range<usize> {
    let mut start = decl.start_byte();
    let mut p = decl.prev_sibling();
    while let Some(a) = p.filter(|a| a.kind() == "attribute_item") {
        start = a.start_byte();
        p = a.prev_sibling();
    }
    let mut end = decl.end_byte();
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    if text[line_start..start].trim().is_empty() {
        start = line_start;
        let rest = &text[end..];
        let to_break = rest.find('\n').map_or(rest.len(), |i| i + 1);
        if rest[..to_break].trim().is_empty() {
            end += to_break;
        }
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with the imports named in `unused` (each a name, found in the
    /// text, and the message) removed.
    fn optimize(text: &str, unused: &[(&str, usize, &str)]) -> String {
        let ranges: Vec<(Range<usize>, String)> = unused
            .iter()
            .map(|(name, nth, message)| {
                let at = text.match_indices(name).nth(*nth).expect("in the text").0;
                (at..at + name.len(), message.to_string())
            })
            .collect();
        let mut out = text.to_string();
        let mut edits = removals(text, &ranges);
        edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
        for (r, t) in edits {
            out.replace_range(r, &t);
        }
        out
    }

    #[test]
    fn a_whole_use_goes_with_its_line_and_attributes() {
        let text = "use std::fmt::Write;\n#[cfg(test)]\nuse std::io;\nuse std::mem;\n\nfn f() {}\n";
        assert_eq!(
            optimize(
                text,
                &[
                    ("std::fmt::Write", 0, "unused import: `std::fmt::Write`"),
                    ("std::io", 0, "unused import: `std::io`"),
                ]
            ),
            "use std::mem;\n\nfn f() {}\n"
        );
    }

    #[test]
    fn names_leave_their_lists() {
        let m = "unused imports: `fmt` and `io`";
        assert_eq!(
            optimize("use std::{fmt, io, mem};\n", &[("fmt", 0, m), ("io", 0, m)]),
            "use std::mem;\n",
            "one left: no braces"
        );
        assert_eq!(
            optimize(
                "use std::{fmt, io, mem};\n",
                &[("io", 0, "unused import: `io`")]
            ),
            "use std::{fmt, mem};\n"
        );
        assert_eq!(
            optimize(
                "use a::{b::{c, d}, e};\n",
                &[
                    ("c", 0, "unused imports: `c`, `d`"),
                    ("d", 0, "unused imports: `c`, `d`")
                ]
            ),
            "use a::e;\n",
            "an empty group leaves its parent"
        );
        assert_eq!(
            optimize(
                "use std::io::{self, Read};\n",
                &[("Read", 0, "unused import: `Read`")]
            ),
            "use std::io;\n"
        );
        assert_eq!(
            optimize(
                "use std::{fmt, io};\nfn f() {}\n",
                &[
                    ("fmt", 0, "unused imports: `fmt` and `io`"),
                    ("io", 0, "unused imports: `fmt` and `io`"),
                ]
            ),
            "fn f() {}\n",
            "all gone: the whole use"
        );
    }

    #[test]
    fn a_list_on_several_lines_stays_on_several_lines() {
        let text = "use std::{\n    fmt,\n    io,\n    mem,\n};\n";
        assert_eq!(
            optimize(text, &[("io", 0, "unused import: `io`")]),
            "use std::{\n    fmt,\n    mem,\n};\n"
        );
    }

    #[test]
    fn inside_a_function_and_with_aliases() {
        let text = "fn f() {\n    use std::fmt::Write as W;\n    g();\n}\n";
        assert_eq!(
            optimize(
                text,
                &[(
                    "std::fmt::Write as W",
                    0,
                    "unused import: `std::fmt::Write as W`"
                )]
            ),
            "fn f() {\n    g();\n}\n"
        );
    }

    /// The text changed since the check: what's at the range isn't the
    /// name, so nothing is removed.
    #[test]
    fn a_stale_warning_removes_nothing() {
        let text = "use std::{fmt, mem};\n";
        assert_eq!(optimize(text, &[("mem", 0, "unused import: `io`")]), text);
    }
}
