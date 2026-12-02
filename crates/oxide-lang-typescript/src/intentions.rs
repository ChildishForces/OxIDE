//! JavaScript's and TypeScript's own intentions (D-509), beside the shared
//! ones from `queries/intentions-typescript.scm`: WebStorm's
//! - **Convert to function declaration**: `const f = (…) => …;`;
//! - **Convert to arrow function**: `function f(…) { … }`, without `this`
//!   or `arguments` (they'd mean something else);
//! - **Replace with template string**: a `+` chain with a string among its
//!   first two operands (so every `+` joins strings);
//! - **Split into separate declarations**: `let a = 1, b = 2;`;
//! - **Replace 'forEach' with 'for…of'** and back (D-516): a callback with
//!   one parameter and no `return`; a loop without `break`, `continue`,
//!   `return`, `await` or `yield`.

use std::ops::Range;

use oxide_syntax::tree_sitter::{Language, Node};
use oxide_workbench::language::Intention;

/// The intentions here at `at` (a byte range) in `text`.
pub fn find(language: &Language, text: &str, at: Range<usize>) -> Vec<Intention> {
    let mut parser = oxide_syntax::parser_for(language);
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let last = if at.is_empty() { at.end } else { at.end - 1 };
    let Some(here) = tree.root_node().descendant_for_byte_range(at.start, last) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut node = Some(here);
    let mut concat_done = false;
    while let Some(n) = node {
        match n.kind() {
            "lexical_declaration" | "variable_declaration" => {
                to_function(n, text, at.start, &mut out);
                split(n, text, &mut out);
            }
            "function_declaration" => to_arrow(n, text, at.start, &mut out),
            "expression_statement" => for_each_to_for_of(n, text, &mut out),
            "for_in_statement" => for_of_to_for_each(n, text, at.start, &mut out),
            "binary_expression" if !concat_done && op(n, text) == "+" => {
                concat_done = true;
                to_template(n, text, &mut out);
            }
            _ => {}
        }
        node = n.parent();
    }
    crate::rewrites::find(here, text, at.start, &mut out);
    // Class refactorings (D-912); interfaces only where there are types.
    let ts = language.id_for_node_kind("type_annotation", true) != 0;
    crate::classes::find(here, text, at, ts, &mut out);
    out
}

pub(crate) fn src<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

pub(crate) fn op<'a>(n: Node, text: &'a str) -> &'a str {
    n.child_by_field_name("operator")
        .map_or("", |o| src(o, text))
}

pub(crate) fn indent_of(text: &str, at: usize) -> &str {
    let s = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[s..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

pub(crate) fn unit(text: &str) -> &str {
    text.lines()
        .map(|l| &l[..l.len() - l.trim_start_matches([' ', '\t']).len()])
        .find(|w| !w.is_empty())
        .unwrap_or("  ")
}

/// Whether `n` uses `this` or `arguments` outside nested functions.
pub(crate) fn uses_this(n: Node, text: &str) -> bool {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        match x.kind() {
            "this" => return true,
            "identifier" if src(x, text) == "arguments" => return true,
            // A nested function has its own (an arrow shares them).
            "function_expression"
            | "function_declaration"
            | "method_definition"
            | "generator_function"
            | "generator_function_declaration"
            | "class_body"
                if x.id() != n.id() =>
            {
                continue;
            }
            _ => {}
        }
        let mut c = x.walk();
        stack.extend(x.children(&mut c));
    }
    false
}

pub(crate) fn is_async(n: Node) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|k| k.kind() == "async")
}

/// `const f = (a) => …;` → `function f(a) { … }`.
fn to_function(decl: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let mut c = decl.walk();
    let declarators: Vec<Node> = decl
        .named_children(&mut c)
        .filter(|k| k.kind() == "variable_declarator")
        .collect();
    let [d] = declarators.as_slice() else {
        return;
    };
    let (Some(name), Some(f)) = (
        d.child_by_field_name("name"),
        d.child_by_field_name("value"),
    ) else {
        return;
    };
    if f.kind() != "arrow_function"
        || d.child_by_field_name("type").is_some()
        || name.kind() != "identifier"
    {
        return;
    }
    let Some(body) = f.child_by_field_name("body") else {
        return;
    };
    // In its head, not its body; and not if it means `this`.
    if at >= body.start_byte() || uses_this(f, text) {
        return;
    }
    let params = match (
        f.child_by_field_name("parameters"),
        f.child_by_field_name("parameter"),
    ) {
        (Some(p), _) => src(p, text).to_string(),
        (None, Some(p)) => format!("({})", src(p, text)),
        _ => return,
    };
    let tp = f
        .child_by_field_name("type_parameters")
        .map_or("", |t| src(t, text));
    let rt = f
        .child_by_field_name("return_type")
        .map_or("", |t| src(t, text));
    let indent = indent_of(text, decl.start_byte());
    let body = if body.kind() == "statement_block" {
        src(body, text).to_string()
    } else {
        format!(
            "{{\n{indent}{}return {};\n{indent}}}",
            unit(text),
            src(body, text)
        )
    };
    let asyncw = if is_async(f) { "async " } else { "" };
    out.push(Intention {
        id: "to-function",
        title: "Convert to function declaration".into(),
        edits: vec![(
            decl.byte_range(),
            format!(
                "{asyncw}function {}{tp}{params}{rt} {body}",
                src(name, text)
            ),
        )],
        caret: None,
    });
}

/// `function f(a) { … }` → `const f = (a) => { … };`.
fn to_arrow(f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(name), Some(params), Some(body)) = (
        f.child_by_field_name("name"),
        f.child_by_field_name("parameters"),
        f.child_by_field_name("body"),
    ) else {
        return;
    };
    if at >= body.start_byte() || uses_this(body, text) {
        return;
    }
    let tp = f
        .child_by_field_name("type_parameters")
        .map_or("", |t| src(t, text));
    let rt = f
        .child_by_field_name("return_type")
        .map_or("", |t| src(t, text));
    let asyncw = if is_async(f) { "async " } else { "" };
    out.push(Intention {
        id: "to-arrow",
        title: "Convert to arrow function".into(),
        edits: vec![(
            f.byte_range(),
            format!(
                "const {} = {asyncw}{tp}{}{rt} => {};",
                src(name, text),
                src(params, text),
                src(body, text)
            ),
        )],
        caret: None,
    });
}

/// A string literal's content for a template string, and whether it is
/// one.
fn string_part(n: Node, text: &str) -> Option<String> {
    match n.kind() {
        "string" => {
            let s = src(n, text);
            let q = s.chars().next()?;
            let inner = &s[1..s.len() - 1];
            Some(
                inner
                    .replace(&format!("\\{q}"), &q.to_string())
                    .replace('`', "\\`")
                    .replace("${", "\\${"),
            )
        }
        "template_string" => {
            let s = src(n, text);
            Some(s[1..s.len() - 1].to_string())
        }
        _ => None,
    }
}

/// `"a" + x + "b"` → `` `a${x}b` ``.
fn to_template(n: Node, text: &str, out: &mut Vec<Intention>) {
    // The whole chain.
    let mut top = n;
    while let Some(p) = top.parent() {
        if p.kind() == "binary_expression" && op(p, text) == "+" {
            top = p;
        } else {
            break;
        }
    }
    let mut operands = Vec::new();
    let mut x = top;
    loop {
        let (Some(l), Some(r)) = (
            x.child_by_field_name("left"),
            x.child_by_field_name("right"),
        ) else {
            return;
        };
        operands.push(r);
        if l.kind() == "binary_expression" && op(l, text) == "+" {
            x = l;
        } else {
            operands.push(l);
            break;
        }
    }
    operands.reverse();
    // Strings from the first `+` on: one of the first two is a string.
    if !operands
        .iter()
        .take(2)
        .any(|o| string_part(*o, text).is_some())
    {
        return;
    }
    let mut t = String::from("`");
    for o in &operands {
        match string_part(*o, text) {
            Some(s) => t.push_str(&s),
            None => {
                let e = src(*o, text);
                let e = e
                    .strip_prefix('(')
                    .and_then(|e| e.strip_suffix(')'))
                    .filter(|_| o.kind() == "parenthesized_expression")
                    .unwrap_or(e);
                t.push_str(&format!("${{{e}}}"));
            }
        }
    }
    t.push('`');
    out.push(Intention {
        id: "to-template",
        title: "Replace with template string".into(),
        edits: vec![(top.byte_range(), t)],
        caret: None,
    });
}

/// `let a = 1, b = 2;` → one declaration a line.
fn split(decl: Node, text: &str, out: &mut Vec<Intention>) {
    let mut c = decl.walk();
    let declarators: Vec<Node> = decl
        .named_children(&mut c)
        .filter(|k| k.kind() == "variable_declarator")
        .collect();
    if declarators.len() < 2 {
        return;
    }
    let kind = decl.child(0).map_or("let", |k| src(k, text));
    let indent = indent_of(text, decl.start_byte());
    let lines: Vec<String> = declarators
        .iter()
        .map(|d| format!("{kind} {};", src(*d, text)))
        .collect();
    out.push(Intention {
        id: "split-declaration",
        title: "Split into separate declarations".into(),
        edits: vec![(decl.byte_range(), lines.join(&format!("\n{indent}")))],
        caret: None,
    });
}

/// Whether `n` holds one of `kinds` outside nested functions.
pub(crate) fn contains_kind(n: Node, kinds: &[&str]) -> bool {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.id() != n.id() && kinds.contains(&x.kind()) {
            return true;
        }
        if x.id() != n.id()
            && matches!(
                x.kind(),
                "function_expression"
                    | "arrow_function"
                    | "function_declaration"
                    | "method_definition"
                    | "generator_function"
                    | "class_body"
            )
        {
            continue;
        }
        let mut c = x.walk();
        stack.extend(x.children(&mut c));
    }
    false
}

/// `xs.forEach((x) => { … });` → `for (const x of xs) { … }`.
fn for_each_to_for_of(stmt: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(call) = stmt
        .named_child(0)
        .filter(|c| c.kind() == "call_expression")
    else {
        return;
    };
    let (Some(f), Some(args)) = (
        call.child_by_field_name("function"),
        call.child_by_field_name("arguments"),
    ) else {
        return;
    };
    if f.kind() != "member_expression"
        || f.child_by_field_name("property").map(|p| src(p, text)) != Some("forEach")
    {
        return;
    }
    let Some(object) = f.child_by_field_name("object") else {
        return;
    };
    let mut c = args.walk();
    let list: Vec<Node> = args.named_children(&mut c).collect();
    let [cb] = list.as_slice() else {
        return;
    };
    if cb.kind() != "arrow_function" || is_async(*cb) {
        return;
    }
    let param = match (
        cb.child_by_field_name("parameter"),
        cb.child_by_field_name("parameters"),
    ) {
        (Some(p), _) => src(p, text).to_string(),
        (None, Some(ps)) => {
            let mut c = ps.walk();
            let names: Vec<Node> = ps.named_children(&mut c).collect();
            match names.as_slice() {
                // `(x)`, `({ a, b })`; a typed `(x: T)` loses its type.
                [one] => {
                    let p = one.child_by_field_name("pattern").unwrap_or(*one);
                    src(p, text).to_string()
                }
                _ => return,
            }
        }
        _ => return,
    };
    let Some(body) = cb.child_by_field_name("body") else {
        return;
    };
    if contains_kind(body, &["return_statement"]) {
        return;
    }
    let indent = indent_of(text, stmt.start_byte());
    let body = if body.kind() == "statement_block" {
        src(body, text).to_string()
    } else {
        format!("{{\n{indent}{}{};\n{indent}}}", unit(text), src(body, text))
    };
    out.push(Intention {
        id: "foreach-to-for-of",
        title: "Replace 'forEach' with 'for…of'".into(),
        edits: vec![(
            stmt.byte_range(),
            format!("for (const {param} of {}) {body}", src(object, text)),
        )],
        caret: None,
    });
}

/// `for (const x of xs) { … }` → `xs.forEach((x) => { … });`, in its head.
fn for_of_to_for_each(stmt: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(left), Some(right), Some(body)) = (
        stmt.child_by_field_name("left"),
        stmt.child_by_field_name("right"),
        stmt.child_by_field_name("body"),
    ) else {
        return;
    };
    let of = stmt.child_by_field_name("operator").map(|o| src(o, text)) == Some("of");
    let awaited = {
        let mut c = stmt.walk();
        stmt.children(&mut c).any(|k| k.kind() == "await")
    };
    if !of || awaited || at >= body.start_byte() {
        return;
    }
    if contains_kind(
        body,
        &[
            "break_statement",
            "continue_statement",
            "return_statement",
            "await_expression",
            "yield_expression",
        ],
    ) {
        return;
    }
    let indent = indent_of(text, stmt.start_byte());
    let body = if body.kind() == "statement_block" {
        src(body, text).to_string()
    } else {
        format!("{{\n{indent}{}{}\n{indent}}}", unit(text), src(body, text))
    };
    out.push(Intention {
        id: "for-of-to-foreach",
        title: "Replace 'for…of' with 'forEach'".into(),
        edits: vec![(
            stmt.byte_range(),
            format!(
                "{}.forEach(({}) => {body});",
                src(right, text),
                src(left, text)
            ),
        )],
        caret: None,
    });
}
