//! A Rust file's place in the trait hierarchy (D-482), for the gutter's
//! implements / implemented markers: each trait, trait item, struct,
//! enum and union (whose implementations the server finds, D-489), and
//! each item of an
//! `impl Trait for Type` block (which implements, or overrides, the
//! trait's). Found from the syntax tree alone; no tools.

use oxide_syntax::tree_sitter::{Node, Parser};
use oxide_workbench::language::{HierarchyItem, HierarchyKind};

/// The hierarchy items in `text`, by position.
pub fn find(text: &str) -> Vec<HierarchyItem> {
    let mut parser = Parser::new();
    if parser.set_language(&crate::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk(tree.root_node(), text, &mut out);
    out.sort_by_key(|i| (i.line, i.column));
    out
}

/// Whether the trait item whose name is on `line` has a default (a body,
/// a value): whatever comes first after the name at the top level, `{`
/// or `=` (a default) or `;` (none). Text alone, so it works on sources
/// newer than the grammar (the standard library's).
pub fn has_default(text: &str, line: usize) -> bool {
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let mut depth = 0i32;
    let mut prev = ' ';
    for c in text[start..].chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if depth == 0 => return true,
            // `=` alone, not `->`, `=>`, `==`, `<=`.
            '=' if depth == 0 && !matches!(prev, '-' | '=' | '<' | '>' | '!') => return true,
            ';' if depth == 0 => return false,
            _ => {}
        }
        prev = c;
    }
    false
}

fn walk(node: Node, text: &str, out: &mut Vec<HierarchyItem>) {
    match node.kind() {
        "trait_item" => trait_items(node, text, out),
        // Types: implementations of traits for them (and their own
        // `impl` blocks, as Go to Implementation lists).
        "struct_item" | "enum_item" | "union_item" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push(item(node, name, text, HierarchyKind::Type, ""));
            }
        }
        "impl_item" if node.child_by_field_name("trait").is_some() => impl_items(node, text, out),
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk(child, text, out);
    }
}

/// An item's name node and what it is (`fn`, `type`, `const`), if it's
/// a trait or impl member.
fn member(node: Node) -> Option<(Node, &'static str)> {
    let what = match node.kind() {
        "function_item" | "function_signature_item" => "method",
        "associated_type" | "type_item" => "type",
        "const_item" => "constant",
        _ => return None,
    };
    Some((node.child_by_field_name("name")?, what))
}

fn item(node: Node, name: Node, text: &str, kind: HierarchyKind, parent: &str) -> HierarchyItem {
    let p = name.start_position();
    let line_start = name.start_byte() - p.column;
    HierarchyItem {
        line: p.row,
        column: text[line_start..name.start_byte()].chars().count(),
        end_line: node.end_position().row,
        name: text[name.byte_range()].to_string(),
        parent: parent.to_string(),
        kind,
    }
}

fn trait_items(node: Node, text: &str, out: &mut Vec<HierarchyItem>) {
    let Some(name) = node.child_by_field_name("name") else {
        return;
    };
    let trait_name = &text[name.byte_range()];
    out.push(item(node, name, text, HierarchyKind::Interface, ""));
    let Some(body) = node.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        let Some((n, what)) = member(child) else {
            continue;
        };
        // A default body (or type, or value) is overridden rather than
        // implemented.
        let provided = match child.kind() {
            "function_item" => true,
            // (Associated types' defaults are unstable: always required.)
            "associated_type" => false,
            "const_item" => child.child_by_field_name("value").is_some(),
            _ => false,
        };
        out.push(item(
            child,
            n,
            text,
            HierarchyKind::Member { provided, what },
            trait_name,
        ));
    }
}

fn impl_items(node: Node, text: &str, out: &mut Vec<HierarchyItem>) {
    let Some(tr) = node.child_by_field_name("trait") else {
        return;
    };
    // The trait as written, without its path or generic arguments
    // (`fmt::Display` → `Display`, `From<u8>` → `From`).
    let written = &text[tr.byte_range()];
    let bare = written.split('<').next().unwrap_or(written);
    let trait_name = bare.rsplit("::").next().unwrap_or(bare).trim();
    let Some(body) = node.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        let Some((n, what)) = member(child) else {
            continue;
        };
        out.push(item(
            child,
            n,
            text,
            HierarchyKind::Implementing { what },
            trait_name,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(usize, usize, String, String, HierarchyKind)> {
        find(text)
            .into_iter()
            .map(|i| (i.line, i.column, i.name, i.parent, i.kind))
            .collect()
    }

    #[test]
    fn traits_their_items_and_implementations() {
        let src = "\
pub trait Shape {
    type Unit;
    const SIDES: u32 = 0;
    fn area(&self) -> f64;
    fn name(&self) -> String { String::new() }
}

impl fmt::Display for Square {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { Ok(()) }
}

impl Square {
    fn new() -> Self { Square }
}

impl From<u8> for Square {
    fn from(_: u8) -> Self { Square }
}
";
        use HierarchyKind::*;
        let s = |x: &str| x.to_string();
        assert_eq!(
            kinds(src),
            vec![
                (0, 10, s("Shape"), s(""), Interface),
                (
                    1,
                    9,
                    s("Unit"),
                    s("Shape"),
                    Member {
                        provided: false,
                        what: "type"
                    }
                ),
                (
                    2,
                    10,
                    s("SIDES"),
                    s("Shape"),
                    Member {
                        provided: true,
                        what: "constant"
                    }
                ),
                (
                    3,
                    7,
                    s("area"),
                    s("Shape"),
                    Member {
                        provided: false,
                        what: "method"
                    }
                ),
                (
                    4,
                    7,
                    s("name"),
                    s("Shape"),
                    Member {
                        provided: true,
                        what: "method"
                    }
                ),
                (
                    8,
                    7,
                    s("fmt"),
                    s("Display"),
                    Implementing { what: "method" }
                ),
                (16, 7, s("from"), s("From"), Implementing { what: "method" }),
            ]
        );
    }

    #[test]
    fn const_traits_are_traits() {
        let src = "pub const trait Iterator {\n    fn size_hint(&self) -> usize { 0 }\n}\n";
        let items = find(src);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].line, items[0].column), (0, 16));
        assert!(matches!(
            items[1].kind,
            HierarchyKind::Member { provided: true, .. }
        ));
    }

    #[test]
    fn defaults_found_from_the_text() {
        let src = "trait T {\n    fn a(&self) -> Vec<u8>;\n    fn b(&self, x: [u8; 2]) -> bool where Self: Sized {\n        true\n    }\n    const C: u8 = 1;\n    type X;\n}\n";
        assert!(!has_default(src, 1));
        assert!(has_default(src, 2));
        assert!(has_default(src, 5));
        assert!(!has_default(src, 6));
    }

    #[test]
    fn types_are_marked_for_their_implementations() {
        let src = "#[derive(Debug)]\npub enum AppError {\n    NotFound,\n}\nstruct Unit;\nunion U { a: u8 }\n";
        let found: Vec<(usize, String, HierarchyKind)> = find(src)
            .into_iter()
            .map(|i| (i.line, i.name, i.kind))
            .collect();
        assert_eq!(
            found,
            vec![
                (1, "AppError".into(), HierarchyKind::Type),
                (4, "Unit".into(), HierarchyKind::Type),
                (5, "U".into(), HierarchyKind::Type),
            ]
        );
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let src = "/* é */ trait T { fn f(); }\n";
        let items = find(src);
        assert_eq!(items[0].column, 14);
        assert_eq!(items[1].column, 21);
    }
}
