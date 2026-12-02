//! Class refactorings (D-912), WebStorm's, offered with ⌥Enter:
//!
//! - **Introduce field**: the selected expression in a method becomes
//!   `this.<name>`, the field declared at the class's top and assigned
//!   before the statement, where the expression was worked out;
//! - **Extract interface** (TypeScript): an interface of the class's
//!   public methods and fields, declared before it, which it implements;
//! - **Extract superclass**: a base class before it, which it extends,
//!   to pull members up into;
//! - **Pull members up**: a method or field moved into its superclass, when
//!   that's declared in the same file.

use std::ops::Range;

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::language::Intention;

use crate::intentions::{indent_of, src, unit};

fn class_of(n: Node) -> Option<Node> {
    let mut x = Some(n);
    while let Some(c) = x {
        if matches!(
            c.kind(),
            "class_declaration" | "abstract_class_declaration" | "class"
        ) {
            return Some(c);
        }
        x = c.parent();
    }
    None
}

fn body(class: Node) -> Option<Node> {
    class.child_by_field_name("body")
}

fn heritage<'a>(class: Node<'a>) -> Option<Node<'a>> {
    let mut c = class.walk();

    class
        .children(&mut c)
        .find(|x| x.kind() == "class_heritage")
}

/// The class's superclass's name, as written after `extends`.
fn extends<'a>(class: Node, text: &'a str) -> Option<&'a str> {
    let h = heritage(class)?;
    let mut c = h.walk();
    // TypeScript: `extends_clause` (value); JavaScript: the expression.

    h.named_children(&mut c).find_map(|x| match x.kind() {
        "extends_clause" => x.child_by_field_name("value").map(|v| src(v, text)),
        "identifier" | "member_expression" => Some(src(x, text)),
        _ => None,
    })
}

/// The class declared in the file named `name`.
fn class_named<'a>(root: Node<'a>, text: &str, name: &str) -> Option<Node<'a>> {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if matches!(n.kind(), "class_declaration" | "abstract_class_declaration")
            && n.child_by_field_name("name")
                .is_some_and(|x| src(x, text) == name)
        {
            return Some(n);
        }
        let mut c = n.walk();
        stack.extend(
            n.named_children(&mut c)
                .filter(|x| !matches!(x.kind(), "statement_block")),
        );
    }
    None
}

/// The whole lines a member takes (its indent to its line's end), for
/// moving it.
fn member_lines(text: &str, m: Node) -> Range<usize> {
    let start = text[..m.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    let end = text[m.end_byte()..]
        .find('\n')
        .map_or(text.len(), |i| m.end_byte() + i + 1);
    start..end
}

fn is_private(m: Node, text: &str) -> bool {
    let mut c = m.walk();
    let found = m.children(&mut c).any(|x| {
        (x.kind() == "accessibility_modifier" && src(x, text) != "public")
            || x.kind() == "private_property_identifier"
            || (x.kind() == "property_identifier" && src(x, text).starts_with('#'))
    });
    found
        || m.child_by_field_name("name")
            .is_some_and(|n| src(n, text).starts_with('#'))
}

fn is_static(m: Node, text: &str) -> bool {
    let mut c = m.walk();

    m.children(&mut c).any(|x| src(x, text) == "static")
}

pub fn find(here: Node, text: &str, at: Range<usize>, ts: bool, out: &mut Vec<Intention>) {
    let Some(class) = class_of(here) else { return };
    let Some(name) = class.child_by_field_name("name") else {
        return;
    };
    let cname = src(name, text);
    let on_name = name.start_byte() <= at.start && at.start <= name.end_byte();
    if on_name {
        if ts {
            extract_interface(class, cname, text, out);
        }
        extract_superclass(class, cname, text, out);
    }
    pull_up(here, class, text, at.start, out);
    if !at.is_empty() {
        introduce_field(here, class, text, at, ts, out);
    }
}

/// The methods and fields an interface takes: public, not static, not
/// the constructor; methods only where their return type is written or
/// they return nothing.
fn interface_members(class: Node, text: &str) -> Vec<String> {
    let Some(b) = body(class) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut c = b.walk();
    for m in b.named_children(&mut c) {
        if is_private(m, text) || is_static(m, text) {
            continue;
        }
        match m.kind() {
            "method_definition" => {
                let Some(n) = m.child_by_field_name("name") else {
                    continue;
                };
                let name = src(n, text);
                if name == "constructor" {
                    continue;
                }
                let params = m
                    .child_by_field_name("parameters")
                    .map_or("()", |p| src(p, text));
                let ret = match m.child_by_field_name("return_type") {
                    Some(r) => src(r, text).to_string(),
                    None => {
                        let returns = m
                            .child_by_field_name("body")
                            .is_some_and(|b| returns_value(b, text));
                        if returns {
                            continue;
                        }
                        ": void".to_string()
                    }
                };
                out.push(format!("{name}{params}{ret};"));
            }
            "public_field_definition" => {
                let Some(n) = m.child_by_field_name("name") else {
                    continue;
                };
                let Some(t) = m.child_by_field_name("type") else {
                    continue;
                };
                out.push(format!("{}{};", src(n, text), src(t, text)));
            }
            _ => {}
        }
    }
    out
}

fn returns_value(n: Node, text: &str) -> bool {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.kind() == "return_statement" && x.named_child_count() > 0 {
            return true;
        }
        if matches!(
            x.kind(),
            "function_expression" | "arrow_function" | "function_declaration" | "class"
        ) {
            continue;
        }
        let mut c = x.walk();
        stack.extend(x.named_children(&mut c));
    }
    let _ = text;
    false
}

/// Where a declaration before the class goes: the class's statement (an
/// `export` around it), at its line's start.
fn before_class(class: Node, text: &str) -> usize {
    let stmt = class
        .parent()
        .filter(|p| p.kind() == "export_statement")
        .unwrap_or(class);
    text[..stmt.start_byte()].rfind('\n').map_or(0, |i| i + 1)
}

fn extract_interface(class: Node, cname: &str, text: &str, out: &mut Vec<Intention>) {
    let members = interface_members(class, text);
    if members.is_empty() {
        return;
    }
    let iname = format!("I{cname}");
    if text.contains(&format!("interface {iname}")) {
        return;
    }
    let indent = indent_of(text, class.start_byte());
    let u = unit(text);
    let exported = class
        .parent()
        .is_some_and(|p| p.kind() == "export_statement");
    let mut decl = format!(
        "{indent}{}interface {iname} {{\n",
        if exported { "export " } else { "" }
    );
    for m in &members {
        decl += &format!("{indent}{u}{m}\n");
    }
    decl += &format!("{indent}}}\n\n");
    let at = before_class(class, text);
    // `implements I…` after the heritage (or the name).
    let (pos, add) = match heritage(class) {
        Some(h) => {
            let mut c = h.walk();
            let has_impl = h
                .named_children(&mut c)
                .find(|x| x.kind() == "implements_clause");
            match has_impl {
                Some(i) => (i.end_byte(), format!(", {iname}")),
                None => (h.end_byte(), format!(" implements {iname}")),
            }
        }
        None => {
            let end = class
                .child_by_field_name("type_parameters")
                .or_else(|| class.child_by_field_name("name"))
                .map_or(class.start_byte(), |n| n.end_byte());
            (end, format!(" implements {iname}"))
        }
    };
    out.push(Intention {
        id: "extract-interface",
        title: format!("Extract interface '{iname}'"),
        edits: vec![(at..at, decl), (pos..pos, add)],
        caret: None,
    });
}

fn extract_superclass(class: Node, cname: &str, text: &str, out: &mut Vec<Intention>) {
    let base = format!("{cname}Base");
    if text.contains(&format!("class {base}")) {
        return;
    }
    let indent = indent_of(text, class.start_byte());
    let exported = class
        .parent()
        .is_some_and(|p| p.kind() == "export_statement");
    let parent = extends(class, text);
    let mut decl = format!(
        "{indent}{}class {base}{} {{\n{indent}}}\n\n",
        if exported { "export " } else { "" },
        parent.map(|p| format!(" extends {p}")).unwrap_or_default()
    );
    let at = before_class(class, text);
    let edit = match heritage(class) {
        // `extends P` becomes `extends <base>`, P now the base's.
        Some(h) if parent.is_some() => {
            let mut c = h.walk();
            let target = h.named_children(&mut c).find_map(|x| match x.kind() {
                "extends_clause" => x.child_by_field_name("value"),
                "identifier" | "member_expression" => Some(x),
                _ => None,
            });
            match target {
                Some(t) => (t.byte_range(), base.clone()),
                None => return,
            }
        }
        _ => {
            let end = class
                .child_by_field_name("type_parameters")
                .or_else(|| class.child_by_field_name("name"))
                .map_or(class.start_byte(), |n| n.end_byte());
            (end..end, format!(" extends {base}"))
        }
    };
    if parent.is_none() && heritage(class).is_some() {
        // Only `implements`: the base goes before it.
        decl = decl.clone();
    }
    out.push(Intention {
        id: "extract-superclass",
        title: format!("Extract superclass '{base}'"),
        edits: vec![(at..at, decl), edit],
        caret: None,
    });
}

fn pull_up(here: Node, class: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let Some(parent) = extends(class, text) else {
        return;
    };
    let Some(b) = body(class) else { return };
    // The member the caret's on (its name or its first line).
    let mut m = here;
    while m.parent() != Some(b) {
        let Some(p) = m.parent() else { return };
        m = p;
    }
    if !matches!(
        m.kind(),
        "method_definition" | "public_field_definition" | "field_definition"
    ) {
        return;
    }
    let Some(n) = m
        .child_by_field_name("name")
        .or_else(|| m.child_by_field_name("property"))
    else {
        return;
    };
    let name = src(n, text);
    if name == "constructor"
        || at
            > m.child_by_field_name("body")
                .map_or(m.end_byte(), |b| b.start_byte())
    {
        return;
    }
    let root = {
        let mut r = class;
        while let Some(p) = r.parent() {
            r = p;
        }
        r
    };
    let Some(base) = class_named(root, text, parent) else {
        return;
    };
    let Some(base_body) = body(base) else { return };
    // Already there: nothing to pull.
    let mut c = base_body.walk();
    if base_body.named_children(&mut c).any(|x| {
        x.child_by_field_name("name")
            .is_some_and(|y| src(y, text) == name)
    }) {
        return;
    }
    let lines = member_lines(text, m);
    let member = &text[lines.clone()];
    let from_indent = indent_of(text, m.start_byte());
    let close = base_body.end_byte() - 1;
    let close_line = text[..close].rfind('\n').map_or(0, |i| i + 1);
    let base_indent = indent_of(text, base.start_byte());
    let to_indent = format!("{base_indent}{}", unit(text));
    let moved: String = member
        .lines()
        .map(|l| {
            let rest = l.strip_prefix(from_indent).unwrap_or(l.trim_start());
            if rest.is_empty() {
                "\n".to_string()
            } else {
                format!("{to_indent}{rest}\n")
            }
        })
        .collect();
    // An empty base `{\n}`: put it inside; else before its `}`.
    let insert_at = if text[base_body.start_byte() + 1..close].trim().is_empty() {
        close_line.max(base_body.start_byte() + 1)
    } else {
        close_line
    };
    let insert = if text[base_body.start_byte() + 1..insert_at].ends_with('\n') {
        moved
    } else {
        format!("\n{moved}")
    };
    out.push(Intention {
        id: "pull-members-up",
        title: format!("Pull '{name}' up to '{parent}'"),
        edits: vec![(insert_at..insert_at, insert), (lines, String::new())],
        caret: None,
    });
}

fn introduce_field(
    here: Node,
    class: Node,
    text: &str,
    at: Range<usize>,
    ts: bool,
    out: &mut Vec<Intention>,
) {
    // The selection, one expression inside a method's statement.
    let trimmed = text[at.clone()].trim();
    if trimmed.is_empty() {
        return;
    }
    let s = at.start + text[at.clone()].find(trimmed).unwrap_or(0);
    let e = s + trimmed.len();
    let mut n = here;
    while n.byte_range() != (s..e) {
        let Some(p) = n.parent() else { return };
        if p.start_byte() < s || p.end_byte() > e {
            return;
        }
        n = p;
    }
    let mut stmt = n;
    loop {
        let Some(p) = stmt.parent() else { return };
        if p.kind() == "statement_block" {
            break;
        }
        stmt = p;
    }
    let mut method = stmt;
    while method.kind() != "method_definition" {
        let Some(p) = method.parent() else { return };
        method = p;
    }
    if class_of(method) != Some(class) || is_static(method, text) {
        return;
    }
    let Some(b) = body(class) else { return };
    let expr = src(n, text);
    let word: String = expr
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .find(|w| w.chars().next().is_some_and(char::is_alphabetic))
        .unwrap_or("value")
        .to_string();
    let name = if expr.starts_with(['"', '\'', '`']) {
        "value".to_string()
    } else {
        word
    };
    if text[b.byte_range()].contains(&format!("{name};"))
        || text[b.byte_range()].contains(&format!("{name}:"))
    {
        return;
    }
    let u = unit(text);
    let class_indent = indent_of(text, class.start_byte());
    let field_indent = format!("{class_indent}{u}");
    let decl = if ts {
        format!("{field_indent}private {name};\n\n")
    } else {
        format!("{field_indent}{name};\n\n")
    };
    let first_line = text[b.start_byte()..]
        .find('\n')
        .map_or(b.end_byte(), |i| b.start_byte() + i + 1);
    let stmt_line = text[..stmt.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    let stmt_indent = indent_of(text, stmt.start_byte());
    out.push(Intention {
        id: "introduce-field",
        title: format!("Introduce field '{name}'"),
        edits: vec![
            (first_line..first_line, decl),
            (
                stmt_line..stmt_line,
                format!("{stmt_indent}this.{name} = {expr};\n"),
            ),
            (n.byte_range(), format!("this.{name}")),
        ],
        caret: None,
    });
}

#[cfg(test)]
mod tests {
    use oxide_workbench::language::Intention;

    fn run(ts: bool, text: &str, at: &str, len: usize) -> Vec<Intention> {
        let lang: oxide_syntax::tree_sitter::Language = if ts {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
        } else {
            tree_sitter_javascript::LANGUAGE.into()
        };
        let i = text.find(at).unwrap();
        crate::intentions::find(&lang, text, i..i + len)
    }

    fn applied(text: &str, i: &Intention) -> String {
        let mut edits = i.edits.clone();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut out = text.to_string();
        for (r, s) in edits {
            out.replace_range(r, &s);
        }
        out
    }

    fn pick<'a>(v: &'a [Intention], id: &str) -> &'a Intention {
        v.iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("no {id}: {v:?}"))
    }

    #[test]
    fn extracts_an_interface_and_a_superclass() {
        let t = "export class Cart {\n  items: string[] = [];\n  private secret = 1;\n  add(x: string): void {\n    this.items.push(x);\n  }\n  count() {\n    return this.items.length;\n  }\n}\n";
        let v = run(true, t, "Cart", 0);
        assert_eq!(
            applied(t, pick(&v, "extract-interface")),
            "export interface ICart {\n  items: string[];\n  add(x: string): void;\n}\n\nexport class Cart implements ICart {\n  items: string[] = [];\n  private secret = 1;\n  add(x: string): void {\n    this.items.push(x);\n  }\n  count() {\n    return this.items.length;\n  }\n}\n",
            "count() returns a value without a written type: left out"
        );
        assert!(
            applied(t, pick(&v, "extract-superclass"))
                .starts_with("export class CartBase {\n}\n\nexport class Cart extends CartBase {")
        );
    }

    #[test]
    fn pulls_a_method_up() {
        let t =
            "class Base {\n}\n\nclass Shop extends Base {\n  greet() {\n    return 1;\n  }\n}\n";
        let v = run(false, t, "greet", 0);
        assert_eq!(
            applied(t, pick(&v, "pull-members-up")),
            "class Base {\n  greet() {\n    return 1;\n  }\n}\n\nclass Shop extends Base {\n}\n"
        );
    }

    #[test]
    fn introduces_a_field() {
        let t = "class A {\n  run() {\n    return compute(1) + 2;\n  }\n}\n";
        let v = run(true, t, "compute(1)", 10);
        assert_eq!(
            applied(t, pick(&v, "introduce-field")),
            "class A {\n  private compute;\n\n  run() {\n    this.compute = compute(1);\n    return this.compute + 2;\n  }\n}\n"
        );
    }
}
