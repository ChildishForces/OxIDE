//! More of WebStorm's intentions for JavaScript and TypeScript (D-518),
//! beside those in `intentions.rs`:
//! - **Add / Remove braces from arrow function** (`=> x` ↔ `=> { return x; }`);
//! - **Replace with string concatenation** (a template string, untagged);
//! - **Expand shorthand property** and **Use shorthand property**
//!   (objects and destructuring patterns);
//! - **Convert to double / single quotes**;
//! - **Add / Remove braces** on `if`, `else`, `for`, `while` and `do` bodies
//!   (not where removing them would move an `else`);
//! - **Convert 'var' to 'const'** (or `let` if it's assigned again), where
//!   block scope can't change what it means: at a function's or the file's
//!   top level, never used before it nor declared twice;
//! - **Split into declaration and assignment** and **Join declaration and
//!   assignment**;
//! - **Replace with 'for…of'**: an indexed `for` whose index is only used to
//!   read `xs[i]`;
//! - **Replace 'if' with 'switch'** (`===` against one subject, `||` for
//!   several cases) and **Replace 'switch' with 'if'** (no fallthrough);
//! - **Convert to optional chain expression** (`a && a.b && a.b.c`) and
//!   **Replace with '??'** (`a != null ? a : b`);
//! - **Introduce object / array destructuring** from adjacent declarations
//!   reading one object's properties or one array's first elements;
//! - **Convert require to import** at the top level;
//! - JSX: **Wrap attribute value in braces** and back.

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::language::Intention;

use crate::intentions::{contains_kind, indent_of, is_async, op, src, unit, uses_this};

/// The intentions here, walking out from `here`.
pub fn find(here: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let mut node = Some(here);
    let mut seen: Vec<&str> = Vec::new();
    let mut first = |k: &'static str| {
        let new = !seen.contains(&k);
        seen.push(k);
        new
    };
    while let Some(n) = node {
        match n.kind() {
            "arrow_function" if first("arrow") => arrow_braces(n, text, out),
            "template_string" if first("template") => template_to_concat(n, text, out),
            "shorthand_property_identifier" | "shorthand_property_identifier_pattern" => {
                out.push(Intention {
                    id: "expand-shorthand",
                    title: "Expand shorthand property".into(),
                    edits: vec![(n.byte_range(), format!("{0}: {0}", src(n, text)))],
                    caret: None,
                });
            }
            "pair" | "pair_pattern" if first("pair") => shorthand(n, text, out),
            "string" if first("string") => quotes(n, text, out),
            "if_statement" | "else_clause" | "for_statement" | "for_in_statement"
            | "while_statement" | "do_statement"
                if first("braces") =>
            {
                braces(n, text, at, out);
            }
            "variable_declaration" | "lexical_declaration" if first("decl") => {
                if n.kind() == "variable_declaration" {
                    var_to_const(n, text, out);
                }
                split_join(n, text, out);
                destructure(n, text, out);
                require_to_import(n, text, out);
            }
            "expression_statement" if first("stmt") => require_to_import(n, text, out),
            _ => {}
        }
        match n.kind() {
            "for_statement" if first("indexed") => indexed_for(n, text, at, out),
            "if_statement" if first("if-switch") => if_to_switch(n, text, at, out),
            "switch_statement" if first("switch-if") => switch_to_if(n, text, at, out),
            "binary_expression" if op(n, text) == "&&" && first("chain") => {
                optional_chain(n, text, out);
            }
            "ternary_expression" if first("ternary") => nullish(n, text, out),
            "jsx_attribute" if first("jsx") => jsx_attribute(n, text, out),
            "function_declaration"
            | "function_expression"
            | "arrow_function"
            | "method_definition"
                if first("async") =>
            {
                to_async(n, text, at, out);
            }
            "jsx_element" | "jsx_self_closing_element" if first("fragment") => {
                wrap_in_fragment(n, text, at, out);
            }
            _ => {}
        }
        node = n.parent();
    }
}

fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

/// An expression that needs no parentheses beside `+` or `?.`.
fn primary(n: Node) -> bool {
    matches!(
        n.kind(),
        "identifier"
            | "member_expression"
            | "subscript_expression"
            | "call_expression"
            | "parenthesized_expression"
            | "number"
            | "string"
            | "template_string"
            | "this"
            | "true"
            | "false"
            | "null"
            | "undefined"
            | "array"
            | "object"
            | "property_identifier"
    )
}

/// `=> x` ↔ `=> { return x; }`.
fn arrow_braces(f: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(body) = f.child_by_field_name("body") else {
        return;
    };
    let indent = indent_of(text, f.start_byte());
    if body.kind() != "statement_block" {
        let mut e = src(body, text);
        if body.kind() == "parenthesized_expression"
            && named(body).first().is_some_and(|o| o.kind() == "object")
        {
            e = &e[1..e.len() - 1];
        }
        out.push(Intention {
            id: "arrow-add-braces",
            title: "Add braces to arrow function".into(),
            edits: vec![(
                body.byte_range(),
                format!("{{\n{indent}{}return {e};\n{indent}}}", unit(text)),
            )],
            caret: None,
        });
        return;
    }
    let stmts = named(body);
    let [ret] = stmts.as_slice() else { return };
    let Some(e) = (ret.kind() == "return_statement")
        .then(|| ret.named_child(0))
        .flatten()
    else {
        return;
    };
    let v = src(e, text);
    let v = if matches!(e.kind(), "object" | "sequence_expression") {
        format!("({v})")
    } else {
        v.to_string()
    };
    out.push(Intention {
        id: "arrow-remove-braces",
        title: "Remove braces from arrow function".into(),
        edits: vec![(body.byte_range(), v)],
        caret: None,
    });
}

/// The quote most of the file's strings use.
fn file_quote(text: &str) -> char {
    if text.matches('\'').count() > text.matches('"').count() {
        '\''
    } else {
        '"'
    }
}

/// `` `a${x}b` `` → `"a" + x + "b"`.
fn template_to_concat(t: Node, text: &str, out: &mut Vec<Intention>) {
    if t.parent().is_some_and(|p| {
        p.kind() == "call_expression"
            && p.child_by_field_name("arguments").map(|a| a.id()) == Some(t.id())
    }) {
        return;
    }
    let q = file_quote(text);
    let quote = |raw: &str| -> String {
        let mut s = String::new();
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('`') => s.push('`'),
                    Some('$') => s.push('$'),
                    Some(n) => {
                        s.push('\\');
                        s.push(n);
                    }
                    None => s.push('\\'),
                },
                '\n' => s.push_str("\\n"),
                '\r' => s.push_str("\\r"),
                c if c == q => {
                    s.push('\\');
                    s.push(c);
                }
                c => s.push(c),
            }
        }
        format!("{q}{s}{q}")
    };
    let mut parts: Vec<(bool, String)> = Vec::new();
    let mut lit = String::new();
    let mut pos = t.start_byte() + 1;
    for s in named(t)
        .into_iter()
        .filter(|k| k.kind() == "template_substitution")
    {
        lit.push_str(&text[pos..s.start_byte()]);
        if !lit.is_empty() {
            parts.push((true, quote(&lit)));
            lit.clear();
        }
        let Some(e) = s.named_child(0) else { return };
        let v = src(e, text);
        parts.push((
            false,
            if primary(e) {
                v.to_string()
            } else {
                format!("({v})")
            },
        ));
        pos = s.end_byte();
    }
    lit.push_str(&text[pos..t.end_byte() - 1]);
    if !lit.is_empty() || parts.is_empty() {
        parts.push((true, quote(&lit)));
    }
    // A string among the first two, so every `+` joins strings.
    if !parts.iter().take(2).any(|p| p.0) {
        parts.insert(0, (true, format!("{q}{q}")));
    }
    let joined: Vec<String> = parts.into_iter().map(|p| p.1).collect();
    out.push(Intention {
        id: "template-to-concat",
        title: "Replace with string concatenation".into(),
        edits: vec![(t.byte_range(), joined.join(" + "))],
        caret: None,
    });
}

/// `{ a: a }` → `{ a }`.
fn shorthand(pair: Node, text: &str, out: &mut Vec<Intention>) {
    let (Some(k), Some(v)) = (
        pair.child_by_field_name("key"),
        pair.child_by_field_name("value"),
    ) else {
        return;
    };
    if k.kind() == "property_identifier" && v.kind() == "identifier" && src(k, text) == src(v, text)
    {
        out.push(Intention {
            id: "use-shorthand",
            title: "Use shorthand property".into(),
            edits: vec![(pair.byte_range(), src(k, text).to_string())],
            caret: None,
        });
    }
}

/// `'x'` ↔ `"x"`.
fn quotes(s: Node, text: &str, out: &mut Vec<Intention>) {
    if s.parent()
        .is_some_and(|p| matches!(p.kind(), "jsx_attribute" | "jsx_element"))
    {
        return;
    }
    let all = src(s, text);
    let Some(q) = all.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        return;
    };
    let other = if q == '"' { '\'' } else { '"' };
    let mut body = String::new();
    let mut chars = all[1..all.len() - 1].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(n) if n == q => body.push(n),
                Some(n) => {
                    body.push('\\');
                    body.push(n);
                }
                None => body.push('\\'),
            },
            c if c == other => {
                body.push('\\');
                body.push(c);
            }
            c => body.push(c),
        }
    }
    let (id, title) = if other == '"' {
        ("to-double-quotes", "Convert to double quotes")
    } else {
        ("to-single-quotes", "Convert to single quotes")
    };
    out.push(Intention {
        id,
        title: title.into(),
        edits: vec![(s.byte_range(), format!("{other}{body}{other}"))],
        caret: None,
    });
}

/// Braces on a statement's body, from its head.
fn braces(stmt: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (body, keyword) = match stmt.kind() {
        "if_statement" => (stmt.child_by_field_name("consequence"), "if"),
        "else_clause" => (stmt.named_child(0), "else"),
        "for_statement" | "for_in_statement" => (stmt.child_by_field_name("body"), "for"),
        "while_statement" => (stmt.child_by_field_name("body"), "while"),
        "do_statement" => (stmt.child_by_field_name("body"), "do"),
        _ => return,
    };
    let Some(body) = body else { return };
    if at >= body.start_byte() || body.kind() == "if_statement" {
        return;
    }
    let Some(prev) = body.prev_sibling() else {
        return;
    };
    let indent = indent_of(text, stmt.start_byte());
    let indent = if stmt.kind() == "else_clause" {
        stmt.parent()
            .map_or(indent, |p| indent_of(text, p.start_byte()))
    } else {
        indent
    };
    if body.kind() != "statement_block" {
        out.push(Intention {
            id: "add-braces",
            title: format!("Add braces to '{keyword}' statement"),
            edits: vec![(
                prev.end_byte()..body.end_byte(),
                format!(" {{\n{indent}{}{}\n{indent}}}", unit(text), src(body, text)),
            )],
            caret: None,
        });
        return;
    }
    let stmts = named(body);
    let [one] = stmts.as_slice() else { return };
    if matches!(
        one.kind(),
        "lexical_declaration" | "function_declaration" | "class_declaration" | "comment"
    ) || src(*one, text).contains('\n')
    {
        return;
    }
    // `if (a) { if (b) x; } else y` would give the `else` to the inner one.
    let dangling = stmt.kind() == "if_statement"
        && stmt.child_by_field_name("alternative").is_some()
        && one.kind() == "if_statement";
    if dangling {
        return;
    }
    out.push(Intention {
        id: "remove-braces",
        title: format!("Remove braces from '{keyword}' statement"),
        edits: vec![(
            prev.end_byte()..body.end_byte(),
            format!(" {}", src(*one, text)),
        )],
        caret: None,
    });
}

/// The identifiers a declarator's name pattern declares.
fn declared<'a>(pattern: Node, text: &'a str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut stack = vec![pattern];
    while let Some(x) = stack.pop() {
        match x.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => out.push(src(x, text)),
            // Defaults and keys aren't names.
            "object_assignment_pattern" | "assignment_pattern" => {
                if let Some(l) = x.child_by_field_name("left") {
                    stack.push(l);
                }
            }
            "pair_pattern" => {
                if let Some(v) = x.child_by_field_name("value") {
                    stack.push(v);
                }
            }
            _ => {
                let mut c = x.walk();
                stack.extend(x.named_children(&mut c));
            }
        }
    }
    out
}

/// Every node under `n`.
fn all(n: Node) -> Vec<Node> {
    let mut out = Vec::new();
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        out.push(x);
        let mut c = x.walk();
        stack.extend(x.children(&mut c));
    }
    out
}

/// Whether `name` is assigned to (or incremented) anywhere under `scope`.
fn reassigned(scope: Node, name: &str, text: &str) -> bool {
    all(scope).into_iter().any(|x| {
        let target = match x.kind() {
            "assignment_expression" | "augmented_assignment_expression" => {
                x.child_by_field_name("left")
            }
            "update_expression" => x.child_by_field_name("argument"),
            _ => None,
        };
        target.is_some_and(|t| {
            all(t)
                .into_iter()
                .any(|i| i.kind() == "identifier" && src(i, text) == name)
                && (t.kind() == "identifier"
                    || matches!(t.kind(), "object_pattern" | "array_pattern"))
        })
    })
}

/// `var` → `const`, or `let` if it's assigned again.
fn var_to_const(decl: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(scope) = decl.parent() else { return };
    let function_level = scope.kind() == "program"
        || (scope.kind() == "statement_block"
            && scope.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    "function_declaration"
                        | "function_expression"
                        | "arrow_function"
                        | "method_definition"
                        | "generator_function"
                        | "generator_function_declaration"
                )
            }));
    if !function_level {
        return;
    }
    let declarators: Vec<Node> = named(decl)
        .into_iter()
        .filter(|d| d.kind() == "variable_declarator")
        .collect();
    let mut names = Vec::new();
    for d in &declarators {
        let Some(n) = d.child_by_field_name("name") else {
            return;
        };
        names.extend(declared(n, text));
    }
    for name in &names {
        // Used before (`let` has no hoisting) or declared again.
        let early = all(scope).into_iter().any(|x| {
            (x.kind() == "identifier" && src(x, text) == *name && x.end_byte() <= decl.start_byte())
                || (x.kind() == "variable_declarator"
                    && x.parent().map(|p| p.id()) != Some(decl.id())
                    && x.child_by_field_name("name")
                        .is_some_and(|n| declared(n, text).contains(name)))
        });
        if early {
            return;
        }
    }
    let constant = declarators
        .iter()
        .all(|d| d.child_by_field_name("value").is_some())
        && !names.iter().any(|n| reassigned(scope, n, text));
    let word = if constant { "const" } else { "let" };
    let Some(kw) = decl.child(0) else { return };
    out.push(Intention {
        id: "var-to-let",
        title: format!("Convert 'var' to '{word}'"),
        edits: vec![(kw.byte_range(), word.into())],
        caret: None,
    });
}

/// `let x = 1;` ↔ `let x;\nx = 1;`.
fn split_join(decl: Node, text: &str, out: &mut Vec<Intention>) {
    if decl
        .parent()
        .is_some_and(|p| matches!(p.kind(), "for_statement" | "for_in_statement"))
    {
        return;
    }
    let ds: Vec<Node> = named(decl)
        .into_iter()
        .filter(|d| d.kind() == "variable_declarator")
        .collect();
    let [d] = ds.as_slice() else { return };
    let Some(name) = d
        .child_by_field_name("name")
        .filter(|n| n.kind() == "identifier")
    else {
        return;
    };
    let Some(kw) = decl.child(0) else { return };
    let kw = match src(kw, text) {
        "const" => "let",
        k => k,
    };
    let ty = d.child_by_field_name("type").map_or("", |t| src(t, text));
    let indent = indent_of(text, decl.start_byte());
    let name = src(name, text);
    if let Some(v) = d.child_by_field_name("value") {
        out.push(Intention {
            id: "split-assignment",
            title: "Split into declaration and assignment".into(),
            edits: vec![(
                decl.byte_range(),
                format!("{kw} {name}{ty};\n{indent}{name} = {};", src(v, text)),
            )],
            caret: None,
        });
        return;
    }
    let Some(next) = decl.next_named_sibling() else {
        return;
    };
    let Some(a) = next
        .named_child(0)
        .filter(|a| next.kind() == "expression_statement" && a.kind() == "assignment_expression")
    else {
        return;
    };
    let (Some(l), Some(r)) = (
        a.child_by_field_name("left"),
        a.child_by_field_name("right"),
    ) else {
        return;
    };
    if src(l, text) != name {
        return;
    }
    let kw = src(decl.child(0).expect("checked"), text);
    out.push(Intention {
        id: "join-assignment",
        title: "Join declaration and assignment".into(),
        edits: vec![(
            decl.start_byte()..next.end_byte(),
            format!("{kw} {name}{ty} = {};", src(r, text)),
        )],
        caret: None,
    });
}

/// `for (let i = 0; i < xs.length; i++) f(xs[i])` → `for (const x of xs) f(x)`.
fn indexed_for(f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(init), Some(cond), Some(inc), Some(body)) = (
        f.child_by_field_name("initializer"),
        f.child_by_field_name("condition"),
        f.child_by_field_name("increment"),
        f.child_by_field_name("body"),
    ) else {
        return;
    };
    if at >= body.start_byte() {
        return;
    }
    // `let i = 0`
    let ds = named(init);
    let [d] = ds.as_slice() else { return };
    let (Some(i), Some(zero)) = (
        d.child_by_field_name("name"),
        d.child_by_field_name("value"),
    ) else {
        return;
    };
    let i = src(i, text);
    if src(zero, text) != "0" {
        return;
    }
    // `i < xs.length`
    let cond = if cond.kind() == "expression_statement" {
        match cond.named_child(0) {
            Some(c) => c,
            None => return,
        }
    } else {
        cond
    };
    let (Some(l), Some(r)) = (
        cond.child_by_field_name("left"),
        cond.child_by_field_name("right"),
    ) else {
        return;
    };
    if op(cond, text) != "<" || src(l, text) != i || r.kind() != "member_expression" {
        return;
    }
    let (Some(xs), Some(len)) = (
        r.child_by_field_name("object"),
        r.child_by_field_name("property"),
    ) else {
        return;
    };
    if src(len, text) != "length" || !matches!(xs.kind(), "identifier" | "member_expression") {
        return;
    }
    let xs = src(xs, text);
    // `i++`, `++i`, `i += 1`
    let inc_ok = match inc.kind() {
        "update_expression" => {
            src(inc, text).replace(' ', "") == format!("{i}++")
                || src(inc, text).replace(' ', "") == format!("++{i}")
        }
        "augmented_assignment_expression" => src(inc, text).replace(' ', "") == format!("{i}+=1"),
        _ => false,
    };
    if !inc_ok {
        return;
    }
    // Every use of `i` reads `xs[i]`.
    let mut reads = Vec::new();
    for x in all(body) {
        if x.kind() != "identifier" || src(x, text) != i {
            continue;
        }
        let Some(s) = x.parent().filter(|s| {
            s.kind() == "subscript_expression"
                && s.child_by_field_name("index").map(|n| n.id()) == Some(x.id())
                && s.child_by_field_name("object").map(|o| src(o, text)) == Some(xs)
        }) else {
            return;
        };
        let written = s.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                "assignment_expression" | "augmented_assignment_expression"
            ) && p.child_by_field_name("left").map(|l| l.id()) == Some(s.id())
                || p.kind() == "update_expression"
        });
        if written {
            return;
        }
        reads.push(s.byte_range());
    }
    let base = xs.rsplit('.').next().unwrap_or(xs);
    let mut item = if let Some(s) = base.strip_suffix("ies") {
        format!("{s}y")
    } else if let Some(s) = base
        .strip_suffix('s')
        .filter(|s| !s.is_empty() && !s.ends_with('s'))
    {
        s.to_string()
    } else {
        "item".to_string()
    };
    let taken = |n: &str| {
        n == i
            || all(f)
                .into_iter()
                .any(|x| x.kind() == "identifier" && src(x, text) == n)
    };
    if taken(&item) {
        item = "item".into();
        let mut k = 1;
        while taken(&item) {
            item = format!("item{k}");
            k += 1;
        }
    }
    let mut edits = vec![(
        f.start_byte()..body.start_byte(),
        format!("for (const {item} of {xs}) "),
    )];
    edits.extend(reads.into_iter().map(|r| (r, item.clone())));
    edits.sort_by_key(|e| e.0.start);
    out.push(Intention {
        id: "indexed-for-to-for-of",
        title: "Replace with 'for…of'".into(),
        edits,
        caret: None,
    });
}

/// A statement list moved to `indent`, each line keeping its depth.
fn reindent(stmts: &[Node], text: &str, indent: &str) -> String {
    let mut out = String::new();
    for s in stmts {
        let own = indent_of(text, s.start_byte());
        for (k, line) in src(*s, text).lines().enumerate() {
            let rest = if k == 0 {
                line
            } else {
                line.strip_prefix(own).unwrap_or(line)
            };
            out.push_str(indent);
            out.push_str(rest);
            out.push('\n');
        }
    }
    out
}

/// A body's statements: a block's, or the one.
fn statements(body: Node) -> Vec<Node> {
    if body.kind() == "statement_block" {
        named(body)
    } else {
        vec![body]
    }
}

/// The cases of `x === 1 || x === 2` for subject `x`.
fn cases<'a>(cond: Node, text: &'a str, subject: &mut Option<&'a str>) -> Option<Vec<&'a str>> {
    let cond = if cond.kind() == "parenthesized_expression" {
        cond.named_child(0)?
    } else {
        cond
    };
    if cond.kind() != "binary_expression" {
        return None;
    }
    let (l, r) = (
        cond.child_by_field_name("left")?,
        cond.child_by_field_name("right")?,
    );
    match op(cond, text) {
        "||" => {
            let mut a = cases(l, text, subject)?;
            a.extend(cases(r, text, subject)?);
            Some(a)
        }
        "===" => {
            let constant = |n: Node| {
                matches!(
                    n.kind(),
                    "number" | "string" | "true" | "false" | "null" | "undefined"
                ) || (n.kind() == "member_expression" && !src(n, text).contains('('))
                    || (n.kind() == "unary_expression" && src(n, text).starts_with('-'))
            };
            let (s, v) = match *subject {
                Some(s) if src(l, text) == s => (l, r),
                Some(s) if src(r, text) == s => (r, l),
                Some(_) => return None,
                None if constant(r) => (l, r),
                None if constant(l) => (r, l),
                None => return None,
            };
            if s.kind() == "call_expression" || !constant(v) {
                return None;
            }
            *subject = Some(src(s, text));
            Some(vec![src(v, text)])
        }
        _ => None,
    }
}

/// Whether a statement list ends where a `case` must (no fallthrough).
fn ends(stmts: &[Node]) -> bool {
    stmts.last().is_some_and(|s| {
        matches!(
            s.kind(),
            "return_statement" | "throw_statement" | "break_statement" | "continue_statement"
        )
    })
}

/// Whether `n` holds a `break` that the switch would take (not one in a
/// nested loop, switch or function).
fn breaks(n: Node) -> bool {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.kind() == "break_statement" && x.named_child_count() == 0 {
            return true;
        }
        if x.id() != n.id()
            && matches!(
                x.kind(),
                "for_statement"
                    | "for_in_statement"
                    | "while_statement"
                    | "do_statement"
                    | "switch_statement"
                    | "function_declaration"
                    | "function_expression"
                    | "arrow_function"
                    | "method_definition"
            )
        {
            continue;
        }
        let mut c = x.walk();
        stack.extend(x.children(&mut c));
    }
    false
}

/// `if (x === 1) … else if (x === 2 || x === 3) … else …` → `switch (x)`.
fn if_to_switch(stmt: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    if stmt.parent().is_some_and(|p| p.kind() == "else_clause") {
        return;
    }
    let Some(c) = stmt.child_by_field_name("consequence") else {
        return;
    };
    if at >= c.start_byte() {
        return;
    }
    let mut subject = None;
    let mut branches: Vec<(Option<Vec<&str>>, Node)> = Vec::new();
    let mut x = stmt;
    loop {
        let (Some(cond), Some(body)) = (
            x.child_by_field_name("condition"),
            x.child_by_field_name("consequence"),
        ) else {
            return;
        };
        let Some(cs) = cases(cond, text, &mut subject) else {
            return;
        };
        branches.push((Some(cs), body));
        match x
            .child_by_field_name("alternative")
            .and_then(|e| e.named_child(0))
        {
            Some(n) if n.kind() == "if_statement" => x = n,
            Some(n) => {
                branches.push((None, n));
                break;
            }
            None => break,
        }
    }
    let Some(subject) = subject else { return };
    if branches.iter().filter(|b| b.0.is_some()).count() < 2 || branches.iter().any(|b| breaks(b.1))
    {
        return;
    }
    let indent = indent_of(text, stmt.start_byte());
    let u = unit(text);
    let (one, two) = (format!("{indent}{u}"), format!("{indent}{u}{u}"));
    let mut s = format!("switch ({subject}) {{\n");
    for (cs, body) in &branches {
        match cs {
            Some(cs) => {
                for c in cs {
                    s.push_str(&format!("{one}case {c}:\n"));
                }
            }
            None => s.push_str(&format!("{one}default:\n")),
        }
        let stmts = statements(*body);
        let scoped = stmts.iter().any(|s| {
            matches!(
                s.kind(),
                "lexical_declaration" | "class_declaration" | "function_declaration"
            )
        });
        if scoped {
            s.push_str(&format!("{two}{{\n"));
            s.push_str(&reindent(&stmts, text, &format!("{two}{u}")));
            if cs.is_some() && !ends(&stmts) {
                s.push_str(&format!("{two}{u}break;\n"));
            }
            s.push_str(&format!("{two}}}\n"));
        } else {
            s.push_str(&reindent(&stmts, text, &two));
            if cs.is_some() && !ends(&stmts) {
                s.push_str(&format!("{two}break;\n"));
            }
        }
    }
    s.push_str(&format!("{indent}}}"));
    out.push(Intention {
        id: "if-to-switch",
        title: "Replace 'if' with 'switch'".into(),
        edits: vec![(stmt.byte_range(), s)],
        caret: None,
    });
}

/// `switch (x) { case 1: … break; default: … }` → `if (x === 1) … else …`.
fn switch_to_if(stmt: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(value), Some(body)) = (
        stmt.child_by_field_name("value"),
        stmt.child_by_field_name("body"),
    ) else {
        return;
    };
    if at >= body.start_byte() {
        return;
    }
    let subject = value.named_child(0).unwrap_or(value);
    if subject.kind() == "call_expression" {
        return;
    }
    let subject = src(subject, text);
    // Groups of cases sharing statements.
    let mut groups: Vec<(Vec<&str>, Vec<Node>)> = Vec::new();
    let mut labels: Vec<&str> = Vec::new();
    let mut default: Option<Vec<Node>> = None;
    let clauses = named(body);
    for (k, c) in clauses.iter().enumerate() {
        let last = k + 1 == clauses.len();
        let mut w = c.walk();
        let mut stmts: Vec<Node> = c.children_by_field_name("body", &mut w).collect();
        if let [b] = stmts.as_slice()
            && b.kind() == "statement_block"
        {
            stmts = named(*b);
        }
        match c.kind() {
            "switch_case" => {
                let Some(v) = c.child_by_field_name("value") else {
                    return;
                };
                labels.push(src(v, text));
                if stmts.is_empty() {
                    if last {
                        return;
                    }
                    continue;
                }
            }
            "switch_default" => {
                if !last || !labels.is_empty() {
                    return;
                }
            }
            "comment" => continue,
            _ => return,
        }
        // The final `break` goes; any other, or falling through, can't.
        if stmts
            .last()
            .is_some_and(|s| s.kind() == "break_statement" && s.named_child_count() == 0)
        {
            stmts.pop();
        } else if !last && !ends(&stmts) {
            return;
        }
        if stmts.iter().any(|s| breaks(*s)) {
            return;
        }
        if c.kind() == "switch_default" {
            default = Some(stmts);
        } else {
            groups.push((std::mem::take(&mut labels), stmts));
        }
    }
    if groups.is_empty() {
        return;
    }
    let indent = indent_of(text, stmt.start_byte());
    let inner = format!("{indent}{}", unit(text));
    let mut s = String::new();
    for (k, (labels, stmts)) in groups.iter().enumerate() {
        let cond: Vec<String> = labels
            .iter()
            .map(|l| format!("{subject} === {l}"))
            .collect();
        if k > 0 {
            s.push_str(" else ");
        }
        s.push_str(&format!("if ({}) {{\n", cond.join(" || ")));
        s.push_str(&reindent(stmts, text, &inner));
        s.push_str(&format!("{indent}}}"));
    }
    if let Some(d) = default.filter(|d| !d.is_empty()) {
        s.push_str(" else {\n");
        s.push_str(&reindent(&d, text, &inner));
        s.push_str(&format!("{indent}}}"));
    }
    out.push(Intention {
        id: "switch-to-if",
        title: "Replace 'switch' with 'if'".into(),
        edits: vec![(stmt.byte_range(), s)],
        caret: None,
    });
}

/// `a && a.b && a.b.c` → `a?.b?.c`.
fn optional_chain(n: Node, text: &str, out: &mut Vec<Intention>) {
    let mut top = n;
    while let Some(p) = top.parent() {
        if p.kind() == "binary_expression" && op(p, text) == "&&" {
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
        if l.kind() == "binary_expression" && op(l, text) == "&&" {
            x = l;
        } else {
            operands.push(l);
            break;
        }
    }
    operands.reverse();
    let mut chain = src(operands[0], text).to_string();
    for w in operands.windows(2) {
        let (a, b) = (src(w[0], text), src(w[1], text));
        let Some(rest) = b.strip_prefix(a) else {
            return;
        };
        if !matches!(
            w[0].kind(),
            "identifier" | "member_expression" | "subscript_expression" | "this"
        ) {
            return;
        }
        let tail = if let Some(r) = rest.strip_prefix('.') {
            r.to_string()
        } else if rest.starts_with('[') || rest.starts_with('(') {
            rest.to_string()
        } else {
            return;
        };
        if tail.is_empty() {
            return;
        }
        chain.push_str("?.");
        chain.push_str(&tail);
    }
    out.push(Intention {
        id: "optional-chain",
        title: "Convert to optional chain expression".into(),
        edits: vec![(top.byte_range(), chain)],
        caret: None,
    });
}

/// `a != null ? a : b` (or `a == null ? b : a`) → `a ?? b`.
fn nullish(t: Node, text: &str, out: &mut Vec<Intention>) {
    let (Some(cond), Some(yes), Some(no)) = (
        t.child_by_field_name("condition"),
        t.child_by_field_name("consequence"),
        t.child_by_field_name("alternative"),
    ) else {
        return;
    };
    let cond = if cond.kind() == "parenthesized_expression" {
        match cond.named_child(0) {
            Some(c) => c,
            None => return,
        }
    } else {
        cond
    };
    // The tested value and whether the condition means "has a value".
    let null_test = |c: Node| -> Option<(&str, bool)> {
        let (l, r) = (
            c.child_by_field_name("left")?,
            c.child_by_field_name("right")?,
        );
        let nothing = |n: Node| matches!(n.kind(), "null" | "undefined");
        let v = if nothing(r) {
            l
        } else if nothing(l) {
            r
        } else {
            return None;
        };
        // Strict tests count only in pairs (both null and undefined).
        match op(c, text) {
            "!=" | "!==" => Some((src(v, text), true)),
            "==" | "===" => Some((src(v, text), false)),
            _ => None,
        }
    };
    let (value, present) = match op(cond, text) {
        "!=" | "==" => match null_test(cond) {
            Some(x) => x,
            None => return,
        },
        o @ ("&&" | "||") => {
            let (Some(l), Some(r)) = (
                cond.child_by_field_name("left"),
                cond.child_by_field_name("right"),
            ) else {
                return;
            };
            let (Some(a), Some(b)) = (null_test(l), null_test(r)) else {
                return;
            };
            let kinds: Vec<&str> = [l, r]
                .iter()
                .filter_map(|c| {
                    let (x, y) = (
                        c.child_by_field_name("left")?,
                        c.child_by_field_name("right")?,
                    );
                    Some(if matches!(x.kind(), "null" | "undefined") {
                        x.kind()
                    } else {
                        y.kind()
                    })
                })
                .collect();
            // `a !== null && a !== undefined`, `a === null || a === undefined`.
            let both = kinds.contains(&"null") && kinds.contains(&"undefined");
            if a.0 != b.0 || a.1 != b.1 || !both || (o == "&&") != a.1 {
                return;
            }
            a
        }
        _ => return,
    };
    let (same, other) = if present { (yes, no) } else { (no, yes) };
    if src(same, text) != value {
        return;
    }
    let o = src(other, text);
    let o = if other.kind() == "binary_expression" && matches!(op(other, text), "||" | "&&") {
        format!("({o})")
    } else {
        o.to_string()
    };
    out.push(Intention {
        id: "to-nullish",
        title: "Replace with '??'".into(),
        edits: vec![(t.byte_range(), format!("{value} ?? {o}"))],
        caret: None,
    });
}

/// One declaration's single declarator: (keyword, name, value).
fn single<'a>(decl: Node<'a>, text: &str) -> Option<(&'static str, Node<'a>, Node<'a>)> {
    if !matches!(decl.kind(), "lexical_declaration" | "variable_declaration") {
        return None;
    }
    let ds = named(decl);
    let [d] = ds.as_slice() else { return None };
    if d.kind() != "variable_declarator" || d.child_by_field_name("type").is_some() {
        return None;
    }
    let name = d
        .child_by_field_name("name")
        .filter(|n| n.kind() == "identifier")?;
    let value = d.child_by_field_name("value")?;
    let kw = match src(decl.child(0)?, text) {
        "const" => "const",
        "let" => "let",
        _ => "var",
    };
    Some((kw, name, value))
}

/// `const a = o.a; const c = o.b;` → `const { a, b: c } = o;`; and arrays'
/// `x[0]`, `x[1]`.
fn destructure(decl: Node, text: &str, out: &mut Vec<Intention>) {
    let Some((kw, _, value)) = single(decl, text) else {
        return;
    };
    let array = value.kind() == "subscript_expression";
    let object = |v: Node| -> Option<String> {
        let o = v.child_by_field_name("object")?;
        if !matches!(o.kind(), "identifier" | "member_expression" | "this")
            || src(v, text).contains("?.")
        {
            return None;
        }
        Some(src(o, text).to_string())
    };
    let part = |v: Node| -> Option<(String, String)> {
        match (array, v.kind()) {
            (false, "member_expression") => {
                let p = v.child_by_field_name("property")?;
                (p.kind() == "property_identifier").then_some(())?;
                Some((object(v)?, src(p, text).to_string()))
            }
            (true, "subscript_expression") => {
                let i = v.child_by_field_name("index")?;
                (i.kind() == "number").then_some(())?;
                Some((object(v)?, src(i, text).to_string()))
            }
            _ => None,
        }
    };
    let Some((obj, _)) = part(value) else { return };
    // The run of such declarations around this one.
    let fits = |d: Node| {
        single(d, text).is_some_and(|(k, n, v)| {
            k == kw && src(n, text) != obj && part(v).is_some_and(|(o, _)| o == obj)
        })
    };
    let mut first = decl;
    while let Some(p) = first.prev_named_sibling().filter(|p| fits(*p)) {
        first = p;
    }
    let mut run = vec![first];
    while let Some(n) = run
        .last()
        .and_then(|l| l.next_named_sibling())
        .filter(|n| fits(*n))
    {
        run.push(n);
    }
    let items: Vec<(String, String)> = run
        .iter()
        .map(|d| {
            let (_, n, v) = single(*d, text).expect("fits");
            (src(n, text).to_string(), part(v).expect("fits").1)
        })
        .collect();
    let pattern = if array {
        let mut slots: Vec<Option<&str>> = Vec::new();
        for (name, i) in &items {
            let Ok(i) = i.parse::<usize>() else { return };
            if i > 16 {
                return;
            }
            if slots.len() <= i {
                slots.resize(i + 1, None);
            }
            if slots[i].is_some() {
                return;
            }
            slots[i] = Some(name);
        }
        let s: Vec<&str> = slots.iter().map(|s| s.unwrap_or("")).collect();
        format!("[{}]", s.join(", "))
    } else {
        let s: Vec<String> = items
            .iter()
            .map(|(name, p)| {
                if name == p {
                    name.clone()
                } else {
                    format!("{p}: {name}")
                }
            })
            .collect();
        format!("{{ {} }}", s.join(", "))
    };
    let last = run.last().expect("one");
    out.push(Intention {
        id: if array {
            "array-destructuring"
        } else {
            "object-destructuring"
        },
        title: if array {
            "Introduce array destructuring".into()
        } else {
            "Introduce object destructuring".into()
        },
        edits: vec![(
            first.start_byte()..last.end_byte(),
            format!("{kw} {pattern} = {obj};"),
        )],
        caret: None,
    });
}

/// The module of `require("m")`.
fn required<'a>(call: Node, text: &'a str) -> Option<&'a str> {
    if call.kind() != "call_expression"
        || call.child_by_field_name("function").map(|f| src(f, text)) != Some("require")
    {
        return None;
    }
    let args = named(call.child_by_field_name("arguments")?);
    let [s] = args.as_slice() else { return None };
    (s.kind() == "string").then(|| src(*s, text))
}

/// `const x = require("m");` → `import x from "m";`, at the top level.
fn require_to_import(stmt: Node, text: &str, out: &mut Vec<Intention>) {
    if stmt.parent().is_none_or(|p| p.kind() != "program") {
        return;
    }
    let semi = if src(stmt, text).ends_with(';') {
        ";"
    } else {
        ""
    };
    let import = if stmt.kind() == "expression_statement" {
        match stmt.named_child(0).and_then(|c| required(c, text)) {
            Some(m) => format!("import {m}{semi}"),
            None => return,
        }
    } else {
        let ds = named(stmt);
        let [d] = ds.as_slice() else { return };
        let (Some(name), Some(value)) = (
            d.child_by_field_name("name"),
            d.child_by_field_name("value"),
        ) else {
            return;
        };
        if let Some(m) = required(value, text) {
            match name.kind() {
                "identifier" => format!("import {} from {m}{semi}", src(name, text)),
                "object_pattern" => {
                    let mut names = Vec::new();
                    for p in named(name) {
                        match p.kind() {
                            "shorthand_property_identifier_pattern" => {
                                names.push(src(p, text).to_string());
                            }
                            "pair_pattern" => {
                                let (Some(k), Some(v)) =
                                    (p.child_by_field_name("key"), p.child_by_field_name("value"))
                                else {
                                    return;
                                };
                                if v.kind() != "identifier" {
                                    return;
                                }
                                names.push(format!("{} as {}", src(k, text), src(v, text)));
                            }
                            _ => return,
                        }
                    }
                    format!("import {{ {} }} from {m}{semi}", names.join(", "))
                }
                _ => return,
            }
        } else if value.kind() == "member_expression"
            && name.kind() == "identifier"
            && let (Some(Some(m)), Some(p)) = (
                value
                    .child_by_field_name("object")
                    .map(|o| required(o, text)),
                value.child_by_field_name("property"),
            )
        {
            let (n, p) = (src(name, text), src(p, text));
            if n == p {
                format!("import {{ {n} }} from {m}{semi}")
            } else {
                format!("import {{ {p} as {n} }} from {m}{semi}")
            }
        } else {
            return;
        }
    };
    out.push(Intention {
        id: "require-to-import",
        title: "Convert require to import".into(),
        edits: vec![(stmt.byte_range(), import)],
        caret: None,
    });
}

/// `a="x"` ↔ `a={"x"}`.
fn jsx_attribute(a: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(v) = named(a).into_iter().nth(1) else {
        return;
    };
    match v.kind() {
        "string" => out.push(Intention {
            id: "jsx-wrap-braces",
            title: "Wrap attribute value in braces".into(),
            edits: vec![(v.byte_range(), format!("{{{}}}", src(v, text)))],
            caret: None,
        }),
        "jsx_expression" => {
            let inner = named(v);
            let [s] = inner.as_slice() else { return };
            let body = src(*s, text);
            // JSX attribute strings have no escapes.
            if s.kind() == "string" && !body.contains('\\') && !body.contains('\n') {
                out.push(Intention {
                    id: "jsx-remove-braces",
                    title: "Remove braces from attribute value".into(),
                    edits: vec![(v.byte_range(), body.to_string())],
                    caret: None,
                });
            }
        }
        _ => {}
    }
}

/// `<A />` → `<><A /></>`, from the element's opening tag (D-533).
fn wrap_in_fragment(e: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let head = if e.kind() == "jsx_element" {
        e.child_by_field_name("open_tag").unwrap_or(e)
    } else {
        e
    };
    if at > head.end_byte() {
        return;
    }
    let indent = indent_of(text, e.start_byte());
    let body = src(e, text);
    let wrapped = if body.contains('\n') {
        // Its lines one level in, between the fragment's.
        let u = unit(text);
        let inner: Vec<String> = body
            .lines()
            .enumerate()
            .map(|(i, l)| {
                if i == 0 {
                    format!("{indent}{u}{l}")
                } else {
                    format!("{u}{l}")
                }
            })
            .collect();
        format!("<>\n{}\n{indent}</>", inner.join("\n"))
    } else {
        format!("<>{body}</>")
    };
    out.push(Intention {
        id: "wrap-fragment",
        title: "Wrap in fragment".into(),
        edits: vec![(e.byte_range(), wrapped)],
        caret: None,
    });
}

/// One link of a promise chain: `then`, `catch` or `finally`, and its
/// callback.
struct Link<'a> {
    method: &'a str,
    callback: Node<'a>,
}

/// A promise chain's start and links (`p.then(a).catch(b)`), innermost
/// first; `None` if it isn't one this conversion takes.
fn chain<'a>(e: Node<'a>, text: &'a str) -> Option<(Node<'a>, Vec<Link<'a>>)> {
    let mut links = Vec::new();
    let mut x = e;
    loop {
        if x.kind() != "call_expression" {
            break;
        }
        let f = x.child_by_field_name("function")?;
        if f.kind() != "member_expression" {
            break;
        }
        let method = f.child_by_field_name("property").map(|p| src(p, text))?;
        if !matches!(method, "then" | "catch" | "finally") {
            break;
        }
        let args = named(x.child_by_field_name("arguments")?);
        // `then(ok, fail)` isn't taken.
        let [cb] = args.as_slice() else { return None };
        if !matches!(cb.kind(), "arrow_function" | "function_expression") {
            return None;
        }
        links.push(Link {
            method,
            callback: *cb,
        });
        x = f.child_by_field_name("object")?;
    }
    links.reverse();
    // `then`s, then at most one `catch`, then at most one `finally`.
    let rank = |m: &str| match m {
        "then" => 0,
        "catch" => 1,
        _ => 2,
    };
    let ordered = links.windows(2).all(|w| {
        let (a, b) = (rank(w[0].method), rank(w[1].method));
        a < b || (a == 0 && b == 0)
    });
    (!links.is_empty() && ordered).then_some((x, links))
}

/// A callback's parameter (its pattern, without a type) and body: its
/// statements before a last `return`, and that return's value.
struct Callback {
    param: Option<String>,
    lines: Vec<String>,
    value: Option<String>,
}

fn callback(cb: Node, text: &str) -> Option<Callback> {
    if cb.kind() == "function_expression" && uses_this(cb, text) {
        return None;
    }
    let param = match (
        cb.child_by_field_name("parameter"),
        cb.child_by_field_name("parameters"),
    ) {
        (Some(p), _) => Some(src(p, text).to_string()),
        (None, Some(ps)) => match named(ps).as_slice() {
            [] => None,
            [one] => {
                Some(src(one.child_by_field_name("pattern").unwrap_or(*one), text).to_string())
            }
            _ => return None,
        },
        _ => None,
    };
    let body = cb.child_by_field_name("body")?;
    if body.kind() != "statement_block" {
        let v = src(body, text);
        let v = v
            .strip_prefix('(')
            .and_then(|v| v.strip_suffix(')'))
            .filter(|_| body.kind() == "parenthesized_expression")
            .unwrap_or(v);
        return Some(Callback {
            param,
            lines: Vec::new(),
            value: Some(v.to_string()),
        });
    }
    let stmts: Vec<Node> = named(body)
        .into_iter()
        .filter(|s| s.kind() != "comment")
        .collect();
    // Only a last `return` (one elsewhere would leave the callback early).
    let (last_return, rest) = match stmts.split_last() {
        Some((last, rest)) if last.kind() == "return_statement" => (Some(*last), rest),
        _ => (None, stmts.as_slice()),
    };
    if rest
        .iter()
        .any(|s| s.kind() == "return_statement" || contains_kind(*s, &["return_statement"]))
    {
        return None;
    }
    let lines = rest
        .iter()
        .flat_map(|s| {
            let own = indent_of(text, s.start_byte());
            src(*s, text)
                .lines()
                .enumerate()
                .map(|(k, l)| {
                    if k == 0 {
                        l.to_string()
                    } else {
                        l.strip_prefix(own).unwrap_or(l).to_string()
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let value = last_return
        .and_then(|r| r.named_child(0))
        .map(|v| src(v, text).to_string());
    Some(Callback {
        param,
        lines,
        value,
    })
}

/// A function returning (or ending with) a promise chain → `async`, its
/// links awaited in turn (D-533, tsserver's "Convert to async function"):
/// `return p.then(x => f(x))` becomes `const x = await p; return f(x);`, a
/// `catch` and a `finally` a `try` around them. Offered from the function's
/// head, when every link's callback can be inlined.
fn to_async(f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let Some(body) = f
        .child_by_field_name("body")
        .filter(|b| b.kind() == "statement_block")
    else {
        return;
    };
    if at >= body.start_byte() || is_async(f) {
        return;
    }
    let stmts: Vec<Node> = named(body)
        .into_iter()
        .filter(|s| s.kind() != "comment")
        .collect();
    let Some(last) = stmts.last().copied() else {
        return;
    };
    let (returned, expr) = match last.kind() {
        "return_statement" => (true, last.named_child(0)),
        "expression_statement" => (false, last.named_child(0)),
        _ => return,
    };
    let Some((start, links)) = expr.and_then(|e| chain(e, text)) else {
        return;
    };
    let mut steps = Vec::new();
    for l in &links {
        let Some(cb) = callback(l.callback, text) else {
            return;
        };
        steps.push((l.method, cb));
    }
    // Names a later `then` gives its value mustn't repeat.
    let mut names: Vec<&str> = steps
        .iter()
        .filter_map(|(_, c)| c.param.as_deref())
        .collect();
    names.sort_unstable();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return;
    }
    let u = unit(text);
    let indent = indent_of(text, last.start_byte());
    let guarded = steps.iter().any(|(m, _)| *m != "then");
    let inner = if guarded {
        format!("{indent}{u}")
    } else {
        indent.to_string()
    };
    let mut body_lines: Vec<String> = Vec::new();
    // The value the next link awaits: the chain's start, then each
    // `then`'s result.
    let mut value = Some(src(start, text).to_string());
    let mut catch = None;
    let mut finally = None;
    for (method, cb) in steps {
        match method {
            "then" => {
                let Some(v) = value.take() else {
                    // The value a callback without `return` gives: none to name.
                    if cb.param.is_some() {
                        return;
                    }
                    body_lines.extend(cb.lines);
                    value = cb.value;
                    continue;
                };
                body_lines.push(match &cb.param {
                    Some(p) => format!("const {p} = await {v};"),
                    None => format!("await {v};"),
                });
                body_lines.extend(cb.lines);
                value = cb.value;
            }
            "catch" => catch = Some(cb),
            _ => finally = Some(cb),
        }
    }
    match (value, returned) {
        (Some(v), true) if guarded => body_lines.push(format!("return await {v};")),
        (Some(v), true) => body_lines.push(format!("return {v};")),
        (Some(v), false) => body_lines.push(format!("await {v};")),
        (None, _) => {}
    }
    let indented = |lines: &[String], at: &str| -> String {
        lines.iter().map(|l| format!("{at}{l}\n")).collect()
    };
    let new = if guarded {
        let mut s = format!("try {{\n{}", indented(&body_lines, &inner));
        if let Some(c) = catch {
            let mut lines = c.lines;
            if let Some(v) = c.value {
                lines.push(if returned {
                    format!("return {v};")
                } else {
                    format!("{v};")
                });
            }
            let p = c.param.map_or(String::new(), |p| format!(" ({p})"));
            s.push_str(&format!(
                "{indent}}} catch{p} {{\n{}",
                indented(&lines, &inner)
            ));
        }
        if let Some(fin) = finally {
            if fin.param.is_some() {
                return;
            }
            let mut lines = fin.lines;
            if let Some(v) = fin.value {
                lines.push(format!("{v};"));
            }
            s.push_str(&format!(
                "{indent}}} finally {{\n{}",
                indented(&lines, &inner)
            ));
        }
        s.push_str(&format!("{indent}}}"));
        s
    } else {
        let mut s = String::new();
        for (k, l) in body_lines.iter().enumerate() {
            if k > 0 {
                s.push('\n');
                s.push_str(indent);
            }
            s.push_str(l);
        }
        s
    };
    // `async` where the function starts (after `static` and the like in a
    // class, before its name).
    let at_async = match f.kind() {
        "method_definition" => f
            .child_by_field_name("name")
            .map_or(f.start_byte(), |n| n.start_byte()),
        _ => f.start_byte(),
    };
    let mut edits = vec![
        (at_async..at_async, "async ".to_string()),
        (last.byte_range(), new),
    ];
    edits.sort_by_key(|e| e.0.start);
    out.push(Intention {
        id: "to-async",
        title: "Convert to async function".into(),
        edits,
        caret: None,
    });
}
