//! A Rust file's place in the trait hierarchy (D-482, D-489), for the
//! gutter's implements / implemented markers: each trait, trait item,
//! struct, enum and union (whose implementations the server finds), and
//! each item of an `impl Trait for Type` block (which implements, or
//! overrides, the trait's). Found by `queries/hierarchy.scm` through the
//! platform's query engine (D-491); no tools.

use std::sync::OnceLock;

use oxide_workbench::language::{FindHierarchy, HierarchyItem};

pub const HIERARCHY_QUERY: &str = include_str!("../queries/hierarchy.scm");

/// The finder made from `HIERARCHY_QUERY`, once.
pub fn finder() -> FindHierarchy {
    static FINDER: OnceLock<FindHierarchy> = OnceLock::new();
    FINDER
        .get_or_init(|| {
            oxide_workbench::hierarchy_query::finder(crate::LANGUAGE.into(), HIERARCHY_QUERY)
                .expect("the bundled hierarchy query compiles")
        })
        .clone()
}

/// The hierarchy items in `text`, by position.
pub fn find(text: &str) -> Vec<HierarchyItem> {
    finder()(text)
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

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::language::HierarchyKind;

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
                    Implementing {
                        what: "method",
                        certain: true
                    }
                ),
                (
                    16,
                    7,
                    s("from"),
                    s("From"),
                    Implementing {
                        what: "method",
                        certain: true
                    }
                ),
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
    fn supertypes_are_where_their_names_are() {
        let src = "trait Shape: fmt::Debug + Clone {\n    fn area(&self) -> f64;\n}\nimpl fmt::Display for Square {\n    fn fmt(&self) {}\n}\n";
        let items = find(src);
        let shape = &items[0];
        let names: Vec<(&str, usize, u32)> = shape
            .supers
            .iter()
            .map(|s| (s.name.as_str(), s.line, s.column16))
            .collect();
        assert_eq!(names, vec![("Debug", 0, 18), ("Clone", 0, 26)]);
        assert_eq!(items[1].owner, Some(0), "area is Shape's");
        let fmt = &items[2];
        assert_eq!(fmt.parent, "Display");
        assert_eq!(
            fmt.supers
                .iter()
                .map(|s| (s.line, s.column16))
                .collect::<Vec<_>>(),
            vec![(3, 10)],
            "the bare name, after `fmt::`"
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
