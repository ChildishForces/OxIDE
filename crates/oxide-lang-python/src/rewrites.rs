//! More of PyCharm's intentions for Python (D-518), beside those in
//! `intentions.rs`:
//! - **Convert function to lambda** and back: a `def` whose body is one
//!   `return` (no decorators, annotations or docstring); `f = lambda …: …`;
//! - **Convert to f-string** from `%` formatting (`%s`, `%r`, `%d`, `%.2f`,
//!   widths and flags; not `%(name)s`, `%c` or `*`);
//! - **Convert to double-quoted / single-quoted / triple-quoted string**;
//! - **Convert 'import module' to 'from module import'** and back: every
//!   `module.name` becomes `name`, or every imported name `module.name`,
//!   unless a name is bound elsewhere in the file;
//! - **Insert documentation string stub** (reStructuredText, PyCharm's
//!   default): `:param …:` for each parameter, `:return:` if it returns
//!   something;
//! - **Remove redundant parentheses** around a condition, a returned or
//!   assigned value, or doubled ones (not around several lines, `yield`, or
//!   a walrus that needs them);
//! - **Convert static method to function**: a top-level class's
//!   `@staticmethod` moves after the class, and `Class.m`, `self.m` and
//!   `cls.m` in the file call it directly;
//! - **Create function / class from usage**: a call to a name nothing in
//!   the file binds (nor a builtin, nor a `*` import) gets a stub before the
//!   top-level statement that calls it.

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::language::Intention;

use crate::intentions::{op, plain_string, src};

/// The intentions here, walking out from `here`.
pub fn find(root: Node, here: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let mut node = Some(here);
    let (mut string, mut parens, mut func, mut call) = (false, false, false, false);
    while let Some(n) = node {
        match n.kind() {
            "function_definition" if !func => {
                func = true;
                def_to_lambda(n, text, at, out);
                docstring(n, text, at, out);
                static_to_function(root, n, text, at, out);
                function_to_static(root, n, text, at, out);
            }
            "expression_statement" => lambda_to_def(n, text, at, out),
            "binary_operator" if op(n, text) == "%" => percent_to_fstring(n, text, out),
            "string" if !string => {
                string = true;
                quotes(n, text, out);
            }
            "parenthesized_expression" if !parens => {
                parens = true;
                redundant_parens(n, text, out);
            }
            "import_statement" => import_to_from(root, n, text, out),
            "import_from_statement" => from_to_import(root, n, text, out),
            "call" if !call => {
                call = true;
                create_from_usage(root, n, text, at, out);
            }
            _ => {}
        }
        node = n.parent();
    }
}

fn indent_of(text: &str, at: usize) -> &str {
    let s = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[s..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The file's indentation unit: its first indented line's, else four
/// spaces.
fn unit(text: &str) -> &str {
    text.lines()
        .map(|l| &l[..l.len() - l.trim_start_matches([' ', '\t']).len()])
        .find(|w| !w.is_empty())
        .unwrap_or("    ")
}

fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|k| k.kind() != "comment")
        .collect()
}

fn has_child(n: Node, kind: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|k| k.kind() == kind)
}

/// Every node under `n` (preorder).
fn all(n: Node) -> Vec<Node> {
    let mut out = Vec::new();
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        out.push(x);
        let mut c = x.walk();
        let kids: Vec<Node> = x.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

/// Whether an identifier is a reference (not an attribute's or a keyword
/// argument's name).
fn is_reference(id: Node) -> bool {
    let Some(p) = id.parent() else {
        return true;
    };
    let field = |f: &str| p.child_by_field_name(f).is_some_and(|x| x.id() == id.id());
    !((p.kind() == "attribute" && field("attribute"))
        || (p.kind() == "keyword_argument" && field("name")))
}

/// Whether an identifier binds its name (a definition, a parameter, an
/// assignment's target, an import).
fn binds(id: Node) -> bool {
    let mut x = id;
    while let Some(p) = x.parent() {
        let is = |f: &str| p.child_by_field_name(f).is_some_and(|y| y.id() == x.id());
        match p.kind() {
            "function_definition" | "class_definition" => return is("name"),
            "parameters"
            | "lambda_parameters"
            | "default_parameter"
            | "typed_parameter"
            | "typed_default_parameter"
            | "list_splat_pattern"
            | "dictionary_splat_pattern"
            | "global_statement"
            | "nonlocal_statement"
            | "aliased_import"
            | "import_statement"
            | "import_from_statement"
            | "as_pattern_target" => return true,
            "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                return is("left");
            }
            "with_item" | "as_pattern" => return is("alias"),
            "except_clause" => return true,
            // Targets nest: `a, b = …`, `(a, b) = …`, `[a] = …`.
            "pattern_list" | "tuple_pattern" | "list_pattern" | "dotted_name" => x = p,
            _ => return false,
        }
    }
    false
}

/// Whether anything in the file binds `name`, or a `*` import might.
fn bound(root: Node, name: &str, text: &str) -> bool {
    all(root).into_iter().any(|n| {
        n.kind() == "wildcard_import"
            || (n.kind() == "identifier" && src(n, text) == name && binds(n))
    })
}

/// `def f(a): return a + 1` → `f = lambda a: a + 1`.
fn def_to_lambda(f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(name), Some(params), Some(body)) = (
        f.child_by_field_name("name"),
        f.child_by_field_name("parameters"),
        f.child_by_field_name("body"),
    ) else {
        return;
    };
    if at >= body.start_byte()
        || f.child_by_field_name("return_type").is_some()
        || has_child(f, "async")
        || f.parent()
            .is_some_and(|p| p.kind() == "decorated_definition")
    {
        return;
    }
    let ps = named(params);
    if ps.iter().any(|p| {
        !matches!(
            p.kind(),
            "identifier"
                | "default_parameter"
                | "list_splat_pattern"
                | "dictionary_splat_pattern"
                | "keyword_separator"
                | "positional_separator"
        )
    }) {
        return;
    }
    let mut c = body.walk();
    let stmts: Vec<Node> = body.named_children(&mut c).collect();
    let [ret] = stmts.as_slice() else {
        return;
    };
    let Some(value) = (ret.kind() == "return_statement")
        .then(|| ret.named_child(0))
        .flatten()
    else {
        return;
    };
    let p = src(params, text);
    let p = p[1..p.len() - 1].trim();
    let head = if p.is_empty() {
        "lambda".to_string()
    } else {
        format!("lambda {p}")
    };
    out.push(Intention {
        id: "def-to-lambda",
        title: "Convert function to lambda".into(),
        edits: vec![(
            f.byte_range(),
            format!("{} = {head}: {}", src(name, text), src(value, text)),
        )],
        caret: None,
    });
}

/// `f = lambda a: a + 1` → `def f(a):\n    return a + 1`.
fn lambda_to_def(stmt: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let Some(a) = stmt.named_child(0).filter(|a| a.kind() == "assignment") else {
        return;
    };
    let (Some(name), Some(l)) = (
        a.child_by_field_name("left"),
        a.child_by_field_name("right"),
    ) else {
        return;
    };
    if name.kind() != "identifier"
        || l.kind() != "lambda"
        || a.child_by_field_name("type").is_some()
    {
        return;
    }
    let Some(body) = l.child_by_field_name("body") else {
        return;
    };
    if at >= body.start_byte() {
        return;
    }
    let params = l
        .child_by_field_name("parameters")
        .map_or("", |p| src(p, text));
    let indent = indent_of(text, stmt.start_byte());
    out.push(Intention {
        id: "lambda-to-def",
        title: "Convert lambda to function".into(),
        edits: vec![(
            stmt.byte_range(),
            format!(
                "def {}({params}):\n{indent}{}return {}",
                src(name, text),
                unit(text),
                src(body, text)
            ),
        )],
        caret: None,
    });
}

/// `"%s is %.2f" % (a, b)` → `f"{a} is {b:.2f}"`.
fn percent_to_fstring(n: Node, text: &str, out: &mut Vec<Intention>) {
    let (Some(l), Some(r)) = (
        n.child_by_field_name("left"),
        n.child_by_field_name("right"),
    ) else {
        return;
    };
    let Some((quote, fmt)) = plain_string(l, text) else {
        return;
    };
    let values: Vec<Node> = if r.kind() == "tuple" {
        named(r)
    } else if r.kind() == "parenthesized_expression" {
        named(r).into_iter().take(1).collect()
    } else {
        vec![r]
    };
    if values.iter().any(|v| {
        matches!(
            v.kind(),
            "list_splat" | "dictionary" | "dictionary_comprehension"
        )
    }) {
        return;
    }
    let mut values = values.into_iter();
    let mut body = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '%' => {
                if chars.peek() == Some(&'%') {
                    chars.next();
                    body.push('%');
                    continue;
                }
                let mut flags = String::new();
                while let Some(&f) = chars.peek().filter(|f| "-+ 0#".contains(**f)) {
                    flags.push(f);
                    chars.next();
                }
                let mut width = String::new();
                while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                    width.push(d);
                    chars.next();
                }
                let mut precision = String::new();
                if chars.peek() == Some(&'.') {
                    chars.next();
                    precision.push('.');
                    while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                        precision.push(d);
                        chars.next();
                    }
                }
                let Some(conv) = chars.next() else { return };
                let Some(v) = values.next() else { return };
                let Some(v) = crate::intentions::field(v, text, quote) else {
                    return;
                };
                let align = if flags.contains('-') { "<" } else { "" };
                let sign = flags.chars().find(|f| matches!(f, '+' | ' '));
                let sign = sign.map(String::from).unwrap_or_default();
                let alt = if flags.contains('#') { "#" } else { "" };
                let zero = if flags.contains('0') && align.is_empty() {
                    "0"
                } else {
                    ""
                };
                let spec = match conv {
                    's' | 'r' | 'a' => {
                        let bang = if conv == 's' {
                            String::new()
                        } else {
                            format!("!{conv}")
                        };
                        if !sign.is_empty() || !alt.is_empty() {
                            return;
                        }
                        let align = if align.is_empty() && !width.is_empty() {
                            ">"
                        } else {
                            align
                        };
                        let s = format!("{align}{width}{precision}");
                        if s.is_empty() {
                            bang
                        } else {
                            format!("{bang}:{s}")
                        }
                    }
                    'd' | 'i' | 'u' => {
                        if !precision.is_empty() {
                            return;
                        }
                        let s = format!("{align}{sign}{zero}{width}");
                        if s.is_empty() {
                            String::new()
                        } else {
                            format!(":{s}d")
                        }
                    }
                    'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'x' | 'X' | 'o' => {
                        format!(":{align}{sign}{alt}{zero}{width}{precision}{conv}")
                    }
                    _ => return,
                };
                body.push_str(&format!("{{{v}{spec}}}"));
            }
            '{' => body.push_str("{{"),
            '}' => body.push_str("}}"),
            _ => body.push(ch),
        }
    }
    if values.next().is_some() {
        return;
    }
    out.push(Intention {
        id: "to-fstring",
        title: "Convert to f-string".into(),
        edits: vec![(n.byte_range(), format!("f{quote}{body}{quote}"))],
        caret: None,
    });
}

/// Single ↔ double quotes, and triple quotes.
fn quotes(s: Node, text: &str, out: &mut Vec<Intention>) {
    let kids = {
        let mut c = s.walk();
        s.children(&mut c).collect::<Vec<_>>()
    };
    let (Some(start), Some(end)) = (
        kids.first().filter(|k| k.kind() == "string_start"),
        kids.last().filter(|k| k.kind() == "string_end"),
    ) else {
        return;
    };
    let open = src(*start, text);
    if open.ends_with("\"\"\"") || open.ends_with("'''") {
        return;
    }
    let Some(q) = open.chars().last() else { return };
    let prefix = &open[..open.len() - 1];
    let raw = prefix.contains(['r', 'R']);
    let content = &text[start.end_byte()..end.start_byte()];
    let other = if q == '"' { '\'' } else { '"' };
    let unescaped = if raw {
        content.to_string()
    } else {
        content.replace(&format!("\\{q}"), &q.to_string())
    };
    if !unescaped.contains(other) {
        let (id, title) = if other == '"' {
            ("to-double-quotes", "Convert to double-quoted string")
        } else {
            ("to-single-quotes", "Convert to single-quoted string")
        };
        out.push(Intention {
            id,
            title: title.into(),
            edits: vec![(s.byte_range(), format!("{prefix}{other}{unescaped}{other}"))],
            caret: None,
        });
    }
    if !unescaped.ends_with(q) && !(raw && content.ends_with('\\')) {
        let qqq: String = std::iter::repeat_n(q, 3).collect();
        out.push(Intention {
            id: "to-triple-quotes",
            title: "Convert to triple-quoted string".into(),
            edits: vec![(s.byte_range(), format!("{prefix}{qqq}{unescaped}{qqq}"))],
            caret: None,
        });
    }
}

/// `import os` with `os.path`, `os.sep` → `from os import path, sep`.
fn import_to_from(root: Node, imp: Node, text: &str, out: &mut Vec<Intention>) {
    let names = named(imp);
    let [m] = names.as_slice() else {
        return;
    };
    if m.kind() != "dotted_name" {
        return;
    }
    let module = src(*m, text);
    let first = module.split('.').next().unwrap_or(module);
    let mut uses: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for id in all(root) {
        if id.kind() != "identifier"
            || src(id, text) != first
            || !is_reference(id)
            || (id.start_byte() >= imp.start_byte() && id.end_byte() <= imp.end_byte())
        {
            continue;
        }
        // Up to the module's whole name: `a` of `a.b.c` for `import a.b`.
        let mut x = id;
        while src(x, text) != module {
            match x.parent() {
                Some(p)
                    if p.kind() == "attribute"
                        && p.child_by_field_name("object").map(|o| o.id()) == Some(x.id()) =>
                {
                    x = p;
                }
                _ => return,
            }
        }
        let Some(a) = x.parent().filter(|p| {
            p.kind() == "attribute"
                && p.child_by_field_name("object").map(|o| o.id()) == Some(x.id())
        }) else {
            return;
        };
        let Some(name) = a.child_by_field_name("attribute") else {
            return;
        };
        uses.push((a.byte_range(), src(name, text).to_string()));
    }
    if uses.is_empty() {
        return;
    }
    let mut names: Vec<&str> = Vec::new();
    for (_, n) in &uses {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    // A name already used means something else here.
    let used = all(root).into_iter().any(|id| {
        id.kind() == "identifier"
            && is_reference(id)
            && names.contains(&src(id, text))
            && id.parent().is_none_or(|p| {
                !(p.kind() == "attribute"
                    && p.child_by_field_name("object")
                        .is_some_and(|o| src(o, text) == module))
            })
    });
    if used {
        return;
    }
    let mut edits = vec![(
        imp.byte_range(),
        format!("from {module} import {}", names.join(", ")),
    )];
    edits.extend(uses);
    edits.sort_by_key(|e| e.0.start);
    out.push(Intention {
        id: "import-to-from",
        title: "Convert 'import module' to 'from module import'".into(),
        edits,
        caret: None,
    });
}

/// `from os import path, sep` → `import os`, with `os.path`, `os.sep`.
fn from_to_import(root: Node, imp: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(m) = imp.child_by_field_name("module_name") else {
        return;
    };
    if m.kind() != "dotted_name" || has_child(imp, "wildcard_import") {
        return;
    }
    let module = src(m, text);
    let mut c = imp.walk();
    let names: Vec<&str> = imp
        .children_by_field_name("name", &mut c)
        .map(|n| (n.kind() == "dotted_name" && n.named_child_count() == 1).then(|| src(n, text)))
        .collect::<Option<_>>()
        .unwrap_or_default();
    if names.is_empty() {
        return;
    }
    let mut edits = vec![(imp.byte_range(), format!("import {module}"))];
    for id in all(root) {
        if id.kind() != "identifier"
            || !names.contains(&src(id, text))
            || (id.start_byte() >= imp.start_byte() && id.end_byte() <= imp.end_byte())
            || !is_reference(id)
        {
            continue;
        }
        if binds(id) {
            return;
        }
        edits.push((id.byte_range(), format!("{module}.{}", src(id, text))));
    }
    edits.sort_by_key(|e| e.0.start);
    out.push(Intention {
        id: "from-to-import",
        title: "Convert 'from module import' to 'import module'".into(),
        edits,
        caret: None,
    });
}

/// Whether `n` returns a value (outside nested functions and classes).
fn returns_value(n: Node) -> bool {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.id() != n.id()
            && matches!(
                x.kind(),
                "function_definition" | "class_definition" | "lambda"
            )
        {
            continue;
        }
        if x.kind() == "return_statement" && x.named_child_count() > 0 {
            return true;
        }
        let mut c = x.walk();
        stack.extend(x.children(&mut c));
    }
    false
}

/// A docstring stub for a function without one.
fn docstring(f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(params), Some(body)) = (
        f.child_by_field_name("parameters"),
        f.child_by_field_name("body"),
    ) else {
        return;
    };
    let Some(first) = body.named_child(0) else {
        return;
    };
    if at >= body.start_byte() || first.start_position().row == f.start_position().row {
        return;
    }
    let documented = first.kind() == "expression_statement"
        && first.named_child(0).is_some_and(|s| s.kind() == "string");
    if documented {
        return;
    }
    let mut names = Vec::new();
    for (i, p) in named(params).into_iter().enumerate() {
        let id = match p.kind() {
            "identifier" => Some(p),
            "default_parameter" | "typed_default_parameter" => p.child_by_field_name("name"),
            "typed_parameter" | "list_splat_pattern" | "dictionary_splat_pattern" => {
                all(p).into_iter().find(|k| k.kind() == "identifier")
            }
            _ => None,
        };
        let Some(id) = id else { continue };
        let name = src(id, text);
        if i == 0 && matches!(name, "self" | "cls") {
            continue;
        }
        names.push(name);
    }
    let indent = indent_of(text, first.start_byte());
    let mut stub = format!("\"\"\"\n{indent}");
    let caret = stub.len();
    stub.push('\n');
    for n in names {
        stub.push_str(&format!("{indent}:param {n}: \n"));
    }
    if returns_value(body) {
        stub.push_str(&format!("{indent}:return: \n"));
    }
    stub.push_str(&format!("{indent}\"\"\"\n{indent}"));
    out.push(Intention {
        id: "docstring-stub",
        title: "Insert documentation string stub".into(),
        edits: vec![(first.start_byte()..first.start_byte(), stub)],
        caret: Some(first.start_byte() + caret),
    });
}

/// `if (x):` → `if x:`, `return (y)` → `return y`, `((z))` → `(z)`.
fn redundant_parens(p: Node, text: &str, out: &mut Vec<Intention>) {
    let Some(parent) = p.parent() else { return };
    let inner = named(p);
    let [inner] = inner.as_slice() else { return };
    let is = |f: &str| {
        parent
            .child_by_field_name(f)
            .is_some_and(|x| x.id() == p.id())
    };
    let fits = match parent.kind() {
        "if_statement" | "elif_clause" | "while_statement" => is("condition"),
        "assignment" | "augmented_assignment" => {
            is("right") && !matches!(inner.kind(), "named_expression" | "yield")
        }
        "return_statement" => inner.kind() != "named_expression",
        "parenthesized_expression" => true,
        _ => false,
    };
    let body = src(*inner, text);
    if !fits || body.contains('\n') || matches!(inner.kind(), "yield" | "list_splat") {
        return;
    }
    let before = text[..p.start_byte()].chars().last();
    let space = if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        " "
    } else {
        ""
    };
    out.push(Intention {
        id: "remove-parens",
        title: "Remove redundant parentheses".into(),
        edits: vec![(p.byte_range(), format!("{space}{body}"))],
        caret: None,
    });
}

/// A top-level class's `@staticmethod` → a function after the class.
fn static_to_function(root: Node, f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(name), Some(body)) = (f.child_by_field_name("name"), f.child_by_field_name("body"))
    else {
        return;
    };
    if at >= body.start_byte() {
        return;
    }
    let Some(dec) = f.parent().filter(|p| p.kind() == "decorated_definition") else {
        return;
    };
    let decorators: Vec<Node> = named(dec)
        .into_iter()
        .filter(|d| d.kind() == "decorator")
        .collect();
    let [d] = decorators.as_slice() else { return };
    if src(*d, text).trim() != "@staticmethod" {
        return;
    }
    let Some(class) = dec
        .parent()
        .filter(|b| b.kind() == "block")
        .and_then(|b| b.parent())
        .filter(|c| c.kind() == "class_definition")
    else {
        return;
    };
    let outer = class
        .parent()
        .filter(|p| p.kind() == "decorated_definition")
        .unwrap_or(class);
    if outer.parent().is_none_or(|p| p.kind() != "module") {
        return;
    }
    let (Some(cname), Some(cbody)) = (
        class.child_by_field_name("name"),
        class.child_by_field_name("body"),
    ) else {
        return;
    };
    let (method, cname) = (src(name, text), src(cname, text));
    // A module-level name of the method's already.
    let taken = named(root).into_iter().any(|s| {
        let s = if s.kind() == "decorated_definition" {
            s.child_by_field_name("definition").unwrap_or(s)
        } else {
            s
        };
        match s.kind() {
            "function_definition" | "class_definition" => {
                s.child_by_field_name("name").map(|n| src(n, text)) == Some(method)
            }
            "expression_statement" => s
                .named_child(0)
                .filter(|a| a.kind() == "assignment")
                .and_then(|a| a.child_by_field_name("left"))
                .is_some_and(|l| src(l, text) == method),
            _ => false,
        }
    });
    if taken {
        return;
    }
    // Calls through the class (anywhere), or `self.`/`cls.` (in it).
    let uses: Vec<std::ops::Range<usize>> = all(root)
        .into_iter()
        .filter(|a| {
            a.kind() == "attribute"
                && a.child_by_field_name("attribute").map(|x| src(x, text)) == Some(method)
                && a.child_by_field_name("object").is_some_and(|o| {
                    let o = src(o, text);
                    o == cname
                        || (matches!(o, "self" | "cls")
                            && a.start_byte() >= cbody.start_byte()
                            && a.end_byte() <= cbody.end_byte())
                })
        })
        .map(|a| a.byte_range())
        .collect();
    // The function's text, with its own uses, dedented.
    let fr = f.byte_range();
    let mut ftext = text[fr.clone()].to_string();
    for u in uses
        .iter()
        .rev()
        .filter(|u| u.start >= fr.start && u.end <= fr.end)
    {
        ftext.replace_range(u.start - fr.start..u.end - fr.start, method);
    }
    let indent = indent_of(text, f.start_byte());
    let moved: Vec<&str> = ftext
        .lines()
        .map(|l| l.strip_prefix(indent).unwrap_or(l))
        .collect();
    // The decorated method's whole lines.
    let start = text[..dec.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    let mut end = text[dec.end_byte()..]
        .find('\n')
        .map_or(text.len(), |i| dec.end_byte() + i + 1);
    let mut start = start;
    let blank = |l: &str| l.trim().is_empty();
    if dec.prev_named_sibling().is_none() {
        // The first member: the blank lines after it go too.
        while let Some(l) = text[end..]
            .split_inclusive('\n')
            .next()
            .filter(|l| blank(l))
        {
            end += l.len();
        }
    } else {
        // Else those before it.
        while let Some(l) = text[..start].strip_suffix('\n').and_then(|t| {
            let s = t.rfind('\n').map_or(0, |i| i + 1);
            blank(&t[s..]).then_some(s)
        }) {
            start = l;
        }
    }
    let moved = format!("\n\n\n{}", moved.join("\n"));
    let mut edits = if outer.end_byte() == dec.end_byte() {
        // The class's last member: the class now ends at the one before.
        let Some(prev) = dec.prev_named_sibling() else {
            return;
        };
        vec![(prev.end_byte()..dec.end_byte(), moved)]
    } else {
        vec![
            (start..end, String::new()),
            (outer.end_byte()..outer.end_byte(), moved),
        ]
    };
    edits.extend(
        uses.into_iter()
            .filter(|u| u.start < fr.start || u.end > fr.end)
            .map(|u| (u, method.to_string())),
    );
    edits.sort_by_key(|e| e.0.start);
    out.push(Intention {
        id: "static-to-function",
        title: "Convert static method to function".into(),
        edits,
        caret: None,
    });
}

/// Python's builtins: names a file uses without binding them.
const BUILTINS: &[&str] = &[
    "abs",
    "aiter",
    "all",
    "anext",
    "any",
    "ascii",
    "bin",
    "bool",
    "breakpoint",
    "bytearray",
    "bytes",
    "callable",
    "chr",
    "classmethod",
    "compile",
    "complex",
    "delattr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "locals",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "vars",
    "zip",
    "__import__",
    "exit",
    "quit",
];

/// `foo(a, k=1)` with nothing binding `foo` → `def foo(a, k):\n    pass`.
fn create_from_usage(root: Node, call: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(f), Some(args)) = (
        call.child_by_field_name("function"),
        call.child_by_field_name("arguments"),
    ) else {
        return;
    };
    if f.kind() != "identifier" || at < f.start_byte() || at > f.end_byte() {
        return;
    }
    let name = src(f, text);
    let builtin = BUILTINS.contains(&name)
        || name.ends_with("Error")
        || name.ends_with("Exception")
        || name.ends_with("Warning");
    if builtin || bound(root, name, text) {
        return;
    }
    let mut top = call;
    while let Some(p) = top.parent() {
        if p.kind() == "module" {
            break;
        }
        top = p;
    }
    if top.id() == call.id() {
        return;
    }
    let mut params: Vec<String> = Vec::new();
    for a in named(args) {
        let p = match a.kind() {
            "identifier" => src(a, text).to_string(),
            "keyword_argument" => a
                .child_by_field_name("name")
                .map_or("param".into(), |n| src(n, text).to_string()),
            "list_splat" => "*args".into(),
            "dictionary_splat" => "**kwargs".into(),
            _ => "param".into(),
        };
        let mut p2 = p.clone();
        let mut k = 1;
        while params.contains(&p2) {
            p2 = format!("{p}{k}");
            k += 1;
        }
        params.push(p2);
    }
    let u = unit(text);
    let class = name.starts_with(|c: char| c.is_uppercase());
    let (stub, caret, title) = if class {
        let ps: String = params.iter().map(|p| format!(", {p}")).collect();
        let s = format!("class {name}:\n{u}def __init__(self{ps}):\n{u}{u}");
        let c = s.len();
        (
            format!("{s}pass\n\n\n"),
            c,
            format!("Create class '{name}'"),
        )
    } else {
        let s = format!("def {name}({}):\n{u}", params.join(", "));
        let c = s.len();
        (
            format!("{s}pass\n\n\n"),
            c,
            format!("Create function '{name}'"),
        )
    };
    let at = top.start_byte();
    out.push(Intention {
        id: if class {
            "create-class"
        } else {
            "create-function"
        },
        title,
        edits: vec![(at..at, stub)],
        caret: Some(at + caret),
    });
}

/// A module-level function → a `@staticmethod` of a top-level class in the
/// file (D-533, the reverse of [`static_to_function`]): one choice a class.
/// Calls of it in the file become `Class.f(…)`.
fn function_to_static(root: Node, f: Node, text: &str, at: usize, out: &mut Vec<Intention>) {
    let (Some(name), Some(body)) = (f.child_by_field_name("name"), f.child_by_field_name("body"))
    else {
        return;
    };
    let outer = f
        .parent()
        .filter(|p| p.kind() == "decorated_definition")
        .unwrap_or(f);
    if at >= body.start_byte()
        || outer.id() != f.id()
        || f.parent().is_none_or(|p| p.kind() != "module")
    {
        return;
    }
    let fname = src(name, text);
    // The function's whole lines, and the blank lines after it.
    let start = text[..f.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    let mut end = text[f.end_byte()..]
        .find('\n')
        .map_or(text.len(), |i| f.end_byte() + i + 1);
    while let Some(l) = text[end..]
        .split_inclusive('\n')
        .next()
        .filter(|l| l.trim().is_empty())
    {
        end += l.len();
    }
    // Calls of it elsewhere in the file (its own recursion too).
    let calls: Vec<std::ops::Range<usize>> = all(root)
        .into_iter()
        .filter(|c| {
            c.kind() == "call"
                && c.child_by_field_name("function")
                    .is_some_and(|g| g.kind() == "identifier" && src(g, text) == fname)
        })
        .filter_map(|c| c.child_by_field_name("function").map(|g| g.byte_range()))
        .collect();
    let u = unit(text);
    for class in named(root) {
        let c = if class.kind() == "decorated_definition" {
            class.child_by_field_name("definition").unwrap_or(class)
        } else {
            class
        };
        if c.kind() != "class_definition" {
            continue;
        }
        let (Some(cname), Some(cbody)) =
            (c.child_by_field_name("name"), c.child_by_field_name("body"))
        else {
            continue;
        };
        let cname = src(cname, text);
        // The method: the function a level in, its calls qualified.
        let fr = f.byte_range();
        let mut ftext = text[fr.clone()].to_string();
        for r in calls
            .iter()
            .rev()
            .filter(|r| r.start >= fr.start && r.end <= fr.end)
        {
            ftext.replace_range(
                r.start - fr.start..r.end - fr.start,
                &format!("{cname}.{fname}"),
            );
        }
        let method: Vec<String> = ftext
            .lines()
            .map(|l| {
                if l.trim().is_empty() {
                    String::new()
                } else {
                    format!("{u}{l}")
                }
            })
            .collect();
        let insert = cbody.end_byte();
        let mut edits = vec![
            (start..end, String::new()),
            (
                insert..insert,
                format!("\n\n{u}@staticmethod\n{}", method.join("\n")),
            ),
        ];
        edits.extend(
            calls
                .iter()
                .filter(|r| r.start < fr.start || r.end > fr.end)
                .map(|r| (r.clone(), format!("{cname}.{fname}"))),
        );
        edits.sort_by_key(|e| e.0.start);
        // The class before or after the function: the edits mustn't overlap.
        let overlaps = edits.windows(2).any(|w| w[0].0.end > w[1].0.start);
        if overlaps {
            continue;
        }
        out.push(Intention {
            id: "function-to-static",
            title: format!("Move to class '{cname}' as static method"),
            edits,
            caret: None,
        });
    }
}
