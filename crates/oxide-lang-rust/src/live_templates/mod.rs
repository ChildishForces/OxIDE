//! Rust's live templates (D-627): intellij-rust's templates (`p`, `pd`,
//! `fmt`, `tfn`, `for`, `impl`…, MIT; see `LICENSE-intellij-rust`), with
//! OxIDE's own few beside them (`oxide.xml`); its context kinds, found
//! with tree-sitter where intellij-rust's `RsContextType` used the PSI;
//! and its functions, `rustSuggestIndexName()` and
//! `rustCollectionElementName()`. The kinds and functions are
//! intellij-rust's, ported and modified (Kotlin to Rust, tree-sitter's
//! nodes for the PSI's, a text scan for the resolver's local variables).

use std::sync::Arc;

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::live_templates::{
    ContextType, EVERYWHERE, LiveTemplate, LiveTemplatesContribution, TemplateCx, TemplateFunction,
    parse_xml,
};

const XML: [&str; 5] = [
    include_str!("output.xml"),
    include_str!("iterations.xml"),
    include_str!("test.xml"),
    include_str!("other.xml"),
    include_str!("oxide.xml"),
];

/// The templates, as they ship.
pub fn templates() -> Vec<LiveTemplate> {
    XML.iter()
        .flat_map(|x| parse_xml(x).expect("bundled live templates parse"))
        .collect()
}

/// intellij-rust's context kinds (`RsContextType`), their titles its.
pub fn contexts() -> Vec<ContextType> {
    let k = |id, title, parent| ContextType { id, title, parent };
    vec![
        k("RUST", "Rust", EVERYWHERE),
        k("RUST_STATEMENT", "Statement", "RUST"),
        k("RUST_EXPRESSION", "Expression", "RUST"),
        k("RUST_ITEM", "Item", "RUST"),
        k("RUST_STRUCT", "Structure", "RUST"),
        k("RUST_MOD", "Module", "RUST"),
        k("RUST_ATTRIBUTE", "Attribute", "RUST"),
    ]
}

pub fn contribution() -> LiveTemplatesContribution {
    LiveTemplatesContribution {
        extensions: vec!["rs"],
        contexts: contexts(),
        context_at: Some(Arc::new(context_at)),
        templates: templates(),
        functions: vec![
            TemplateFunction {
                name: "rustSuggestIndexName",
                eval: Arc::new(suggest_index_name),
            },
            TemplateFunction {
                name: "rustCollectionElementName",
                eval: Arc::new(collection_element_name),
            },
        ],
    }
}

/// What owns a position (intellij-rust's `owner`): the nearest block,
/// pattern, item, module, attribute or macro around it.
#[derive(Debug, PartialEq, Eq)]
enum Owner {
    Block,
    Mod,
    Item,
    Other,
}

const ITEMS: &[&str] = &[
    "function_item",
    "function_signature_item",
    "impl_item",
    "trait_item",
    "struct_item",
    "enum_item",
    "union_item",
    "const_item",
    "static_item",
    "type_item",
    "use_declaration",
    "extern_crate_declaration",
    "foreign_mod_item",
    "associated_type",
];

fn owner(leaf: Node) -> Owner {
    let mut child = leaf;
    let mut node = leaf.parent();
    while let Some(n) = node {
        // A pattern (`let x`, `|x|`, a match arm's): not code to expand in.
        let is_pattern = n
            .child_by_field_name("pattern")
            .is_some_and(|p| p.id() == child.id())
            || matches!(n.kind(), "closure_parameters" | "match_pattern");
        if is_pattern {
            return Owner::Other;
        }
        match n.kind() {
            "block" => return Owner::Block,
            "source_file" => return Owner::Mod,
            "declaration_list" if n.parent().is_some_and(|p| p.kind() == "mod_item") => {
                return Owner::Mod;
            }
            "attribute_item"
            | "inner_attribute_item"
            | "macro_invocation"
            | "macro_definition"
            | "token_tree" => return Owner::Other,
            k if ITEMS.contains(&k) => return Owner::Item,
            _ => {}
        }
        child = n;
        node = n.parent();
    }
    Owner::Mod
}

/// The context kinds at byte `offset` of `text` (intellij-rust's
/// `RsContextType.isInContext`): none in a comment or a literal; else
/// Rust, and Statement, Expression, Item, Module, Structure or Attribute
/// by what's around it.
pub fn context_at(text: &str, offset: usize) -> Vec<&'static str> {
    let Some(tree) = crate::refactor::model::parse(text) else {
        return Vec::new();
    };
    let offset = offset.min(text.len());
    let Some(leaf) = tree.root_node().descendant_for_byte_range(offset, offset) else {
        return vec!["RUST"];
    };
    let mut ancestors = Vec::new();
    let mut n = Some(leaf);
    while let Some(x) = n {
        ancestors.push(x.kind());
        n = x.parent();
    }
    // In a comment or a literal (where the position is inside it, not at
    // its start): nothing.
    let inside = |k: &str| {
        matches!(
            k,
            "line_comment"
                | "block_comment"
                | "doc_comment"
                | "string_literal"
                | "raw_string_literal"
                | "char_literal"
                | "string_content"
        )
    };
    let mut x = Some(leaf);
    while let Some(node) = x {
        if inside(node.kind()) && node.start_byte() < offset {
            return Vec::new();
        }
        x = node.parent();
    }
    let mut out = vec!["RUST"];
    if ancestors.contains(&"struct_item") {
        out.push("RUST_STRUCT");
    }
    if ancestors
        .iter()
        .any(|k| matches!(*k, "attribute_item" | "inner_attribute_item"))
    {
        out.push("RUST_ATTRIBUTE");
    }
    match owner(leaf) {
        Owner::Mod => out.push("RUST_MOD"),
        Owner::Item => out.push("RUST_ITEM"),
        Owner::Block => {
            let before = &text[..offset];
            // `foo::x`, `foo.x`, `'x`: a path's, a field's, a label.
            if !(before.ends_with("::") || before.ends_with('.') || before.ends_with('\'')) {
                out.push("RUST_EXPRESSION");
                // At a statement's start.
                let prev = before.trim_end().chars().next_back();
                if matches!(prev, Some('{' | ';' | '}')) {
                    out.push("RUST_STATEMENT");
                }
            }
        }
        Owner::Other => {}
    }
    out
}

/// `rustSuggestIndexName()`: the first of `i`…`z` not already a name in
/// the function before the template (intellij-rust's resolves the local
/// variables; this reads the function's words).
fn suggest_index_name(cx: &TemplateCx, args: &[String]) -> Option<String> {
    if !args.is_empty() {
        return None;
    }
    let offset = cx.offset.min(cx.text.len());
    let start = crate::refactor::model::parse(cx.text)
        .and_then(|tree| {
            let mut n = tree.root_node().descendant_for_byte_range(offset, offset);
            while let Some(x) = n {
                if matches!(x.kind(), "function_item" | "closure_expression") {
                    return Some(x.start_byte());
                }
                n = x.parent();
            }
            None
        })
        .unwrap_or(0);
    let words: std::collections::HashSet<&str> = cx.text[start..offset]
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .collect();
    ('i'..='z')
        .map(String::from)
        .find(|n| !words.contains(n.as_str()))
}

/// `rustCollectionElementName(ITERABLE)`: an element's name from a
/// collection's (`items.iter()` → `item`, `self.entries` → `entry`).
fn collection_element_name(_: &TemplateCx, args: &[String]) -> Option<String> {
    let [param] = args else { return None };
    let mut param = param.trim();
    for suffix in [".iter()", ".iter_mut()", ".into_iter()"] {
        if let Some(p) = param.strip_suffix(suffix) {
            param = p;
            break;
        }
    }
    if let Some(i) = param.rfind('.') {
        param = &param[i + 1..];
    }
    if let Some(i) = param.rfind("::")
        && i > 0
    {
        param = &param[..i];
    }
    if param.ends_with(')')
        && let Some(i) = param.rfind('(')
        && i > 0
    {
        param = &param[..i];
    }
    let name = unpluralize(param)?;
    is_identifier(&name).then_some(name)
}

/// intellij-rust's suffixes, then IntelliJ's `StringUtil.unpluralize`.
fn unpluralize(name: &str) -> Option<String> {
    for suffix in ["_list", "_set"] {
        if let Some(n) = name.strip_suffix(suffix) {
            return Some(n.to_string());
        }
    }
    for suffix in ["sses", "shes", "ches", "xes"] {
        if name.ends_with(suffix) {
            return Some(name[..name.len() - 2].to_string());
        }
    }
    if let Some(n) = name.strip_suffix("ses") {
        return Some(format!("{n}se"));
    }
    if let Some(n) = name.strip_suffix("ies") {
        return Some(format!("{n}y"));
    }
    if let Some(n) = name.strip_suffix("children") {
        return Some(format!("{n}child"));
    }
    name.strip_suffix('s')
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

fn is_identifier(s: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while",
    ];
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_alphabetic() || f == '_')
        && c.all(|x| x.is_alphanumeric() || x == '_')
        && !KEYWORDS.contains(&s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::live_templates::{EvalCx, Place, applies, instantiate};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    fn at(src: &str) -> Vec<&'static str> {
        let i = src.find('|').unwrap();
        context_at(&src.replacen('|', "", 1), i)
    }

    /// intellij-rust's `RsContextTypeTest`'s cases, as tree-sitter sees
    /// them.
    #[test]
    fn contexts_by_place() {
        let stmt = at("fn main() {\n    |p\n}");
        assert!(stmt.contains(&"RUST_STATEMENT") && stmt.contains(&"RUST_EXPRESSION"));
        let expr = at("fn main() {\n    let s = |fmt\n}");
        assert!(expr.contains(&"RUST_EXPRESSION") && !expr.contains(&"RUST_STATEMENT"));
        assert!(at("fn main() { foo(1, |x) }").contains(&"RUST_EXPRESSION"));
        assert!(!at("fn main() { foo.|x }").contains(&"RUST_EXPRESSION"));
        assert!(!at("fn main() { foo::|x }").contains(&"RUST_EXPRESSION"));
        assert_eq!(at("|tfn"), ["RUST", "RUST_MOD"]);
        assert!(at("fn a() {}\n|tfn\nfn b() {}").contains(&"RUST_MOD"));
        assert!(at("mod m {\n    |tfn\n}").contains(&"RUST_MOD"));
        let item = at("impl S {\n    |x\n}");
        assert!(item.contains(&"RUST_ITEM") && !item.contains(&"RUST_MOD"));
        assert!(at("struct S {\n    |f\n}").contains(&"RUST_STRUCT"));
        assert!(at("fn main() {\n    // |p\n}").is_empty(), "a comment");
        assert!(
            at("fn main() {\n    let s = \"|p\";\n}").is_empty(),
            "a string"
        );
        let pat = at("fn main() {\n    let |p = 1;\n}");
        assert!(!pat.contains(&"RUST_EXPRESSION"), "a pattern");
        assert!(at("#[|x]\nfn a() {}").contains(&"RUST_ATTRIBUTE"));
    }

    fn cx(text: &str, offset: usize) -> EvalCx {
        EvalCx {
            text: text.into(),
            offset,
            path: PathBuf::from("main.rs"),
            selection: String::new(),
            clipboard: None,
            functions: Rc::new(contribution().functions),
            comments: Default::default(),
            root: None,
        }
    }

    #[test]
    fn element_and_index_names() {
        let f = |s: &str| {
            collection_element_name(
                &TemplateCx {
                    text: "",
                    offset: 0,
                    path: Path::new("a.rs"),
                    selection: "",
                    clipboard: None,
                    comments: &Default::default(),
                    root: None,
                },
                &[s.to_string()],
            )
        };
        assert_eq!(f("items").as_deref(), Some("item"));
        assert_eq!(f("self.entries.iter()").as_deref(), Some("entry"));
        assert_eq!(f("boxes").as_deref(), Some("box"));
        assert_eq!(f("node_list").as_deref(), Some("node"));
        assert_eq!(f("get_users()").as_deref(), Some("get_user"));
        assert_eq!(f("vec"), None);
        let text = "fn main() {\n    let i = 0;\n    \n}";
        let e = oxide_workbench::live_templates::parse_expr("rustSuggestIndexName()").unwrap();
        let c = cx(text, text.find("    \n").unwrap() + 4);
        assert_eq!(c.eval(&e, &|_| None).as_deref(), Some("j"));
    }

    /// The documentation lists every template.
    #[test]
    fn every_template_is_documented() {
        let page = include_str!("../../docs/rust-live-templates.md");
        for t in templates() {
            assert!(page.contains(&format!("`{}`", t.name)), "{}", t.name);
        }
    }

    /// Every shipped template parses, has a context, and the common ones
    /// apply where RustRover offers them.
    #[test]
    fn shipped_templates_apply_in_their_places() {
        let all = templates();
        let names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
        for n in [
            "p", "pr", "pd", "ppd", "fmt", "wrt", "wrtn", "a", "ae", "tfn", "bfn", "tmod", "loop",
            "while", "whilel", "whilels", "iter", "for", "fori", "f", "pf", "main", "macro", "ifl",
            "ifls", "closure", "impl", "implt", "if", "else", "match", "st", "en", "tr", "dbg",
        ] {
            assert!(names.contains(&n), "{n}");
        }
        assert!(all.iter().all(|t| !t.contexts.is_empty()));
        let types: Vec<ContextType> =
            std::iter::once(oxide_workbench::live_templates::everywhere())
                .chain(contexts())
                .collect();
        let get = |n: &str| all.iter().find(|t| t.name == n).unwrap();
        let stmt = at("fn main() {\n    |p\n}");
        assert!(applies(get("p"), &stmt, &types));
        assert!(applies(get("fmt"), &stmt, &types));
        assert!(!applies(get("tfn"), &stmt, &types));
        let top = at("|tfn");
        assert!(applies(get("tfn"), &top, &types));
        assert!(applies(get("main"), &top, &types));
        assert!(!applies(get("p"), &top, &types));
        // `for`'s element follows the collection.
        let place = Place {
            indent: "    ",
            unit: "    ",
        };
        let t = instantiate(get("for"), &place, &cx("", 0));
        assert_eq!(t.text, "for  in  {\n        \n    }");
        let var = t.fields.iter().find(|f| f.name == "VAR").unwrap();
        let follow = var.compute.as_ref().unwrap();
        assert_eq!(
            follow(&|n| (n == "ITERABLE").then(|| "users".into())).as_deref(),
            Some("user")
        );
    }
}
