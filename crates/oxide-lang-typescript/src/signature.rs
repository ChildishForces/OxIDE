//! Change Signature for JavaScript and TypeScript (⌘F6, D-912), WebStorm's:
//! a function's name, visibility (a class's method), return type, async,
//! and its parameters (name, type) renamed, reordered, added (with what
//! calls pass) and removed; every call found by the server rewritten to
//! match. And Introduce Parameter on top of it (D-912): an expression made
//! the function's new last parameter, the callers passing it.
//!
//! Functions: declarations, methods, and arrows and function expressions
//! given to a `const`/`let`/`var`. The platform finds the usages (the
//! server's references) and shows the dialog.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::{Language, Node, Parser, Tree};
use oxide_workbench::language::{
    SigParam, SigTarget, SignatureChange, SignatureConfig, SignatureContribution, SignatureInfo,
};

/// Which grammar: 0 TypeScript, 1 TSX, 2 JavaScript.
fn language(g: u8) -> Language {
    match g {
        0 => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        1 => tree_sitter_typescript::LANGUAGE_TSX.into(),
        _ => tree_sitter_javascript::LANGUAGE.into(),
    }
}

/// The grammar for a file, by its extension.
fn grammar_for(path: &Path) -> u8 {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "ts" | "mts" | "cts" => 0,
        "tsx" => 1,
        _ => 2,
    }
}

fn parse(g: u8, text: &str) -> Option<Tree> {
    let mut p: Parser = oxide_syntax::parser_for(&language(g));
    p.parse(text, None)
}

fn src<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

/// A function's parts: the node holding its parameters and return type
/// (the declaration, method, arrow or function expression), and its
/// name's node.
struct Func<'t> {
    func: Node<'t>,
    name: Node<'t>,
    /// The method's node (for visibility), if it's one.
    method: Option<Node<'t>>,
}

fn func_kinds(k: &str) -> bool {
    matches!(
        k,
        "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression"
            | "function"
    )
}

/// The function whose name is at byte `at`.
fn function_at<'t>(tree: &'t Tree, at: usize) -> Option<Func<'t>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        match n.kind() {
            "function_declaration" | "generator_function_declaration" | "method_definition" => {
                let name = n.child_by_field_name("name")?;
                let method = (n.kind() == "method_definition").then_some(n);
                return Some(Func {
                    func: n,
                    name,
                    method,
                });
            }
            "variable_declarator" => {
                let name = n.child_by_field_name("name")?;
                let value = n.child_by_field_name("value")?;
                if name.kind() == "identifier" && func_kinds(value.kind()) {
                    return Some(Func {
                        func: value,
                        name,
                        method: None,
                    });
                }
                return None;
            }
            _ => n = n.parent()?,
        }
    }
}

/// What the caret's on: a function (by its name's byte) or a call.
fn target_in(g: u8, text: &str, at: usize) -> Option<SigTarget> {
    let tree = parse(g, text)?;
    let here = tree.root_node().descendant_for_byte_range(at, at)?;
    // On a call's callee or in its arguments: the call.
    let mut n = Some(here);
    while let Some(x) = n {
        if func_kinds(x.kind()) || x.kind() == "variable_declarator" || x.kind() == "class_body" {
            break;
        }
        if matches!(x.kind(), "call_expression" | "new_expression") {
            let callee = x
                .child_by_field_name("function")
                .or_else(|| x.child_by_field_name("constructor"))?;
            let name = match callee.kind() {
                "member_expression" => callee.child_by_field_name("property")?,
                _ => callee,
            };
            return Some(SigTarget::Call(name.start_byte()));
        }
        n = x.parent();
    }
    // On a function, or inside one: the function (IntelliJ's).
    let f = function_at(&tree, at)?;
    Some(SigTarget::Function(f.name.start_byte()))
}

/// A parameter as written: its pattern, type and initializer.
struct Param {
    pattern: String,
    ty: String,
    init: Option<String>,
}

fn params_of(f: Node, text: &str) -> Vec<Param> {
    let list = match f.child_by_field_name("parameters") {
        Some(p) => p,
        // `x => …`: one parameter, no parentheses.
        None => {
            return f
                .child_by_field_name("parameter")
                .map(|p| Param {
                    pattern: src(p, text).to_string(),
                    ty: String::new(),
                    init: None,
                })
                .into_iter()
                .collect();
        }
    };
    let mut c = list.walk();
    list.named_children(&mut c)
        .filter(|p| p.kind() != "comment")
        .map(|p| {
            let field = |n: &str| p.child_by_field_name(n);
            let (pattern, ty, init) = match p.kind() {
                "required_parameter" | "optional_parameter" => {
                    let mut pat = field("pattern").map_or("", |x| src(x, text)).to_string();
                    if p.kind() == "optional_parameter" {
                        pat.push('?');
                    }
                    // A constructor's `public x`: the modifier stays with it.
                    let mut w = p.walk();
                    if let Some(m) = p
                        .children(&mut w)
                        .find(|c| c.kind() == "accessibility_modifier" || c.kind() == "readonly")
                    {
                        pat = format!("{} {pat}", src(m, text));
                    }
                    let ty = field("type")
                        .map(|t| src(t, text).trim_start_matches(':').trim().to_string())
                        .unwrap_or_default();
                    (pat, ty, field("value").map(|v| src(v, text).to_string()))
                }
                "assignment_pattern" => (
                    field("left").map_or("", |x| src(x, text)).to_string(),
                    String::new(),
                    field("right").map(|v| src(v, text).to_string()),
                ),
                _ => (src(p, text).to_string(), String::new(), None),
            };
            Param { pattern, ty, init }
        })
        .collect()
}

fn is_async(f: Node, text: &str) -> bool {
    let mut c = f.walk();

    f.children(&mut c).any(|x| src(x, text) == "async")
}

fn read_in(g: u8, text: &str, at: usize) -> Option<SignatureInfo> {
    let tree = parse(g, text)?;
    let f = function_at(&tree, at)?;
    let visibility = f
        .method
        .and_then(|m| {
            let mut c = m.walk();

            m.children(&mut c)
                .find(|x| x.kind() == "accessibility_modifier")
                .map(|x| src(x, text).to_string())
        })
        .unwrap_or_default();
    let ret = f
        .func
        .child_by_field_name("return_type")
        .map(|t| src(t, text).trim_start_matches(':').trim().to_string())
        .unwrap_or_default();
    let generics = f
        .func
        .child_by_field_name("type_parameters")
        .map(|t| src(t, text).to_string())
        .unwrap_or_default();
    Some(SignatureInfo {
        config: SignatureConfig {
            name: src(f.name, text).to_string(),
            visibility,
            ret,
            is_async: is_async(f.func, text),
            is_unsafe: false,
            params: params_of(f.func, text)
                .into_iter()
                .enumerate()
                .map(|(i, p)| SigParam {
                    origin: Some(i),
                    pattern: p.pattern,
                    ty: p.ty,
                    default: String::new(),
                })
                .collect(),
            imports: Vec::new(),
        },
        receiver: None,
        // TypeScript's methods have it; JavaScript has none to write.
        allows_visibility: f.method.is_some() && g != 2,
        implements: None,
        in_trait: false,
        cfg_params: Vec::new(),
        generics,
        where_clause: String::new(),
        allows_unsafe: false,
    })
}

fn identifier(s: &str) -> bool {
    let s = s.trim_end_matches('?');
    let mut c = s.chars();
    c.next()
        .is_some_and(|f| f.is_alphabetic() || f == '_' || f == '$')
        && c.all(|x| x.is_alphanumeric() || x == '_' || x == '$')
}

fn validate(c: &SignatureConfig) -> Option<String> {
    if !identifier(c.name.trim()) {
        return Some(format!("'{}' is not a valid name", c.name.trim()));
    }
    let mut seen = Vec::new();
    for p in &c.params {
        let pat = p.pattern.trim();
        if pat.is_empty() {
            return Some("A parameter has no name".into());
        }
        let simple = pat
            .rsplit(' ')
            .next()
            .unwrap_or(pat)
            .trim_start_matches("...");
        if identifier(simple) {
            if seen.contains(&simple) {
                return Some(format!("Duplicate parameter name '{simple}'"));
            }
            seen.push(simple);
        }
    }
    // A required parameter after an optional one.
    let mut optional = false;
    for p in &c.params {
        let opt = p.pattern.trim().ends_with('?');
        if optional && !opt && !p.pattern.trim().starts_with("...") {
            return Some(format!(
                "A required parameter cannot follow an optional parameter ('{}')",
                p.pattern.trim()
            ));
        }
        optional |= opt;
    }
    None
}

fn param_text(p: &SigParam, init: Option<&str>) -> String {
    let mut s = p.pattern.trim().to_string();
    if !p.ty.trim().is_empty() {
        s += &format!(": {}", p.ty.trim());
    }
    if let Some(i) = init {
        s += &format!(" = {i}");
    }
    s
}

fn signature(info: &SignatureInfo, c: &SignatureConfig) -> String {
    let mut s = String::new();
    if !c.visibility.trim().is_empty() {
        s += &format!("{} ", c.visibility.trim());
    }
    if c.is_async {
        s += "async ";
    }
    s += c.name.trim();
    s += &info.generics;
    let params: Vec<String> = c.params.iter().map(|p| param_text(p, None)).collect();
    s += &format!("({})", params.join(", "));
    if !c.ret.trim().is_empty() {
        s += &format!(": {}", c.ret.trim());
    }
    s
}

/// The call whose callee's name starts at `at`, if a call it is.
fn call_at<'t>(tree: &'t Tree, at: usize) -> Option<Node<'t>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    for _ in 0..3 {
        n = n.parent()?;
        if matches!(n.kind(), "call_expression" | "new_expression") {
            let callee = n
                .child_by_field_name("function")
                .or_else(|| n.child_by_field_name("constructor"))?;
            let name_end = match callee.kind() {
                "member_expression" => callee.child_by_field_name("property")?.start_byte(),
                _ => callee.start_byte(),
            };
            return (name_end == at).then_some(n);
        }
    }
    None
}

fn conflicts(ch: &SignatureChange) -> Vec<String> {
    let mut out = Vec::new();
    for (p, text, r) in &ch.usages {
        if (p, r.start) == (&ch.function.0, ch.function.2) {
            continue;
        }
        let Some(tree) = parse(grammar_for(p), text) else {
            continue;
        };
        let line = text[..r.start].matches('\n').count() + 1;
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Imports and exports name it without calling it.
        let named_only = tree
            .root_node()
            .descendant_for_byte_range(r.start, r.start)
            .and_then(|n| n.parent())
            .is_some_and(|p| {
                matches!(
                    p.kind(),
                    "import_specifier" | "export_specifier" | "import_clause" | "namespace_import"
                )
            });
        if named_only {
            continue;
        }
        match call_at(&tree, r.start) {
            None => {
                if args_change(ch) {
                    out.push(format!(
                        "{name}:{line}: '{}' is used here but not called; its arguments can't be changed",
                        ch.before.name
                    ));
                }
            }
            Some(call) => {
                let spread = call.child_by_field_name("arguments").is_some_and(|a| {
                    let mut c = a.walk();

                    a.named_children(&mut c)
                        .any(|x| x.kind() == "spread_element")
                });
                if spread && args_change(ch) {
                    out.push(format!(
                        "{name}:{line}: the call spreads its arguments; they can't be reordered"
                    ));
                }
            }
        }
    }
    out
}

/// Whether the parameters' order or number changes (calls rewritten).
fn args_change(ch: &SignatureChange) -> bool {
    ch.after.params.len() != ch.before.params.len()
        || ch
            .after
            .params
            .iter()
            .enumerate()
            .any(|(i, p)| p.origin != Some(i))
}

/// The new text of a call's arguments.
fn new_args(call: Node, text: &str, after: &SignatureConfig) -> Option<(Range<usize>, String)> {
    let args = call.child_by_field_name("arguments")?;
    let mut c = args.walk();
    let old: Vec<&str> = args
        .named_children(&mut c)
        .filter(|x| x.kind() != "comment")
        .map(|x| src(x, text))
        .collect();
    let mut new: Vec<String> = after
        .params
        .iter()
        .map(|p| match p.origin {
            Some(i) => old.get(i).map(|s| s.to_string()).unwrap_or_default(),
            None => p.default.trim().to_string(),
        })
        .collect();
    // Arguments passed past the parameters (to a rest one) stay.
    let n = after
        .params
        .iter()
        .filter_map(|p| p.origin)
        .max()
        .map_or(0, |m| m + 1);
    if after
        .params
        .iter()
        .any(|p| p.pattern.trim().starts_with("..."))
    {
        new.extend(
            old.iter()
                .skip(n.max(after.params.len()))
                .map(|s| s.to_string()),
        );
    }
    while new.last().is_some_and(|s| s.is_empty()) {
        new.pop();
    }
    let new: Vec<String> = new
        .into_iter()
        .map(|s| if s.is_empty() { "undefined".into() } else { s })
        .collect();
    Some((args.byte_range(), format!("({})", new.join(", "))))
}

/// The renamed parameters' uses in the function's body: (old, new) by
/// simple names.
fn renames(info: &SignatureConfig, after: &SignatureConfig) -> Vec<(String, String)> {
    let simple = |s: &str| {
        let s = s.trim().trim_end_matches('?');
        let s = s.rsplit(' ').next().unwrap_or(s).trim_start_matches("...");
        identifier(s).then(|| s.to_string())
    };
    after
        .params
        .iter()
        .filter_map(|p| {
            let before = &info.params.get(p.origin?)?.pattern;
            let (a, b) = (simple(before)?, simple(&p.pattern)?);
            (a != b).then_some((a, b))
        })
        .collect()
}

fn body_renames(f: Node, text: &str, renames: &[(String, String)]) -> Vec<(Range<usize>, String)> {
    let Some(body) = f.child_by_field_name("body") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![body];
    while let Some(n) = stack.pop() {
        if n.kind() == "identifier" || n.kind() == "shorthand_property_identifier" {
            if let Some((_, b)) = renames.iter().find(|(a, _)| a == src(n, text)) {
                let new = if n.kind() == "shorthand_property_identifier" {
                    format!("{}: {b}", src(n, text))
                } else {
                    b.clone()
                };
                out.push((n.byte_range(), new));
            }
            continue;
        }
        let mut c = n.walk();
        stack.extend(n.children(&mut c));
    }
    out
}

/// The declaration rewritten: the edits in its file.
fn declaration_edits(
    g: u8,
    text: &str,
    at: usize,
    before: &SignatureConfig,
    after: &SignatureConfig,
) -> Vec<(Range<usize>, String)> {
    let Some(tree) = parse(g, text) else {
        return Vec::new();
    };
    let Some(f) = function_at(&tree, at) else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    if after.name.trim() != before.name.trim() {
        edits.push((f.name.byte_range(), after.name.trim().to_string()));
    }
    let old = params_of(f.func, text);
    let params: Vec<String> = after
        .params
        .iter()
        .map(|p| {
            let init = p
                .origin
                .and_then(|i| old.get(i))
                .and_then(|o| o.init.as_deref());
            param_text(p, init)
        })
        .collect();
    let list = format!("({})", params.join(", "));
    match f.func.child_by_field_name("parameters") {
        Some(p) => edits.push((p.byte_range(), list)),
        None => {
            if let Some(p) = f.func.child_by_field_name("parameter") {
                edits.push((p.byte_range(), list));
            }
        }
    }
    let ret = after.ret.trim();
    match f.func.child_by_field_name("return_type") {
        Some(r) if ret.is_empty() => edits.push((r.byte_range(), String::new())),
        Some(r) => edits.push((r.byte_range(), format!(": {ret}"))),
        None if !ret.is_empty() => {
            let end = f
                .func
                .child_by_field_name("parameters")
                .or_else(|| f.func.child_by_field_name("parameter"))
                .map_or(f.name.end_byte(), |p| p.end_byte());
            edits.push((end..end, format!(": {ret}")));
        }
        None => {}
    }
    // async, where it's written: before `function`, the method's name or
    // the arrow's parameters.
    let was = is_async(f.func, text);
    if after.is_async != was {
        let mut c = f.func.walk();
        let kw = f.func.children(&mut c).find(|x| src(*x, text) == "async");
        match (after.is_async, kw) {
            (false, Some(k)) => {
                let end = text[k.end_byte()..]
                    .find(|c: char| !c.is_whitespace())
                    .map_or(k.end_byte(), |i| k.end_byte() + i);
                edits.push((k.start_byte()..end, String::new()));
            }
            (true, None) => {
                let at = match f.func.kind() {
                    "method_definition" => f.name.start_byte(),
                    _ => f.func.start_byte(),
                };
                edits.push((at..at, "async ".into()));
            }
            _ => {}
        }
    }
    // Visibility (a TypeScript method's).
    if let Some(m) = f.method
        && after.visibility.trim() != before.visibility.trim()
    {
        let mut c = m.walk();
        let modifier = m
            .children(&mut c)
            .find(|x| x.kind() == "accessibility_modifier");
        let v = after.visibility.trim();
        match modifier {
            Some(x) if v.is_empty() => {
                edits.push((x.start_byte()..x.end_byte() + 1, String::new()))
            }
            Some(x) => edits.push((x.byte_range(), v.to_string())),
            None if !v.is_empty() => edits.push((m.start_byte()..m.start_byte(), format!("{v} "))),
            None => {}
        }
    }
    edits.extend(body_renames(f.func, text, &renames(before, after)));
    edits
}

fn apply(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = text.to_string();
    let mut last = usize::MAX;
    for (r, s) in edits {
        if r.end > last {
            continue; // overlapping: the outer one wins
        }
        out.replace_range(r.clone(), &s);
        last = r.start;
    }
    out
}

/// A file's text and the edits to make in it.
type FileEdits = (String, Vec<(Range<usize>, String)>);

fn change(ch: &SignatureChange) -> Vec<(PathBuf, String)> {
    let mut edits: BTreeMap<PathBuf, FileEdits> = BTreeMap::new();
    let (fpath, ftext, fat) = &ch.function;
    let g = grammar_for(fpath);
    edits.insert(
        fpath.clone(),
        (
            ftext.clone(),
            declaration_edits(g, ftext, *fat, &ch.before, &ch.after),
        ),
    );
    let renamed = ch.after.name.trim() != ch.before.name.trim();
    let reorder = args_change(ch);
    for (p, text, r) in &ch.usages {
        if (p, r.start) == (fpath, *fat) {
            continue;
        }
        let entry = edits
            .entry(p.clone())
            .or_insert_with(|| (text.clone(), Vec::new()));
        if renamed {
            entry.1.push((r.clone(), ch.after.name.trim().to_string()));
        }
        if reorder
            && let Some(tree) = parse(grammar_for(p), text)
            && let Some(call) = call_at(&tree, r.start)
            && let Some(e) = new_args(call, text, &ch.after)
        {
            entry.1.push(e);
        }
    }
    edits
        .into_iter()
        .filter_map(|(p, (text, e))| {
            let new = apply(&text, e);
            (new != text || &p == fpath).then_some((p, new))
        })
        .collect()
}

fn target_ts(t: &str, at: usize) -> Option<SigTarget> {
    target_in(0, t, at)
}
fn target_tsx(t: &str, at: usize) -> Option<SigTarget> {
    target_in(1, t, at)
}
fn target_js(t: &str, at: usize) -> Option<SigTarget> {
    target_in(2, t, at)
}
fn read_ts(t: &str, at: usize) -> Option<SignatureInfo> {
    read_in(0, t, at)
}
fn read_tsx(t: &str, at: usize) -> Option<SignatureInfo> {
    read_in(1, t, at)
}
fn read_js(t: &str, at: usize) -> Option<SignatureInfo> {
    read_in(2, t, at)
}

/// Change Signature for each grammar's files.
pub fn contributions(
    ts: &[&'static str],
    tsx: &[&'static str],
    js: &[&'static str],
) -> Vec<SignatureContribution> {
    let make =
        |exts: &[&'static str],
         target: fn(&str, usize) -> Option<SigTarget>,
         read: fn(&str, usize) -> Option<SignatureInfo>| SignatureContribution {
            extensions: exts.to_vec(),
            target,
            read,
            validate,
            signature,
            conflicts,
            change,
            types: None,
            introduce: Some(introduce),
        };
    vec![
        make(ts, target_ts, read_ts),
        make(tsx, target_tsx, read_tsx),
        make(js, target_js, read_js),
    ]
}

/// Introduce Parameter (D-912): the expression selected (`sel`, bytes) in
/// a function made its new last parameter. The function's name's byte,
/// the parameter (named after the expression, passing it at every call),
/// and the edit replacing the expression with the name; `None` where the
/// selection isn't one expression inside a function.
pub fn introduce(
    path: &Path,
    text: &str,
    sel: Range<usize>,
) -> Option<(usize, SigParam, Range<usize>, String)> {
    let g = grammar_for(path);
    let tree = parse(g, text)?;
    let (s, e) = (sel.start, sel.end);
    if s >= e {
        return None;
    }
    let trimmed = text[s..e].trim();
    let s = s + text[s..e].find(trimmed)?;
    let e = s + trimmed.len();
    let mut n = tree.root_node().descendant_for_byte_range(s, e)?;
    while n.byte_range() != (s..e) {
        n = n.parent()?;
        if n.start_byte() < s || n.end_byte() > e {
            return None;
        }
    }
    if !n.kind().ends_with("expression")
        && !matches!(
            n.kind(),
            "string"
                | "number"
                | "template_string"
                | "identifier"
                | "array"
                | "object"
                | "true"
                | "false"
        )
    {
        return None;
    }
    // The function around it.
    let mut f = n.parent()?;
    let func = loop {
        if func_kinds(f.kind()) {
            break f;
        }
        f = f.parent()?;
    };
    let name_at = match func.kind() {
        "arrow_function" | "function_expression" | "function" => {
            let d = func
                .parent()
                .filter(|p| p.kind() == "variable_declarator")?;
            d.child_by_field_name("name")?.start_byte()
        }
        _ => func.child_by_field_name("name")?.start_byte(),
    };
    let expr = src(n, text);
    // A name from the expression: its last word, else `value`.
    let word: String = expr
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .find(|w| w.chars().next().is_some_and(|c| c.is_alphabetic()))
        .unwrap_or("value")
        .to_string();
    let mut name = if expr.starts_with(['"', '\'', '`']) || n.kind() == "number" {
        "value".to_string()
    } else {
        word
    };
    let taken: Vec<String> = params_of(func, text)
        .into_iter()
        .map(|p| p.pattern)
        .collect();
    let base = name.clone();
    let mut k = 1;
    while taken.iter().any(|t| t.trim_end_matches('?') == name) {
        k += 1;
        name = format!("{base}{k}");
    }
    Some((
        name_at,
        SigParam {
            origin: None,
            pattern: name.clone(),
            // A literal's type, in TypeScript (strict mode refuses an
            // implicit `any`).
            ty: match (g, n.kind()) {
                (2, _) => String::new(),
                (_, "number") => "number".into(),
                (_, "string" | "template_string") => "string".into(),
                (_, "true" | "false") => "boolean".into(),
                _ => String::new(),
            },
            default: expr.to_string(),
        },
        n.byte_range(),
        name,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change_one(
        path: &str,
        text: &str,
        at: &str,
        usages: &[&str],
        f: impl Fn(&mut SignatureConfig),
    ) -> String {
        let p = PathBuf::from(path);
        let at = text.find(at).unwrap();
        let info = read_in(grammar_for(&p), text, at).unwrap();
        let mut after = info.config.clone();
        f(&mut after);
        let usages = usages
            .iter()
            .map(|u| {
                let i = text.find(u).unwrap();
                (p.clone(), text.to_string(), i..i + info.config.name.len())
            })
            .collect();
        let ch = SignatureChange {
            function: (p.clone(), text.to_string(), at),
            impls: Vec::new(),
            usages,
            before: info.config,
            after,
            inactive: Vec::new(),
        };
        change(&ch).into_iter().next().unwrap().1
    }

    #[test]
    fn reads_typescript_functions() {
        let t = "class A {\n  private async load<T>(id: number, opt?: string, n = 2): Promise<T> { return id }\n}\n";
        let i = read_in(0, t, t.find("load").unwrap()).unwrap();
        assert_eq!(i.config.name, "load");
        assert_eq!(i.config.visibility, "private");
        assert!(i.config.is_async);
        assert_eq!(i.config.ret, "Promise<T>");
        assert_eq!(i.generics, "<T>");
        let ps: Vec<(&str, &str)> = i
            .config
            .params
            .iter()
            .map(|p| (p.pattern.as_str(), p.ty.as_str()))
            .collect();
        assert_eq!(ps, [("id", "number"), ("opt?", "string"), ("n", "")]);
        assert_eq!(
            signature(&i, &i.config),
            "private async load<T>(id: number, opt?: string, n): Promise<T>"
        );
        let t = "const add = (a, b) => a + b;\nadd(1, 2);\n";
        assert_eq!(
            target_in(2, t, t.find("add").unwrap()),
            Some(SigTarget::Function(6))
        );
        assert_eq!(
            target_in(2, t, t.rfind("add").unwrap()),
            Some(SigTarget::Call(29))
        );
        assert_eq!(
            target_in(2, t, t.find("a +").unwrap()),
            Some(SigTarget::Function(6))
        );
        assert_eq!(target_in(2, "1 + 2;\n", 0), None);
    }

    #[test]
    fn reorders_adds_removes_and_renames_through_calls() {
        let t = "function area(width: number, height: number): number {\n  return width * height;\n}\narea(3, 4);\nobj.area(5, 6);\n";
        let out = change_one("a.ts", t, "area", &["area(3", "area(5"], |c| {
            c.name = "size".into();
            c.params.swap(0, 1);
            c.params[1].pattern = "w".into();
            c.params.push(SigParam {
                origin: None,
                pattern: "scale".into(),
                ty: "number".into(),
                default: "1".into(),
            });
        });
        assert_eq!(
            out,
            "function size(height: number, w: number, scale: number): number {\n  return w * height;\n}\nsize(4, 3, 1);\nobj.size(6, 5, 1);\n"
        );
        // An import of it isn't a call to worry about.
        let t2 = "import { area } from \"./a\";\narea(1);\n";
        let ch = SignatureChange {
            function: (PathBuf::from("a.ts"), "function area(x) {}".into(), 9),
            impls: Vec::new(),
            usages: vec![(PathBuf::from("m.ts"), t2.into(), 9..13)],
            before: read_in(0, "function area(x) {}", 9).unwrap().config,
            after: SignatureConfig {
                name: "area".into(),
                ..Default::default()
            },
            inactive: Vec::new(),
        };
        assert!(conflicts(&ch).is_empty());
        // Removing the first: callers drop its argument; JavaScript keeps
        // initializers.
        let t = "function f(a, b = 2) { return b }\nf(1, 3);\nf(1);\n";
        let out = change_one("a.js", t, "f(a", &["f(1, 3", "f(1);"], |c| {
            c.params.remove(0);
        });
        assert_eq!(out, "function f(b = 2) { return b }\nf(3);\nf();\n");
        assert!(
            validate(&SignatureConfig {
                name: "x".into(),
                params: vec![
                    SigParam {
                        pattern: "a?".into(),
                        ..Default::default()
                    },
                    SigParam {
                        pattern: "b".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            })
            .is_some()
        );
    }

    #[test]
    fn introduces_a_parameter_from_an_expression() {
        let t = "function total(items) {\n  return items.length * config.rate;\n}\n";
        let s = t.find("config.rate").unwrap();
        let (at, p, r, name) = introduce(Path::new("a.js"), t, s..s + 11).unwrap();
        assert_eq!(at, t.find("total").unwrap());
        assert_eq!(
            (p.pattern.as_str(), p.default.as_str(), name.as_str()),
            ("rate", "config.rate", "rate")
        );
        assert_eq!(&t[r], "config.rate");
        assert!(
            introduce(Path::new("a.js"), t, s..s + 4).is_none(),
            "not a whole expression"
        );
        let t = "function f(a: number) {\n  return a * 1.2;\n}\n";
        let s = t.find("1.2").unwrap();
        let (_, p, _, _) = introduce(Path::new("a.ts"), t, s..s + 3).unwrap();
        assert_eq!((p.pattern.as_str(), p.ty.as_str()), ("value", "number"));
    }
}
