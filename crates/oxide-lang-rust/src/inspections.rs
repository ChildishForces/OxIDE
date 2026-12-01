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

/// What a node is, for "Suppress for …", if it's a scope.
fn scope_kind(n: &Node) -> Option<&'static str> {
    let parent_is_block = n
        .parent()
        .is_some_and(|p| matches!(p.kind(), "block" | "source_file" | "declaration_list"));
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

/// The statement, function, item and module around a byte offset, from
/// the innermost out (for `noinspection` comments and `#[allow]`).
pub fn scopes(text: &str, offset: usize) -> Vec<SuppressScope> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    // The first token on the offset's line that isn't space.
    let line_end = text[offset.min(text.len())..]
        .find('\n')
        .map_or(text.len(), |i| offset + i);
    let first = text[offset.min(text.len())..line_end]
        .find(|c: char| !c.is_whitespace())
        .map_or(offset, |i| offset + i);
    let Some(mut n) = tree.root_node().descendant_for_byte_range(first, first) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    loop {
        if let Some(what) = scope_kind(&n)
            && !out
                .iter()
                .any(|s: &SuppressScope| s.what == what && what == "statement")
        {
            out.push(SuppressScope {
                what,
                line: n.start_position().row,
                lines: n.start_position().row..n.end_position().row + 1,
            });
        }
        match n.parent() {
            Some(p) => n = p,
            None => break,
        }
    }
    out
}

/// Where a module's inner attribute goes: after the file's leading
/// comments, doc comments and inner attributes.
fn module_top(text: &str) -> usize {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("//") || t.starts_with("#![") || t.trim().is_empty() {
            at += line.len();
        } else {
            break;
        }
    }
    // Not past blank lines at the end of that run.
    while at > 0 && text[..at].ends_with("\n\n") {
        at -= 1;
    }
    at
}

/// `#[allow(…)]` for a lint (intellij-rust's suppress fixes): on the
/// statement, function or item around `offset`, or the module.
pub fn suppress(id: &str, text: &str, offset: usize) -> Vec<Suppression> {
    if !is_lint(id) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for s in scopes(text, offset) {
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
        title: "Suppress for module".into(),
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
                "Suppress for module"
            ]
        );
        assert_eq!(s[0].edits[0].1, "    #[allow(unused_variables)]\n");
        assert_eq!(s[0].edits[0].0.start, offset);
        assert_eq!(s[1].edits[0].0.start, text.find("fn").unwrap());
        assert_eq!(s[2].edits[0].0.start, "//! Doc.\n".len());
        // Not a lint: comments only (the platform's).
        assert!(suppress("inactive-code", text, offset).is_empty());
        let sc = scopes(text, offset);
        assert_eq!(sc[0].what, "statement");
        assert_eq!(sc[0].line, 3);
    }
}
