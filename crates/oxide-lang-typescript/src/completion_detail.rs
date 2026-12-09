//! A completion row from TypeScript's detail (D-1123). TypeScript's servers
//! give an item's detail only on resolve, and it's the item's whole hover
//! line: `(alias) function makeUser(id: number, name: string): User`,
//! `(property) User.id: number`, `var AbortController: { … }`. IntelliJ's
//! lookup shows the parameters after the name and the type on the right;
//! this reads them out, with the kind the detail names (TypeScript 7 calls
//! an imported class a variable).

use oxide_workbench::language::CompletionRow;

/// Longest type shown on the right, in characters; longer ones end in "…".
const MAX_TYPE: usize = 36;

/// LSP's `CompletionItemKind`s.
const METHOD: u32 = 2;
const FUNCTION: u32 = 3;
const CONSTRUCTOR: u32 = 4;
const VARIABLE: u32 = 6;
const CLASS: u32 = 7;
const INTERFACE: u32 = 8;
const MODULE: u32 = 9;
const PROPERTY: u32 = 10;
const ENUM: u32 = 13;
const ENUM_MEMBER: u32 = 20;
const CONSTANT: u32 = 21;
const TYPE_PARAMETER: u32 = 25;

pub(crate) fn completion_row(detail: &str) -> CompletionRow {
    // One line, without the `import x` TypeScript adds for an alias.
    let text = detail
        .lines()
        .filter(|l| !l.trim_start().starts_with("import "))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    let mut rest = text.as_str();
    // `(property)`, `(method)`, `(alias)`, `(local function)`…
    let mut tag = None;
    if let Some(after) = rest.strip_prefix('(')
        && let Some((t, r)) = after.split_once(") ")
    {
        tag = Some(t);
        rest = r;
    }
    let keyword = rest
        .split_once(' ')
        .map(|(k, _)| k)
        .filter(|k| KEYWORDS.contains(k));
    if let Some(k) = keyword {
        rest = &rest[k.len() + 1..];
    }
    let kind = match (tag, keyword) {
        (_, Some("class")) => Some(CLASS),
        (_, Some("interface")) => Some(INTERFACE),
        (_, Some("enum")) => Some(ENUM),
        (_, Some("namespace" | "module")) => Some(MODULE),
        (_, Some("type")) => Some(TYPE_PARAMETER),
        (_, Some("function")) => Some(FUNCTION),
        (_, Some("const")) => Some(CONSTANT),
        (_, Some("let" | "var")) => Some(VARIABLE),
        (Some("method"), _) => Some(METHOD),
        (Some("property" | "getter" | "setter" | "accessor"), _) => Some(PROPERTY),
        (Some("constructor"), _) => Some(CONSTRUCTOR),
        (Some("enum member"), _) => Some(ENUM_MEMBER),
        (Some("local function"), _) => Some(FUNCTION),
        (Some("parameter" | "local var"), _) => Some(VARIABLE),
        _ => None,
    };
    // A declaration of a type says all in its name and icon.
    if matches!(
        keyword,
        Some("class" | "interface" | "enum" | "namespace" | "module" | "type")
    ) {
        return CompletionRow {
            kind,
            ..CompletionRow::default()
        };
    }
    // The name (qualified: `User.id`), its type parameters, its parameters.
    let name_end = rest
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '#' | '?')))
        .unwrap_or(rest.len());
    rest = &rest[name_end..];
    if rest.starts_with('<') {
        rest = &rest[balanced(rest, '<', '>').unwrap_or(rest.len())..];
    }
    let mut params = None;
    if rest.starts_with('(')
        && let Some(end) = balanced(rest, '(', ')')
    {
        params = Some(rest[..end].to_string());
        rest = &rest[end..];
    }
    let ty = rest.strip_prefix(": ").unwrap_or_default();
    let ty = match ty.rfind(" (+") {
        // `(+2 overloads)`
        Some(i) if ty.ends_with("overloads)") || ty.ends_with("overload)") => &ty[..i],
        _ => ty,
    };
    CompletionRow {
        label_detail: params,
        detail: elide(ty.trim()),
        kind,
    }
}

const KEYWORDS: &[&str] = &[
    "class",
    "interface",
    "enum",
    "namespace",
    "module",
    "type",
    "function",
    "const",
    "let",
    "var",
];

/// The end (exclusive, in bytes) of the bracketed run `s` starts with.
fn balanced(s: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close && !(close == '>' && s[..i].ends_with('=')) {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i + c.len_utf8());
            }
        }
    }
    None
}

fn elide(s: &str) -> String {
    if s.chars().count() <= MAX_TYPE {
        return s.to_string();
    }
    let cut: String = s.chars().take(MAX_TYPE - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(detail: &str) -> (Option<String>, String, Option<u32>) {
        let r = completion_row(detail);
        (r.label_detail, r.detail, r.kind)
    }

    /// TypeScript 7's details, as it gave them for a scratch project.
    #[test]
    fn typescripts_details_become_rows() {
        assert_eq!(
            row("(alias) function makeUser(id: number, name: string): User\nimport makeUser"),
            (
                Some("(id: number, name: string)".into()),
                "User".into(),
                Some(FUNCTION)
            )
        );
        assert_eq!(
            row("(alias) class Repo\nimport Repo"),
            (None, String::new(), Some(CLASS))
        );
        assert_eq!(
            row("const u: User | undefined"),
            (None, "User | undefined".into(), Some(CONSTANT))
        );
        assert_eq!(
            row("(property) User.id: number"),
            (None, "number".into(), Some(PROPERTY))
        );
        assert_eq!(
            row("(property) User.email?: string | undefined"),
            (None, "string | undefined".into(), Some(PROPERTY))
        );
        assert_eq!(
            row("(method) Repo.find(id: number): User | undefined"),
            (
                Some("(id: number)".into()),
                "User | undefined".into(),
                Some(METHOD)
            )
        );
        assert_eq!(
            row("interface User"),
            (None, String::new(), Some(INTERFACE))
        );
    }

    #[test]
    fn generics_callbacks_overloads_and_long_types() {
        assert_eq!(
            row("function map<T, U>(xs: T[], f: (x: T) => U): U[]"),
            (
                Some("(xs: T[], f: (x: T) => U)".into()),
                "U[]".into(),
                Some(FUNCTION)
            )
        );
        assert_eq!(
            row("function parse(s: string): number (+2 overloads)"),
            (Some("(s: string)".into()), "number".into(), Some(FUNCTION))
        );
        let (_, ty, kind) = row(
            "var AbortController: {\n    new (): AbortController;\n    prototype: AbortController;\n}",
        );
        assert_eq!(kind, Some(VARIABLE));
        assert!(ty.starts_with("{ new (): AbortController;"), "{ty}");
        assert!(ty.ends_with('…') && ty.chars().count() <= MAX_TYPE, "{ty}");
        assert_eq!(
            row("let x: number"),
            (None, "number".into(), Some(VARIABLE))
        );
        assert_eq!(
            row("(parameter) s: string"),
            (None, "string".into(), Some(VARIABLE))
        );
    }

    #[test]
    fn what_it_cant_read_leaves_the_row_as_it_was() {
        assert_eq!(row(""), (None, String::new(), None));
        assert_eq!(row("something else"), (None, String::new(), None));
    }
}
