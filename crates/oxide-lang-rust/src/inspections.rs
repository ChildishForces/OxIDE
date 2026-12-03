//! Rust's inspections (D-710): what rust-analyzer's problems are, as
//! Settings ▸ Editor ▸ Inspections lists them, and how ⌥⏎ suppresses them.
//!
//! - **The catalogue:** rustc's lints, from the toolchain's own list
//!   (`lints.tsv`, written by `tools/rust-lints.py` from `rustc -W help`),
//!   grouped as rustc groups them (unused, future incompatible…);
//!   rust-analyzer's own diagnostics; and compiler errors (`E0308`…) as
//!   one. Clippy's lints are its tooling's (`tooling/rust/clippy.rs`).
//! - **A problem's inspection:** its code: a lint's name (`unused_variables`,
//!   `clippy::len_zero`), rust-analyzer's code (`inactive-code`), or
//!   `rustc-errors` for an error code.
//! - **Suppressing:** a lint with `#[allow(…)]` on its statement, its
//!   function or item, or `#![allow(…)]` for the module (intellij-rust's
//!   `RsSuppressQuickFix`); anything with a `noinspection` comment before
//!   the statement, function, item or module (the platform's, from
//!   [`scopes`]).

use oxide_syntax::tree_sitter::{Node, Parser};
use oxide_workbench::inspections::{
    InspectionContribution, InspectionDef, Level, SuppressScope, Suppression,
};

const LINTS: &str = include_str!("lints.tsv");

/// Compiler errors' inspection (any `E0…` code).
pub const ERRORS: &str = "rustc-errors";

/// rust-analyzer's own diagnostics: (code, title, default level, has a
/// cleanup fix). From its manual's list of diagnostics.
const ANALYZER: &[(&str, &str, Level, bool)] = &[
    (
        "attribute-expansion-disabled",
        "Attribute expansion disabled",
        Level::WeakWarning,
        false,
    ),
    (
        "await-outside-of-async",
        "Await outside of async",
        Level::Error,
        false,
    ),
    ("bad-rtn", "Bad return type notation", Level::Error, false),
    (
        "break-outside-of-loop",
        "Break outside of loop",
        Level::Error,
        false,
    ),
    (
        "elided-lifetimes-in-path",
        "Elided lifetimes in path",
        Level::Warning,
        false,
    ),
    (
        "expected-function",
        "Expected function",
        Level::Error,
        false,
    ),
    (
        "generic-args-prohibited",
        "Generic arguments prohibited",
        Level::Error,
        false,
    ),
    ("inactive-code", "Inactive code", Level::WeakWarning, false),
    ("incoherent-impl", "Incoherent impl", Level::Error, false),
    (
        "incorrect-ident-case",
        "Incorrect identifier case",
        Level::Warning,
        false,
    ),
    ("invalid-cast", "Invalid cast", Level::Error, false),
    (
        "invalid-derive-target",
        "Invalid derive target",
        Level::Error,
        false,
    ),
    (
        "macro-def-error",
        "Macro definition error",
        Level::Error,
        false,
    ),
    ("macro-error", "Macro error", Level::Error, false),
    ("malformed-derive", "Malformed derive", Level::Error, false),
    (
        "mismatched-arg-count",
        "Mismatched argument count",
        Level::Error,
        false,
    ),
    (
        "mismatched-tuple-struct-pat-arg-count",
        "Mismatched tuple struct pattern argument count",
        Level::Error,
        false,
    ),
    ("missing-fields", "Missing fields", Level::Error, false),
    (
        "missing-match-arm",
        "Missing match arm",
        Level::Error,
        false,
    ),
    ("missing-unsafe", "Missing unsafe", Level::Error, false),
    (
        "moved-out-of-ref",
        "Moved out of reference",
        Level::Error,
        false,
    ),
    ("need-mut", "Needs mut", Level::Error, false),
    ("no-such-field", "No such field", Level::Error, false),
    (
        "non-exhaustive-let",
        "Non-exhaustive let",
        Level::Error,
        false,
    ),
    (
        "non-exhaustive-record-expr",
        "Non-exhaustive record expression",
        Level::Error,
        false,
    ),
    (
        "parenthesized-generic-args-without-fn-trait",
        "Parenthesized generic arguments without Fn trait",
        Level::Error,
        false,
    ),
    (
        "private-assoc-item",
        "Private associated item",
        Level::Error,
        false,
    ),
    ("private-field", "Private field", Level::Error, false),
    (
        "proc-macro-disabled",
        "Proc macro disabled",
        Level::WeakWarning,
        false,
    ),
    (
        "remove-trailing-return",
        "Needless trailing return",
        Level::WeakWarning,
        true,
    ),
    (
        "remove-unnecessary-else",
        "Unnecessary else",
        Level::WeakWarning,
        true,
    ),
    (
        "replace-filter-map-next-with-find-map",
        "filter_map(..).next() could be find_map(..)",
        Level::WeakWarning,
        true,
    ),
    ("syntax-error", "Syntax error", Level::Error, false),
    (
        "trait-impl-incorrect-safety",
        "Trait impl with incorrect safety",
        Level::Error,
        false,
    ),
    (
        "trait-impl-missing-assoc_item",
        "Trait impl missing associated item",
        Level::Error,
        false,
    ),
    (
        "trait-impl-orphan",
        "Orphan trait impl",
        Level::Error,
        false,
    ),
    (
        "trait-impl-redundant-assoc_item",
        "Trait impl with redundant associated item",
        Level::Error,
        false,
    ),
    ("type-mismatch", "Type mismatch", Level::Error, false),
    ("typed-hole", "Typed hole", Level::Error, false),
    ("undeclared-label", "Undeclared label", Level::Error, false),
    (
        "unimplemented-builtin-macro",
        "Unimplemented built-in macro",
        Level::WeakWarning,
        false,
    ),
    (
        "unlinked-file",
        "File not included in the crate",
        Level::WeakWarning,
        false,
    ),
    (
        "unnecessary-braces",
        "Unnecessary braces in use",
        Level::WeakWarning,
        true,
    ),
    (
        "unreachable-label",
        "Unreachable label",
        Level::Error,
        false,
    ),
    (
        "unresolved-assoc-item",
        "Unresolved associated item",
        Level::Error,
        false,
    ),
    (
        "unresolved-extern-crate",
        "Unresolved extern crate",
        Level::Error,
        false,
    ),
    ("unresolved-field", "Unresolved field", Level::Error, false),
    (
        "unresolved-ident",
        "Unresolved identifier",
        Level::Error,
        false,
    ),
    (
        "unresolved-import",
        "Unresolved import",
        Level::Error,
        false,
    ),
    (
        "unresolved-macro-call",
        "Unresolved macro call",
        Level::Error,
        false,
    ),
    (
        "unresolved-method",
        "Unresolved method",
        Level::Error,
        false,
    ),
    (
        "unresolved-module",
        "Unresolved module",
        Level::Error,
        false,
    ),
    (
        "unresolved-proc-macro",
        "Unresolved proc macro",
        Level::WeakWarning,
        false,
    ),
    ("unused-mut", "Unused mut", Level::Warning, true),
    (
        "unused-variables",
        "Unused variables",
        Level::Warning,
        false,
    ),
];

/// The compiler's lints whose fixes Code Cleanup applies
/// (machine-applicable ones); the linter's are its tooling's.
const CLEANUP: &[&str] = &[
    "unused_imports",
    "unused_mut",
    "unused_parens",
    "unused_braces",
    "redundant_semicolons",
    "unused_qualifications",
    "unused_unsafe",
];

fn title_case(s: &str) -> String {
    let s = s.replace(['_', '-'], " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A lint from `lints.tsv`: (tool, name, default, group, meaning).
pub fn lints() -> impl Iterator<Item = Lint> {
    parse_lints(LINTS)
}

/// A lint: (tool, name, default, group, meaning).
pub type Lint = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// The lints in a `rust-lints.py` table.
pub fn parse_lints(table: &'static str) -> impl Iterator<Item = Lint> {
    table.lines().filter_map(|l| {
        let mut f = l.split('\t');
        Some((f.next()?, f.next()?, f.next()?, f.next()?, f.next()?))
    })
}

/// Rust's inspections, as Settings lists them.
pub fn catalogue() -> Vec<InspectionDef> {
    let mut out = Vec::new();
    out.push(InspectionDef {
        description: "Errors the compiler or rust-analyzer reports with an error code (E0308, …)."
            .into(),
        level: Level::Error,
        as_reported: true,
        ..InspectionDef::new(ERRORS, "Compiler errors", &["Rust", "Compiler"])
    });
    for (code, title, level, cleanup) in ANALYZER {
        out.push(InspectionDef {
            description: format!("rust-analyzer's `{code}` diagnostic."),
            level: level.clone(),
            as_reported: true,
            cleanup: *cleanup,
            ..InspectionDef::new(*code, *title, &["Rust", "rust-analyzer"])
        });
    }
    out.extend(lint_defs(lints(), "Lints", CLEANUP));
    out
}

/// A lint table's inspections, under Rust ▸ `heading` ▸ their groups;
/// `cleanup` names those Code Cleanup fixes.
pub fn lint_defs(
    table: impl Iterator<Item = Lint>,
    heading: &str,
    cleanup: &[&str],
) -> Vec<InspectionDef> {
    let mut out = Vec::new();
    for (_, name, default, group, meaning) in table {
        let (id, groups) = (name.to_string(), vec!["Rust", heading, group]);
        let groups: Vec<String> = groups
            .into_iter()
            .map(|g| match g {
                "other" => "Other".to_string(),
                g if g.chars().next().is_some_and(char::is_lowercase) => title_case(g),
                g => g.to_string(),
            })
            .collect();
        let short = name.rsplit("::").next().unwrap_or(name);
        let mut def = InspectionDef::new(id.clone(), title_case(short), &[]);
        def.group = groups;
        def.description = format!(
            "{} (`{id}`, {} by default).",
            meaning.trim_end_matches('.'),
            default
        );
        def.level = match default {
            "deny" | "forbid" => Level::Error,
            _ => Level::Warning,
        };
        def.as_reported = true;
        def.enabled = default != "allow";
        def.cleanup = cleanup.contains(&id.as_str());
        out.push(def);
    }
    out
}

/// A problem's inspection: its code (an error code: compiler errors).
pub fn id_of(d: &oxide_lsp::Diagnostic) -> Option<String> {
    let code = d.code.as_deref()?;
    let error =
        code.len() == 5 && code.starts_with('E') && code[1..].chars().all(|c| c.is_ascii_digit());
    Some(if error { ERRORS.into() } else { code.into() })
}

/// Whether an inspection is a lint (`#[allow]` suppresses it): the
/// compiler's, or a tool's (`tool::name`).
pub fn is_lint(id: &str) -> bool {
    id.contains("::") || lints().any(|(_, name, ..)| name == id)
}

fn parse(text: &str) -> Option<oxide_syntax::tree_sitter::Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

/// What a node is, for "Suppress for …", if it's a scope (`parent`: its
/// parent's kind).
fn scope_kind(n: &Node, parent: Option<&str>) -> Option<&'static str> {
    let parent_is_block =
        parent.is_some_and(|p| matches!(p, "block" | "source_file" | "declaration_list"));
    Some(match n.kind() {
        "let_declaration" | "expression_statement" if parent_is_block => "statement",
        "function_item" => "function",
        "impl_item" => "impl",
        "trait_item" => "trait",
        "struct_item" | "enum_item" | "union_item" | "const_item" | "static_item" | "type_item"
        | "macro_definition" => "item",
        "mod_item" => "module",
        _ => return None,
    })
}

/// The statement, function, item and module around each byte offset,
/// from the innermost out (for `noinspection` comments and `#[allow]`),
/// from one parse of the text (D-715). A scope's first line is its first
/// attribute's (a comment above `#[test]` is above the function). The
/// file's items are found by a binary search, not tree-sitter's
/// `parent` and sibling walks, which are linear in a file's items.
pub fn scopes(text: &str, offsets: &[usize]) -> Vec<Vec<SuppressScope>> {
    let Some(tree) = parse(text) else {
        return vec![Vec::new(); offsets.len()];
    };
    let root = tree.root_node();
    let mut cursor = root.walk();
    let items: Vec<Node> = root.children(&mut cursor).collect();
    offsets
        .iter()
        .map(|&offset| scopes_in(root, &items, text, offset))
        .collect()
}

fn scopes_in<'t>(
    root: Node<'t>,
    items: &[Node<'t>],
    text: &str,
    offset: usize,
) -> Vec<SuppressScope> {
    let offset = offset.min(text.len());
    // The first token on the offset's line that isn't space.
    let line_end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    let first = text[offset..line_end]
        .find(|c: char| !c.is_whitespace())
        .map_or(offset, |i| offset + i);
    // The file's item holding it, then down to the token: the chain from
    // the root.
    let k = items.partition_point(|n| n.end_byte() <= first);
    let Some(item) = items.get(k).filter(|n| n.start_byte() <= first) else {
        return Vec::new();
    };
    let mut chain = vec![(root, None::<usize>), (*item, Some(k))];
    let mut cursor = item.walk();
    while cursor.goto_first_child_for_byte(first).is_some() {
        let n = cursor.node();
        if n.start_byte() > first {
            break;
        }
        chain.push((n, None));
    }
    let mut out = Vec::new();
    for i in (1..chain.len()).rev() {
        let (n, at) = chain[i];
        let parent = chain[i - 1].0.kind();
        let Some(what) = scope_kind(&n, Some(parent)) else {
            continue;
        };
        if what == "statement" && out.iter().any(|s: &SuppressScope| s.what == what) {
            continue;
        }
        // Its attributes are its own.
        let mut top = n;
        match at {
            Some(mut k) => {
                while k > 0 && items[k - 1].kind() == "attribute_item" {
                    k -= 1;
                    top = items[k];
                }
            }
            None => {
                while let Some(p) = top.prev_named_sibling()
                    && p.kind() == "attribute_item"
                {
                    top = p;
                }
            }
        }
        out.push(SuppressScope {
            what,
            line: top.start_position().row,
            lines: top.start_position().row..n.end_position().row + 1,
        });
    }
    out
}

/// Where a file's inner attribute goes: after its leading comments, doc
/// comments and inner attributes, by the tree (an attribute over several
/// lines is one), at the start of the line after the last.
fn module_top(text: &str) -> usize {
    let Some(tree) = parse(text) else {
        return 0;
    };
    let root = tree.root_node();
    let mut end = None;
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        match child.kind() {
            "inner_attribute_item" | "line_comment" | "block_comment" => {
                end = Some(child.end_byte());
            }
            _ => break,
        }
    }
    let Some(end) = end else {
        return 0;
    };
    // The start of the next line (a line comment's node may end before
    // or after its newline).
    let end = end.min(text.len());
    if end > 0 && text.as_bytes()[end - 1] == b'\n' {
        return end;
    }
    text[end..].find('\n').map_or(text.len(), |i| end + i + 1)
}

/// `#[allow(…)]` for a lint (intellij-rust's suppress fixes): on the
/// statement, function or item around `offset`, an inline module, or
/// the file (`#![allow(…)]` at its top).
pub fn suppress(id: &str, text: &str, offset: usize) -> Vec<Suppression> {
    if !is_lint(id) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for s in scopes(text, &[offset]).into_iter().flatten() {
        let title = format!("Suppress for {}", s.what);
        if out.iter().any(|o: &Suppression| o.title == title) {
            continue;
        }
        let at = oxide_workbench::inspections::line_start(text, s.line);
        let indent: String = text[at..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        out.push(Suppression {
            title,
            edits: vec![(at..at, format!("{indent}#[allow({id})]\n"))],
        });
    }
    let top = module_top(text);
    out.push(Suppression {
        title: "Suppress for file".into(),
        edits: vec![(top..top, format!("#![allow({id})]\n"))],
    });
    out
}

/// Rust's inspection contribution.
pub fn contribution() -> InspectionContribution {
    InspectionContribution {
        extensions: vec!["rs"],
        catalogue: Some(catalogue),
        id_of: Some(id_of),
        suppress: Some(suppress),
        scopes: Some(scopes),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_has_rustc_and_analyzer() {
        let all = catalogue();
        let find = |id: &str| all.iter().find(|d| d.id == id).cloned().unwrap();
        let unused = find("unused_imports");
        assert_eq!(unused.group, vec!["Rust", "Lints", "Unused"]);
        assert!(unused.enabled && unused.cleanup);
        assert!(!find("unsafe_code").enabled);
        assert_eq!(find("inactive-code").group, vec!["Rust", "rust-analyzer"]);
        assert!(all.len() > 290);
    }

    #[test]
    fn codes_map_to_inspections() {
        let d = |code: &str| oxide_lsp::Diagnostic {
            range: oxide_lsp::Range {
                start: oxide_lsp::Position {
                    line: 0,
                    character: 0,
                },
                end: oxide_lsp::Position {
                    line: 0,
                    character: 0,
                },
            },
            severity: oxide_lsp::Severity::Error,
            message: String::new(),
            code: Some(code.into()),
            source: None,
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        };
        assert_eq!(id_of(&d("E0308")).as_deref(), Some(ERRORS));
        assert_eq!(id_of(&d("tool::lint")).as_deref(), Some("tool::lint"));
        assert_eq!(
            id_of(&d("unused_variables")).as_deref(),
            Some("unused_variables")
        );
    }

    #[test]
    fn allow_attributes_go_on_the_statement_function_and_module() {
        let text = "//! Doc.\n\nfn main() {\n    let x = 1;\n}\n";
        let offset = text.find("    let").unwrap();
        let s = suppress("unused_variables", text, offset);
        let titles: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Suppress for statement",
                "Suppress for function",
                "Suppress for file"
            ]
        );
        assert_eq!(s[0].edits[0].1, "    #[allow(unused_variables)]\n");
        assert_eq!(s[0].edits[0].0.start, offset);
        assert_eq!(s[1].edits[0].0.start, text.find("fn").unwrap());
        assert_eq!(s[2].edits[0].0.start, "//! Doc.\n".len());
        // Not a lint: comments only (the platform's).
        assert!(suppress("inactive-code", text, offset).is_empty());
        let sc = scopes(text, &[offset]).remove(0);
        assert_eq!(sc[0].what, "statement");
        assert_eq!(sc[0].line, 3);
    }

    #[test]
    fn the_file_attribute_goes_after_a_multi_line_inner_attribute() {
        // The review's case: `#![cfg_attr(…)]` over four lines.
        let text = "#![cfg_attr(\n    docsrs,\n    feature(doc_cfg)\n)]\n\nfn main() {\n    let x = 1;\n}\n";
        let offset = text.find("    let").unwrap();
        let s = suppress("unused_variables", text, offset);
        let f = s.iter().find(|s| s.title == "Suppress for file").unwrap();
        let mut t = text.to_string();
        t.insert_str(f.edits[0].0.start, &f.edits[0].1);
        assert!(
            t.starts_with(
                "#![cfg_attr(\n    docsrs,\n    feature(doc_cfg)\n)]\n#![allow(unused_variables)]\n"
            ),
            "{t}"
        );
        // Comments and attributes, then the item.
        let text = "//! Doc.\n#![deny(x)]\n/* b */\nuse a;\n";
        assert_eq!(module_top(text), text.find("use").unwrap());
        assert_eq!(module_top("fn f() {}\n"), 0);
    }

    #[test]
    fn an_inline_module_and_the_file_are_named_apart() {
        let text = "mod inner {\n    fn f() {\n        let x = 1;\n    }\n}\n";
        let offset = text.find("        let").unwrap();
        let titles: Vec<String> = suppress("unused_variables", text, offset)
            .into_iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(
            titles,
            [
                "Suppress for statement",
                "Suppress for function",
                "Suppress for module",
                "Suppress for file"
            ]
        );
    }

    #[test]
    fn a_comment_above_attributes_is_above_their_item() {
        let text = "// noinspection unused_variables\n#[test]\nfn t() {\n    let x = 1;\n}\n";
        let offset = text.find("    let").unwrap();
        let sc = scopes(text, &[offset]).remove(0);
        let f = sc.iter().find(|s| s.what == "function").unwrap();
        assert_eq!((f.line, f.lines.clone()), (1, 1..5));
    }

    /// D-715: suppression comments in a big file with many problems cost
    /// one parse, not one a problem (the review measured 5 ms a call on
    /// 5,000 lines, ~7 s for 1,430 typos).
    #[test]
    fn suppressing_many_problems_parses_once() {
        use oxide_workbench::inspections::{Resolver, Store};
        let mut text = String::from("// noinspection SpellCheckingInspection\n");
        for i in 0..1000 {
            text.push_str(&format!(
                "/// Doc {i}\nfn f{i}(a: u32) -> u32 {{\n    // noinspection unused_variables\n    let x = a + 1;\n    x\n}}\n"
            ));
        }
        let r = Resolver::new(vec![contribution()], &Store::default());
        let path = std::path::Path::new("big.rs");
        let rope = ropey::Rope::from_str(&text);
        let lines = rope.len_lines();
        let t = std::time::Instant::now();
        let s = r.suppressor_cached(path, &rope, |id| id == "unused_variables", None);
        let mut n = 0;
        for line in 0..lines {
            // 1,500 problems a 5,000-line file might have.
            if line % 4 == 0 {
                n += usize::from(s.suppressed(line, "unused_variables"));
            }
        }
        let first = t.elapsed();
        // The same text again: kept.
        let t = std::time::Instant::now();
        let again = r.suppressor_cached(path, &rope, |id| id == "unused_variables", None);
        let second = t.elapsed();
        assert!(std::sync::Arc::ptr_eq(&s, &again));
        // Each `let` line (the 4th of each function's 6) is covered.
        assert!(n > 100, "{n}");
        assert!(s.suppressed(4, "unused_variables"));
        assert!(!s.suppressed(2, "unused_variables"));
        assert!(first.as_millis() < 200, "{first:?}");
        assert!(second.as_millis() < 50, "{second:?}");
        eprintln!("{lines} lines: first {first:?}, again {second:?}");
        // Over 5,000 lines with a way to be told: found on a worker, the
        // caller told when it's in (the UI thread doesn't parse it).
        let r = Resolver::new(vec![contribution()], &Store::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let later: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        });
        let t = std::time::Instant::now();
        let now = r.suppressor_cached(
            path,
            &rope,
            |id| id == "unused_variables",
            Some(later.clone()),
        );
        let asked = t.elapsed();
        assert!(now.is_empty(), "not parsed on the asking thread");
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let then = r.suppressor_cached(path, &rope, |id| id == "unused_variables", Some(later));
        assert!(then.suppressed(4, "unused_variables"));
        eprintln!("asked in {asked:?}");
    }
}
