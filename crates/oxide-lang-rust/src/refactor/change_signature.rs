//! Change Signature for Rust (D-610), RustRover's: a port of intellij-rust's
//! `ide/refactoring/changeSignature/` (`impl.kt`, `RsChangeSignatureHandler`,
//! `RsChangeSignatureDialog`, `RsChangeSignatureProcessor`; MIT, see
//! `LICENSE-intellij-rust` beside this file). Modified for OxIDE: the syntax
//! trees are tree-sitter's and the edits are made to text, a step at a time
//! from the end of each file backwards (each step reading the file again),
//! where the plugin edited its PSI; usages and implementations come from the
//! language server; a renamed parameter's uses are found in the body by its
//! scopes (shadowing respected) rather than the plugin's resolve; imports for
//! default values resolve names in the function's module; `async` and
//! `unsafe` go before `extern` (the plugin wrote `extern "C" unsafe fn`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::{Node, Parser, Tree};
use oxide_workbench::language::{
    SigParam, SigTarget, SignatureChange, SignatureConfig, SignatureInfo,
};

fn parse(text: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

fn txt<'a>(text: &'a str, n: Node) -> &'a str {
    &text[n.byte_range()]
}

fn is_fn(n: &Node) -> bool {
    matches!(n.kind(), "function_item" | "function_signature_item")
}

/// The function whose name is at (or around) byte `at`.
fn function_at<'t>(tree: &'t Tree, at: usize) -> Option<Node<'t>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        if is_fn(&n) {
            let name = n.child_by_field_name("name")?;
            return (name.start_byte() <= at && at <= name.end_byte()).then_some(n);
        }
        n = n.parent()?;
    }
}

/// A call's callee's name: `f`, `x.f`, `T::f`, `f::<T>`.
fn callee_name(call: Node) -> Option<Node> {
    let mut f = call.child_by_field_name("function")?;
    loop {
        match f.kind() {
            "identifier" => return Some(f),
            "scoped_identifier" => return f.child_by_field_name("name"),
            "field_expression" => return f.child_by_field_name("field"),
            "generic_function" => f = f.child_by_field_name("function")?,
            _ => return None,
        }
    }
}

// ── Where the caret is (`RsChangeSignatureHandler.findTargetMember`) ──────

/// The function the caret's on (anywhere in its signature or attributes),
/// or the innermost call it's in; not inside a body otherwise.
pub fn target(text: &str, at: usize) -> Option<SigTarget> {
    let tree = parse(text)?;
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        match n.kind() {
            "call_expression" => return callee_name(n).map(|c| SigTarget::Call(c.start_byte())),
            k if is_fn(&n) => {
                let _ = k;
                return n
                    .child_by_field_name("name")
                    .map(|x| SigTarget::Function(x.start_byte()));
            }
            // An attribute or comment over a function is the function's.
            "attribute_item" | "line_comment" | "block_comment" => {
                let mut s = n.next_named_sibling();
                while let Some(x) = s {
                    if is_fn(&x) {
                        return x
                            .child_by_field_name("name")
                            .map(|x| SigTarget::Function(x.start_byte()));
                    }
                    if !matches!(
                        x.kind(),
                        "attribute_item" | "line_comment" | "block_comment"
                    ) {
                        break;
                    }
                    s = x.next_named_sibling();
                }
            }
            "block" => return None,
            _ => {}
        }
        n = n.parent()?;
    }
}

// ── What the dialog starts with (`RsChangeFunctionSignatureConfig.create`) ─

/// A function's parts: (receiver, value parameters) of its parameter list.
fn params_of<'t>(f: Node<'t>) -> (Option<Node<'t>>, Vec<Node<'t>>) {
    let Some(ps) = f.child_by_field_name("parameters") else {
        return (None, Vec::new());
    };
    let mut c = ps.walk();
    let mut receiver = None;
    let mut list = Vec::new();
    for p in ps.named_children(&mut c) {
        match p.kind() {
            "self_parameter" => receiver = Some(p),
            "parameter" | "variadic_parameter" => list.push(p),
            _ => {}
        }
    }
    (receiver, list)
}

/// The token of `kind` among a function's modifiers.
fn modifier<'t>(f: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut c = f.walk();
    let mods = f
        .children(&mut c)
        .find(|n| n.kind() == "function_modifiers")?;
    let mut c = mods.walk();
    mods.children(&mut c).find(|n| n.kind() == kind)
}

fn visibility<'t>(f: Node<'t>) -> Option<Node<'t>> {
    let mut c = f.walk();
    f.children(&mut c)
        .find(|n| n.kind() == "visibility_modifier")
}

/// The `fn` keyword.
fn fn_keyword<'t>(f: Node<'t>) -> Option<Node<'t>> {
    let mut c = f.walk();
    f.children(&mut c).find(|n| n.kind() == "fn")
}

/// The function whose name is at byte `at`, as the dialog starts.
pub fn read(text: &str, at: usize) -> Option<SignatureInfo> {
    let tree = parse(text)?;
    let f = function_at(&tree, at)?;
    let name = txt(text, f.child_by_field_name("name")?).to_string();
    let (receiver, list) = params_of(f);
    let params = list
        .iter()
        .enumerate()
        .map(|(i, p)| SigParam {
            origin: Some(i),
            pattern: p
                .child_by_field_name("pattern")
                .map_or_else(|| "_".to_string(), |x| txt(text, x).to_string()),
            ty: p
                .child_by_field_name("type")
                .map_or_else(String::new, |x| txt(text, x).to_string()),
            default: String::new(),
        })
        .collect();
    // Attributes before parameters that say `cfg`.
    let mut cfg_params = Vec::new();
    if let Some(ps) = f.child_by_field_name("parameters") {
        let mut c = ps.walk();
        for a in ps.named_children(&mut c) {
            if a.kind() == "attribute_item" && txt(text, a).contains("cfg") {
                cfg_params.push(a.byte_range());
            }
        }
    }
    // Its owner: a trait, a trait's impl, or neither.
    let owner = f.parent().and_then(|l| l.parent());
    let (in_trait, implements) = match owner {
        Some(o) if o.kind() == "trait_item" => (true, None),
        Some(o) if o.kind() == "impl_item" => (
            false,
            o.child_by_field_name("trait").map(|t| {
                let t = txt(text, t);
                t.rsplit("::").next().unwrap_or(t).to_string()
            }),
        ),
        _ => (false, None),
    };
    let allows_visibility = !in_trait && implements.is_none();
    // The preview's generics: type parameters only, and their where
    // predicates (`RsFunctionSignatureConfig`).
    let mut type_params: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    if let Some(tp) = f.child_by_field_name("type_parameters") {
        let mut c = tp.walk();
        for p in tp.named_children(&mut c) {
            match p.kind() {
                "type_identifier" => {
                    names.push(txt(text, p).to_string());
                    type_params.push(txt(text, p).to_string());
                }
                "constrained_type_parameter" | "optional_type_parameter" | "type_parameter" => {
                    let n = p
                        .child_by_field_name("left")
                        .or_else(|| p.child_by_field_name("name"))
                        .or_else(|| p.named_child(0));
                    if let Some(n) = n {
                        names.push(txt(text, n).to_string());
                    }
                    type_params.push(txt(text, p).to_string());
                }
                _ => {}
            }
        }
    }
    let generics = if type_params.is_empty() {
        String::new()
    } else {
        format!("<{}>", type_params.join(", "))
    };
    let mut preds = Vec::new();
    let mut c = f.walk();
    if let Some(w) = f.children(&mut c).find(|n| n.kind() == "where_clause") {
        let mut c = w.walk();
        for p in w.named_children(&mut c) {
            if p.kind() == "where_predicate"
                && let Some(left) = p.child_by_field_name("left")
                && names.iter().any(|n| n == txt(text, left))
            {
                preds.push(txt(text, p).to_string());
            }
        }
    }
    let where_clause = if preds.is_empty() || names.is_empty() {
        String::new()
    } else {
        format!(" where {}", preds.join(", "))
    };
    Some(SignatureInfo {
        config: SignatureConfig {
            name,
            visibility: visibility(f).map_or_else(String::new, |v| txt(text, v).to_string()),
            ret: f
                .child_by_field_name("return_type")
                .map_or_else(String::new, |r| txt(text, r).to_string()),
            is_async: modifier(f, "async").is_some(),
            is_unsafe: modifier(f, "unsafe").is_some(),
            params,
            imports: Vec::new(),
        },
        receiver: receiver.map(|r| txt(text, r).to_string()),
        allows_visibility,
        implements,
        in_trait,
        cfg_params,
        generics,
        where_clause,
        allows_unsafe: true,
    })
}

// ── The dialog's checks (`RsChangeSignatureDialog.validateAndUpdateData`) ──

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

/// Whether `s` is a Rust identifier (not a keyword).
pub fn is_identifier_pub(s: &str) -> bool {
    is_identifier(s)
}

fn is_identifier(s: &str) -> bool {
    let s = s.strip_prefix("r#").unwrap_or(s);
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && s != "_"
        && !KEYWORDS.contains(&s)
}

/// Whether `code` parses without errors.
fn parses(code: &str) -> Option<Tree> {
    let t = parse(code)?;
    (!t.root_node().has_error()).then_some(t)
}

fn is_type(t: &str) -> bool {
    !t.trim().is_empty() && parses(&format!("type _X = {};", t.trim())).is_some()
}

fn is_visibility(v: &str) -> bool {
    let code = format!("{} fn _f() {{}}", v.trim());
    let Some(t) = parses(&code) else { return false };
    let Some(f) = t.root_node().named_child(0) else {
        return false;
    };
    visibility(f).is_some_and(|x| txt(&code, x) == v.trim())
}

fn is_pattern(p: &str) -> bool {
    if p.trim().is_empty() {
        return false;
    }
    let code = format!("fn _f({}: u8) {{}}", p.trim());
    let Some(t) = parses(&code) else { return false };
    let Some(f) = t.root_node().named_child(0) else {
        return false;
    };
    let (receiver, list) = params_of(f);
    receiver.is_none()
        && list.len() == 1
        && list[0]
            .child_by_field_name("pattern")
            .is_some_and(|x| txt(&code, x) == p.trim() && !binds_self(x))
}

/// Whether a pattern names `self`, which only a receiver may.
fn binds_self(n: Node) -> bool {
    n.kind() == "self" || {
        let mut c = n.walk();
        n.children(&mut c).any(binds_self)
    }
}

fn is_expression(e: &str) -> bool {
    parses(&format!("fn _f() {{ let _ = {}; }}", e.trim())).is_some()
}

/// The first problem, as the plugin words it (`{0}` the row from 0).
pub fn validate(c: &SignatureConfig) -> Option<String> {
    if !is_identifier(c.name.trim()) {
        return Some("Function name must be a valid Rust identifier".into());
    }
    if !c.ret.trim().is_empty() && !is_type(&c.ret) {
        return Some("Function return type must be a valid Rust type".into());
    }
    if !c.visibility.trim().is_empty() && !is_visibility(&c.visibility) {
        return Some("Function visibility must be a valid visibility specifier".into());
    }
    for (i, p) in c.params.iter().enumerate() {
        if !is_pattern(&p.pattern) {
            return Some(format!("Parameter {i} has invalid pattern"));
        }
        if p.ty.trim().is_empty() {
            return Some(format!("Please enter type for parameter {i}"));
        }
        if !is_type(&p.ty) {
            return Some(format!("Type entered for parameter {i} is invalid"));
        }
        if !p.default.trim().is_empty() && !is_expression(&p.default) {
            return Some(format!(
                "Default value entered for parameter {i} is invalid"
            ));
        }
    }
    None
}

fn is_unit(t: &str) -> bool {
    let t = t.trim();
    t.is_empty() || t.replace(' ', "") == "()"
}

/// The signature as it would read (`RsChangeFunctionSignatureConfig.signature`).
pub fn signature(info: &SignatureInfo, c: &SignatureConfig) -> String {
    let mut s = String::new();
    if !c.visibility.trim().is_empty() {
        s.push_str(c.visibility.trim());
        s.push(' ');
    }
    if c.is_async {
        s.push_str("async ");
    }
    if c.is_unsafe {
        s.push_str("unsafe ");
    }
    s.push_str("fn ");
    s.push_str(c.name.trim());
    s.push_str(&info.generics);
    let mut params: Vec<String> = info.receiver.iter().cloned().collect();
    params.extend(
        c.params
            .iter()
            .map(|p| format!("{}: {}", p.pattern.trim(), p.ty.trim())),
    );
    s.push('(');
    s.push_str(&params.join(", "));
    s.push(')');
    if !is_unit(&c.ret) {
        s.push_str(" -> ");
        s.push_str(c.ret.trim());
    }
    s.push_str(&info.where_clause);
    s
}

// ── Modules, for conflicts and imports ─────────────────────────────────────

/// The package folder of `file` (its nearest `Cargo.toml`'s).
fn package_of(file: &Path) -> Option<PathBuf> {
    let mut d = file.parent();
    while let Some(dir) = d {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        d = dir.parent();
    }
    None
}

/// A package's crate name (`-` as `_`).
fn crate_name(file: &Path) -> String {
    let fallback = || "crate".to_string();
    let Some(pkg) = package_of(file) else {
        return fallback();
    };
    let Ok(text) = std::fs::read_to_string(pkg.join("Cargo.toml")) else {
        return fallback();
    };
    let mut in_package = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
            continue;
        }
        if in_package
            && let Some(v) = t.strip_prefix("name")
            && let Some(v) = v.trim_start().strip_prefix('=')
        {
            return v.trim().trim_matches('"').replace('-', "_");
        }
    }
    fallback()
}

/// A position's module: its crate, and the path from the crate root
/// (the file's, then inline `mod`s around the position).
#[derive(Clone, Debug, PartialEq)]
struct Module {
    krate: String,
    path: Vec<String>,
}

impl Module {
    fn qualified(&self) -> String {
        std::iter::once(self.krate.clone())
            .chain(self.path.iter().cloned())
            .collect::<Vec<_>>()
            .join("::")
    }

    /// As written in a `use` (`crate::a::b`).
    fn use_path(&self) -> String {
        std::iter::once("crate".to_string())
            .chain(self.path.iter().cloned())
            .collect::<Vec<_>>()
            .join("::")
    }
}

fn module_at(file: &Path, tree: &Tree, text: &str, at: usize) -> Module {
    let krate = crate_name(file);
    let mut path: Vec<String> = Vec::new();
    if let Some(pkg) = package_of(file)
        && let Ok(rel) = file.strip_prefix(pkg.join("src"))
    {
        let mut parts: Vec<String> = rel
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let last = parts.pop().unwrap_or_default();
        let stem = last.trim_end_matches(".rs").to_string();
        let root = parts.is_empty() && matches!(stem.as_str(), "lib" | "main");
        if !root && stem != "mod" {
            parts.push(stem);
        }
        path = parts;
    }
    // Inline modules around the position, outermost first.
    let mut inline = Vec::new();
    let mut n = tree.root_node().descendant_for_byte_range(at, at);
    while let Some(x) = n {
        if x.kind() == "mod_item"
            && x.child_by_field_name("body").is_some()
            && let Some(name) = x.child_by_field_name("name")
        {
            inline.push(txt(text, name).to_string());
        }
        n = x.parent();
    }
    inline.reverse();
    path.extend(inline);
    Module { krate, path }
}

/// The scope (a file's root or an inline module's body) a position is in.
fn scope_at<'t>(tree: &'t Tree, at: usize) -> Node<'t> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at);
    while let Some(x) = n {
        if x.kind() == "declaration_list" && x.parent().is_some_and(|p| p.kind() == "mod_item") {
            return x;
        }
        n = x.parent();
    }
    tree.root_node()
}

// ── Conflicts (`RsChangeSignatureProcessor.findConflicts`) ─────────────────

fn inactive(ch: &SignatureChange, path: &Path, r: Range<usize>) -> bool {
    ch.inactive
        .iter()
        .any(|(p, i)| p == path && i.start <= r.start && r.end <= i.end)
}

/// Whether a `vis` item of module `owner` is visible from `from`.
fn visible(vis: &str, owner: &Module, from: &Module) -> bool {
    let v: String = vis.split_whitespace().collect();
    if v == "pub" {
        return true;
    }
    if owner.krate != from.krate {
        return false;
    }
    let parent = |m: &[String]| m[..m.len().saturating_sub(1)].to_vec();
    let scope: Vec<String> = match v.as_str() {
        "" | "pub(self)" | "pub(inself)" => owner.path.clone(),
        "pub(crate)" | "pub(incrate)" => Vec::new(),
        "pub(super)" | "pub(insuper)" => parent(&owner.path),
        _ => {
            let inner = v
                .strip_prefix("pub(in")
                .and_then(|r| r.strip_suffix(')'))
                .unwrap_or("");
            let mut cur = owner.path.clone();
            for seg in inner.split("::").filter(|s| !s.is_empty()) {
                match seg {
                    "crate" => cur.clear(),
                    "self" => {}
                    "super" => cur = parent(&cur),
                    s => cur.push(s.to_string()),
                }
            }
            cur
        }
    };
    from.path.starts_with(&scope)
}

/// Names and visibility after the change that clash or can't be seen.
pub fn conflicts(ch: &SignatureChange) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (path, text, at) = &ch.function;
    let Some(tree) = parse(text) else { return out };
    let Some(f) = function_at(&tree, *at) else {
        return out;
    };
    let krate = crate_name(path);
    let new_name = ch.after.name.trim();
    if new_name != ch.before.name.trim() {
        // The function's owner: its impl or trait, else its module (an
        // `extern` block's being its module's).
        let list = f.parent();
        let owner = list.and_then(|l| l.parent());
        let (scope, presentation): (Option<Node>, String) = match owner {
            Some(o) if o.kind() == "impl_item" => (
                list,
                format!(
                    "impl {}",
                    o.child_by_field_name("type").map_or("", |t| txt(text, t))
                ),
            ),
            Some(o) if o.kind() == "trait_item" => (
                list,
                o.child_by_field_name("name")
                    .map_or_else(String::new, |n| txt(text, n).to_string()),
            ),
            _ => {
                let s = scope_at(&tree, *at);
                let name = if s.kind() == "declaration_list" {
                    s.parent()
                        .and_then(|m| m.child_by_field_name("name"))
                        .map_or_else(String::new, |n| txt(text, n).to_string())
                } else {
                    path.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                };
                (Some(s), name)
            }
        };
        if let Some(scope) = scope {
            let clash = value_items(scope, text)
                .into_iter()
                .any(|(n, r)| n == new_name && r != f.byte_range() && !inactive(ch, path, r));
            if clash {
                out.push(format!(
                    "The name {new_name} conflicts with an existing item in {presentation} (in {krate})"
                ));
            }
        }
    }
    let info = read(text, *at);
    if info.as_ref().is_some_and(|i| i.allows_visibility)
        && ch.after.visibility.trim() != ch.before.visibility.trim()
    {
        let owner = module_at(path, &tree, text, *at);
        for (p, t, r) in &ch.usages {
            let Some(ut) = parse(t) else { continue };
            let from = module_at(p, &ut, t, r.start);
            if !visible(&ch.after.visibility, &owner, &from) {
                let m = format!(
                    "The function will not be visible from {} after the refactoring",
                    from.qualified()
                );
                if !out.contains(&m) {
                    out.push(m);
                }
            }
        }
    }
    out
}

/// The items in the value namespace directly in `scope` (functions,
/// constants, statics, tuple and unit structs; an `extern` block's
/// functions): (name, the item's bytes).
fn value_items(scope: Node, text: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    let mut c = scope.walk();
    for n in scope.named_children(&mut c) {
        match n.kind() {
            "function_item" | "function_signature_item" | "const_item" | "static_item" => {
                if let Some(nm) = n.child_by_field_name("name") {
                    out.push((txt(text, nm).to_string(), n.byte_range()));
                }
            }
            "struct_item" => {
                let tuple_or_unit = n
                    .child_by_field_name("body")
                    .is_none_or(|b| b.kind() != "field_declaration_list");
                if tuple_or_unit && let Some(nm) = n.child_by_field_name("name") {
                    out.push((txt(text, nm).to_string(), n.byte_range()));
                }
            }
            "foreign_mod_item" => {
                if let Some(body) = n.child_by_field_name("body") {
                    out.extend(value_items(body, text));
                }
            }
            _ => {}
        }
    }
    out
}

// ── The change (`impl.kt`) ────────────────────────────────────────────────

/// One step, at a byte of a file: from the end backwards, each reading
/// the file again.
#[derive(Clone, Debug)]
enum Step {
    /// The function (or an implementation) whose name starts here.
    Function(usize),
    /// A usage whose name starts here.
    Usage(usize),
    /// Text replaced.
    Replace(Range<usize>, String),
}

impl Step {
    fn at(&self) -> usize {
        match self {
            Step::Function(a) | Step::Usage(a) => *a,
            Step::Replace(r, _) => r.start,
        }
    }
}

/// What the change compares and writes.
struct Plan<'a> {
    before: &'a SignatureConfig,
    after: &'a SignatureConfig,
    /// The function has a receiver (a method).
    is_method: bool,
    name_changed: bool,
    order_changed: bool,
}

/// The files changed, each one's new text.
pub fn change(ch: &SignatureChange) -> Vec<(PathBuf, String)> {
    let mut texts: BTreeMap<PathBuf, String> = BTreeMap::new();
    let (fpath, ftext, fat) = &ch.function;
    texts.insert(fpath.clone(), ftext.clone());
    for (p, t, _) in &ch.impls {
        texts.entry(p.clone()).or_insert_with(|| t.clone());
    }
    for (p, t, _) in &ch.usages {
        texts.entry(p.clone()).or_insert_with(|| t.clone());
    }
    let originals = texts.clone();
    let is_method = read(ftext, *fat).is_some_and(|i| i.receiver.is_some());
    let n = ch.before.params.len();
    let plan = Plan {
        before: &ch.before,
        after: &ch.after,
        is_method,
        name_changed: ch.after.name.trim() != ch.before.name.trim(),
        order_changed: ch.after.params.len() != n
            || ch
                .after
                .params
                .iter()
                .enumerate()
                .any(|(i, p)| p.origin != Some(i)),
    };
    let mut steps: BTreeMap<PathBuf, Vec<Step>> = BTreeMap::new();
    let mut functions = vec![(fpath.clone(), *fat)];
    functions.extend(ch.impls.iter().map(|(p, _, a)| (p.clone(), *a)));
    for (p, at) in &functions {
        let text = &texts[p];
        steps
            .entry(p.clone())
            .or_default()
            .push(Step::Function(*at));
        // A parameter renamed: its uses in the body.
        for (r, t) in renamed_in_body(text, *at, &plan) {
            steps
                .entry(p.clone())
                .or_default()
                .push(Step::Replace(r, t));
        }
    }
    // The types' imports where the function is (D-648):
    // `importTypeReferencesFromTy` for a type picked or written.
    for (r, t) in function_imports(ch, &plan) {
        steps
            .entry(fpath.clone())
            .or_default()
            .push(Step::Replace(r, t));
    }
    let names: Vec<(PathBuf, usize)> = functions.clone();
    for (p, t, r) in &ch.usages {
        if names.iter().any(|(fp, a)| fp == p && *a == r.start) {
            continue; // a function itself
        }
        steps
            .entry(p.clone())
            .or_default()
            .push(Step::Usage(r.start));
        // Default values' imports at the call (`importTypeReferencesFromElement`).
        for (range, t) in default_imports(ch, &plan, p, t, r.start) {
            steps
                .entry(p.clone())
                .or_default()
                .push(Step::Replace(range, t));
        }
    }
    for (p, list) in &mut steps {
        // Last first; equal places once.
        list.sort_by_key(|s| std::cmp::Reverse(s.at()));
        list.dedup_by(|a, b| match (&*a, &*b) {
            (Step::Replace(r1, t1), Step::Replace(r2, t2)) => r1 == r2 && t1 == t2,
            (Step::Usage(x), Step::Usage(y)) => x == y,
            _ => false,
        });
        let text = texts.get_mut(p).expect("read");
        for s in list.iter() {
            match s {
                Step::Function(at) => change_function(text, *at, &plan),
                Step::Usage(at) => change_usage(text, *at, &plan),
                Step::Replace(r, t) => {
                    if r.end <= text.len() {
                        text.replace_range(r.clone(), t);
                    }
                }
            }
        }
    }
    texts
        .into_iter()
        .filter(|(p, t)| originals.get(p) != Some(t))
        .collect()
}

/// Replace `r` of `text` with `t`.
fn put(text: &mut String, r: Range<usize>, t: &str) {
    text.replace_range(r, t);
}

/// The function (or implementation) whose name is at `at`: its return
/// type, parameters, name, `unsafe`, `async` and visibility, the later
/// first (`processFunction`).
fn change_function(text: &mut String, at: usize, plan: &Plan) {
    let Some(tree) = parse(text) else { return };
    let Some(f) = function_at(&tree, at) else {
        return;
    };
    let item_start = f.start_byte();

    // Return type (`changeReturnType`).
    let ret = f.child_by_field_name("return_type");
    let old_ret = ret.map_or("()", |r| txt(text, r)).trim().to_string();
    let new_ret = if is_unit(&plan.after.ret) {
        "()".to_string()
    } else {
        plan.after.ret.trim().to_string()
    };
    let old_norm = if is_unit(&old_ret) {
        "()".to_string()
    } else {
        old_ret
    };
    if old_norm != new_ret
        && let Some(ps) = f.child_by_field_name("parameters")
    {
        let end = ret.map_or(ps.end_byte(), |r| r.end_byte());
        let written = if new_ret == "()" {
            String::new()
        } else {
            format!(" -> {new_ret}")
        };
        put(text, ps.end_byte()..end, &written);
    }

    // Parameters' patterns and types in place (`changeParametersNameAndType`).
    {
        let Some(tree) = parse(text) else { return };
        let Some(f) = function_at(&tree, at) else {
            return;
        };
        let (_, own) = params_of(f);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for p in &plan.after.params {
            let Some(i) = p.origin else { continue };
            let Some(node) = own.get(i) else { continue };
            if let Some(pat) = node.child_by_field_name("pattern")
                && txt(text, pat) != p.pattern.trim()
            {
                edits.push((pat.byte_range(), p.pattern.trim().to_string()));
            }
            if let Some(ty) = node.child_by_field_name("type")
                && !same_type(txt(text, ty), &p.ty)
            {
                edits.push((ty.byte_range(), p.ty.trim().to_string()));
            }
        }
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, t) in edits {
            put(text, r, &t);
        }
    }
    // Reordered, added or removed (`fixParametersOrder`).
    if plan.order_changed {
        let Some(tree) = parse(text) else { return };
        let Some(f) = function_at(&tree, at) else {
            return;
        };
        let (receiver, own) = params_of(f);
        if let Some(ps) = f.child_by_field_name("parameters") {
            let new: Vec<(Option<usize>, String)> = plan
                .after
                .params
                .iter()
                .map(|p| (p.origin, format!("{}: {}", p.pattern.trim(), p.ty.trim())))
                .collect();
            if let Some(inner) =
                rebuild_list(text, ps, receiver, &own, plan.before.params.len(), &new)
            {
                put(text, ps.start_byte() + 1..ps.end_byte() - 1, &inner);
            }
        }
    }
    // Name.
    if plan.name_changed {
        let Some(tree) = parse(text) else { return };
        let Some(f) = function_at(&tree, at) else {
            return;
        };
        if let Some(name) = f.child_by_field_name("name") {
            put(text, name.byte_range(), plan.after.name.trim());
        }
    }
    // Modifiers and visibility, by the item's start (`changeUnsafe`,
    // `changeAsync`, `changeVisibility`).
    for kw in ["unsafe", "async"] {
        let want = if kw == "unsafe" {
            plan.after.is_unsafe
        } else {
            plan.after.is_async
        };
        let Some(tree) = parse(text) else { return };
        let Some(f) = function_starting(&tree, item_start) else {
            return;
        };
        match (modifier(f, kw), want) {
            (Some(tok), false) => {
                let mut end = tok.end_byte();
                while text[end..].starts_with(' ') {
                    end += 1;
                }
                put(text, tok.start_byte()..end, "");
            }
            (None, true) => {
                // Before `unsafe` (for `async`), else before `extern`, else
                // before `fn`.
                let anchor = (kw == "async")
                    .then(|| modifier(f, "unsafe"))
                    .flatten()
                    .or_else(|| modifier(f, "extern_modifier"))
                    .or_else(|| fn_keyword(f));
                if let Some(a) = anchor {
                    put(text, a.start_byte()..a.start_byte(), &format!("{kw} "));
                }
            }
            _ => {}
        }
    }
    let Some(tree) = parse(text) else { return };
    let Some(f) = function_starting(&tree, item_start) else {
        return;
    };
    let old_vis = visibility(f)
        .map_or("", |v| txt(text, v))
        .trim()
        .to_string();
    let new_vis = plan.after.visibility.trim().to_string();
    if old_vis != new_vis {
        if let Some(v) = visibility(f) {
            let mut end = v.end_byte();
            while text[end..].starts_with(' ') {
                end += 1;
            }
            put(text, v.start_byte()..end, "");
        }
        if !new_vis.is_empty() {
            put(text, item_start..item_start, &format!("{new_vis} "));
        }
    }
}

/// The function starting at byte `start`.
fn function_starting(tree: &Tree, start: usize) -> Option<Node<'_>> {
    let mut n = tree.root_node().descendant_for_byte_range(start, start)?;
    loop {
        if is_fn(&n) && n.start_byte() == start {
            return Some(n);
        }
        n = n.parent()?;
    }
}

/// Types the same as written (spacing aside).
fn same_type(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<String>();
    norm(a) == norm(b)
}

/// A usage whose name is at `at`: a call's arguments (reordered, added,
/// removed; left alone with the wrong number), then its name
/// (`processFunctionUsage`).
fn change_usage(text: &mut String, at: usize, plan: &Plan) {
    if plan.order_changed
        && let Some(tree) = parse(text)
    {
        if let Some((call, by_path)) = call_of(&tree, at)
            && let Some(args) = call.child_by_field_name("arguments")
            && let Some(inner) = rebuilt_arguments(text, args, by_path, plan)
        {
            let r = args.start_byte() + 1..args.end_byte() - 1;
            put(text, r, &inner);
        } else if let Some((snippet, offset, inner_range)) = macro_call_of(&tree, text, at)
            && let Some(t) = parse(&snippet)
            && let Some((call, by_path)) = call_of(&t, offset)
            && let Some(args) = call.child_by_field_name("arguments")
            && let Some(inner) = rebuilt_arguments(&snippet, args, by_path, plan)
        {
            put(text, inner_range, &inner);
        }
    }
    if plan.name_changed
        && let Some(tree) = parse(text)
        && let Some(n) = tree.root_node().descendant_for_byte_range(at, at)
        && matches!(n.kind(), "identifier" | "field_identifier")
    {
        put(text, n.byte_range(), plan.after.name.trim());
    }
}

/// A call's arguments in the new order, between its parentheses.
fn rebuilt_arguments(text: &str, args: Node, by_path: bool, plan: &Plan) -> Option<String> {
    let mut c = args.walk();
    let items: Vec<Node> = args
        .named_children(&mut c)
        .filter(|a| !a.kind().ends_with("comment") && a.kind() != "attribute_item")
        .collect();
    let ufcs = plan.is_method && by_path;
    let (receiver, items) = if ufcs && !items.is_empty() {
        (Some(items[0]), items[1..].to_vec())
    } else {
        (None, items)
    };
    let new: Vec<(Option<usize>, String)> = plan
        .after
        .params
        .iter()
        .map(|p| (p.origin, p.default.trim().to_string()))
        .collect();
    rebuild_list(text, args, receiver, &items, plan.before.params.len(), &new)
}

/// A call inside a macro's arguments (`println!("{}", f(a, b))`), whose
/// tokens tree-sitter doesn't parse as an expression: the call alone as
/// code to parse (at its column, so lists over several lines keep their
/// indentation), its name's byte there, and the bytes between its
/// parentheses in `text`.
fn macro_call_of(tree: &Tree, text: &str, at: usize) -> Option<(String, usize, Range<usize>)> {
    let name = tree.root_node().descendant_for_byte_range(at, at)?;
    if name.kind() != "identifier" || name.parent()?.kind() != "token_tree" {
        return None;
    }
    let args = name.next_sibling()?;
    if args.kind() != "token_tree" || !txt(text, args).starts_with('(') {
        return None;
    }
    // A path (`S::f`) or a receiver (`x.f`) before it.
    let mut start = name.start_byte();
    let mut prefix = "";
    if let Some(p) = name.prev_sibling() {
        match txt(text, p) {
            "." => prefix = "_r.",
            "::" => {
                let mut first = p;
                while let Some(q) = first.prev_sibling()
                    && (q.kind() == "identifier" || txt(text, q) == "::" || q.kind() == "self")
                {
                    first = q;
                }
                start = first.start_byte();
            }
            _ => {}
        }
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let column = text[line_start..start].chars().count();
    let lead = " ".repeat(column.saturating_sub(prefix.len()));
    let head = format!("fn _f() {{\n{lead}{prefix}");
    let snippet = format!("{head}{}\n}}\n", &text[start..args.end_byte()]);
    let offset = head.len() + (name.start_byte() - start);
    Some((snippet, offset, args.start_byte() + 1..args.end_byte() - 1))
}

/// The call whose callee's name is at `at`, and whether it's by a path
/// (`Type::f(…)`).
fn call_of(tree: &Tree, at: usize) -> Option<(Node<'_>, bool)> {
    let name = tree.root_node().descendant_for_byte_range(at, at)?;
    if !matches!(name.kind(), "identifier" | "field_identifier") {
        return None;
    }
    let mut callee = name;
    let mut by_path = false;
    loop {
        let parent = callee.parent()?;
        match parent.kind() {
            "scoped_identifier" if parent.child_by_field_name("name") == Some(callee) => {
                by_path = true;
                callee = parent;
            }
            "field_expression" if parent.child_by_field_name("field") == Some(callee) => {
                callee = parent;
            }
            "generic_function" if parent.child_by_field_name("function") == Some(callee) => {
                callee = parent;
            }
            "call_expression" if parent.child_by_field_name("function") == Some(callee) => {
                return Some((parent, by_path));
            }
            _ => return None,
        }
    }
}

/// A parameter or argument list rebuilt in the new order
/// (`fixParametersOrder`): each existing one with the comments around it,
/// each new one its text (on a line of its own in a list over several
/// lines). `None`: the list has the wrong number of items, and stays.
pub fn rebuild_list(
    text: &str,
    list: Node,
    receiver: Option<Node>,
    items: &[Node],
    original: usize,
    new: &[(Option<usize>, String)],
) -> Option<String> {
    if items.len() != original {
        return None;
    }
    let inner_start = list.start_byte() + 1;
    let inner_end = list.end_byte() - 1;
    let inner = &text[inner_start..inner_end];
    if new.is_empty() && receiver.is_none() {
        return Some(String::new());
    }
    // The segments between the list's own commas.
    let mut cuts = vec![inner_start];
    let mut c = list.walk();
    for ch in list.children(&mut c) {
        if ch.kind() == "," {
            cuts.push(ch.start_byte());
            cuts.push(ch.end_byte());
        }
    }
    cuts.push(inner_end);
    let segments: Vec<&str> = cuts
        .chunks(2)
        .map(|w| &text[w[0]..w[1].max(w[0])])
        .collect();
    let entries = usize::from(receiver.is_some()) + items.len();
    let trailing = segments.len() > entries
        && entries > 0
        && segments.last().is_some_and(|s| s.trim().is_empty());
    let multiline = inner.contains('\n');
    let rspace_len = inner.len() - inner.trim_end().len();
    let rspace = &inner[inner.len() - rspace_len..];
    let segment = |k: usize| -> String {
        let s = segments.get(k).copied().unwrap_or("");
        if k + 1 == entries && !trailing {
            s.strip_suffix(rspace).unwrap_or(s).to_string()
        } else {
            s.to_string()
        }
    };
    // The indentation of the first entry, for new ones.
    let indent: String = segments
        .first()
        .and_then(|s| s.rsplit('\n').next().filter(|_| s.contains('\n')))
        .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect())
        .unwrap_or_default();
    let offset = usize::from(receiver.is_some());
    let mut groups: Vec<String> = Vec::new();
    if receiver.is_some() {
        groups.push(segment(0));
    }
    for (origin, t) in new {
        groups.push(match origin {
            Some(i) => segment(offset + i),
            None if multiline => format!("\n{indent}{t}"),
            None => t.clone(),
        });
    }
    if !multiline {
        return Some(
            groups
                .iter()
                .map(|g| g.trim().to_string())
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    let mut out = groups.join(",");
    let single = groups.len() == 1 && new.len() < original;
    if single {
        return Some(out.trim_start().to_string());
    }
    if trailing {
        out.push(',');
    }
    out.push_str(rspace);
    Some(out)
}

// ── A renamed parameter's uses (`renameParameterUsages`) ──────────────────

/// A plain identifier pattern's name (`a`, `mut a`).
fn ident_pattern(p: &str) -> Option<String> {
    let p = p.trim();
    let p = p.strip_prefix("mut ").unwrap_or(p).trim();
    is_identifier(p).then(|| p.to_string())
}

/// The uses in the body of the function at `at` of each parameter whose
/// plain name changes to another plain name: their new text.
fn renamed_in_body(text: &str, at: usize, plan: &Plan) -> Vec<(Range<usize>, String)> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let Some(f) = function_at(&tree, at) else {
        return Vec::new();
    };
    let Some(body) = f.child_by_field_name("body") else {
        return Vec::new();
    };
    let (_, own) = params_of(f);
    let mut out = Vec::new();
    for p in &plan.after.params {
        let Some(node) = p.origin.and_then(|i| own.get(i)) else {
            continue;
        };
        let Some(pat) = node.child_by_field_name("pattern") else {
            continue;
        };
        let old_text = txt(text, pat);
        if old_text == p.pattern.trim() {
            continue;
        }
        let (Some(old), Some(new)) = (ident_pattern(old_text), ident_pattern(&p.pattern)) else {
            continue;
        };
        if old == new {
            continue;
        }
        let mut found = Vec::new();
        uses(body, text, &old, false, &mut found);
        for (r, shorthand) in found {
            out.push((
                r,
                if shorthand {
                    format!("{old}: {new}")
                } else {
                    new.clone()
                },
            ));
        }
    }
    out
}

/// Whether pattern `p` binds `name`.
fn binds(p: Node, text: &str, name: &str) -> bool {
    if p.kind() == "identifier" && txt(text, p) == name {
        let in_path = p
            .parent()
            .is_some_and(|x| matches!(x.kind(), "scoped_identifier" | "scoped_type_identifier"));
        return !in_path;
    }
    if p.kind() == "shorthand_field_identifier" && txt(text, p) == name {
        return true;
    }
    let mut c = p.walk();
    let kids: Vec<Node> = p.children(&mut c).collect();
    kids.into_iter().any(|k| binds(k, text, name))
}

/// The uses of local `name` under `n` not shadowed by a binding of the
/// same name: (bytes, a struct's shorthand `{ name }`).
fn uses(n: Node, text: &str, name: &str, shadowed: bool, out: &mut Vec<(Range<usize>, bool)>) {
    match n.kind() {
        // Items inside are their own scopes.
        "function_item" | "impl_item" | "trait_item" | "mod_item" | "struct_item" | "enum_item"
        | "const_item" | "static_item" | "macro_definition" => {}
        "identifier" => {
            if shadowed || txt(text, n) != name {
                return;
            }
            let parent = n.parent();
            let pk = parent.map(|p| p.kind()).unwrap_or("");
            match pk {
                "scoped_identifier" | "scoped_type_identifier" => {}
                "macro_invocation"
                    if parent.and_then(|p| p.child_by_field_name("macro")) == Some(n) => {}
                "shorthand_field_initializer" => out.push((n.byte_range(), true)),
                _ => {
                    // In a token tree: not after `.` or `::` (a field or a
                    // path's part).
                    let prev = n.prev_sibling().map(|p| txt(text, p));
                    if !matches!(prev, Some(".") | Some("::")) {
                        out.push((n.byte_range(), false));
                    }
                }
            }
        }
        "block" => {
            let mut sh = shadowed;
            let mut c = n.walk();
            let kids: Vec<Node> = n.children(&mut c).collect();
            for k in kids {
                if k.kind() == "let_declaration" {
                    for field in ["value", "alternative", "type"] {
                        if let Some(v) = k.child_by_field_name(field) {
                            uses(v, text, name, sh, out);
                        }
                    }
                    if k.child_by_field_name("pattern")
                        .is_some_and(|p| binds(p, text, name))
                    {
                        sh = true;
                    }
                } else {
                    uses(k, text, name, sh, out);
                }
            }
        }
        "closure_expression" => {
            let bound = n
                .child_by_field_name("parameters")
                .is_some_and(|p| binds(p, text, name));
            if let Some(b) = n.child_by_field_name("body") {
                uses(b, text, name, shadowed || bound, out);
            }
        }
        "match_arm" => {
            let pat = n.child_by_field_name("pattern");
            let bound = pat.is_some_and(|p| {
                p.child_by_field_name("condition").is_none() && binds(p, text, name)
                    || p.named_child(0).is_some_and(|x| binds(x, text, name))
            });
            // A guard sees the arm's bindings.
            if let Some(p) = pat
                && let Some(g) = p.child_by_field_name("condition")
            {
                uses(g, text, name, shadowed || bound, out);
            }
            if let Some(v) = n.child_by_field_name("value") {
                uses(v, text, name, shadowed || bound, out);
            }
        }
        "for_expression" => {
            if let Some(v) = n.child_by_field_name("value") {
                uses(v, text, name, shadowed, out);
            }
            let bound = n
                .child_by_field_name("pattern")
                .is_some_and(|p| binds(p, text, name));
            if let Some(b) = n.child_by_field_name("body") {
                uses(b, text, name, shadowed || bound, out);
            }
        }
        "if_expression" | "while_expression" => {
            let cond = n.child_by_field_name("condition");
            let mut bound = false;
            if let Some(c) = cond {
                lets_in(c, text, name, shadowed, &mut bound, out);
            }
            for field in ["consequence", "body"] {
                if let Some(b) = n.child_by_field_name(field) {
                    uses(b, text, name, shadowed || bound, out);
                }
            }
            if let Some(a) = n.child_by_field_name("alternative") {
                uses(a, text, name, shadowed, out);
            }
        }
        _ => {
            let mut c = n.walk();
            let kids: Vec<Node> = n.children(&mut c).collect();
            for k in kids {
                uses(k, text, name, shadowed, out);
            }
        }
    }
}

/// A condition's `let`s: their values searched, whether they bind `name`.
fn lets_in(
    c: Node,
    text: &str,
    name: &str,
    shadowed: bool,
    bound: &mut bool,
    out: &mut Vec<(Range<usize>, bool)>,
) {
    if c.kind() == "let_condition" {
        if let Some(v) = c.child_by_field_name("value") {
            uses(v, text, name, shadowed || *bound, out);
        }
        if c.child_by_field_name("pattern")
            .is_some_and(|p| binds(p, text, name))
        {
            *bound = true;
        }
        return;
    }
    if c.kind() == "let_chain" {
        let mut cur = c.walk();
        let kids: Vec<Node> = c.named_children(&mut cur).collect();
        for k in kids {
            lets_in(k, text, name, shadowed, bound, out);
        }
        return;
    }
    uses(c, text, name, shadowed || *bound, out);
}

// ── Imports for default values (`RsImportHelper`) ─────────────────────────

/// The first names of the paths a default value names (`S1::<S2>(Option::None)`
/// names `S1`, `S2` and `Option`).
fn names_in_default(e: &str) -> Vec<String> {
    let code = format!("fn _f() {{ let _ = {e}; }}");
    let Some(t) = parse(&code) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    let mut stack = vec![t.root_node()];
    while let Some(n) = stack.pop() {
        let parent = n.parent().map(|p| p.kind()).unwrap_or("");
        let first_of_path = |n: Node| {
            n.parent().is_some_and(|p| {
                matches!(p.kind(), "scoped_identifier" | "scoped_type_identifier")
                    && p.child_by_field_name("path") == Some(n)
            })
        };
        let name = match n.kind() {
            "identifier" | "type_identifier" => {
                let head = first_of_path(n)
                    || !matches!(parent, "scoped_identifier" | "scoped_type_identifier");
                let local = matches!(
                    parent,
                    "let_declaration" | "field_expression" | "function_item"
                );
                (head && !local).then(|| txt(&code, n).to_string())
            }
            _ => None,
        };
        if let Some(name) = name
            && name != "_f"
            && !out.contains(&name)
        {
            out.push(name);
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

/// `name` as the module scope `scope` of `text` sees it: the path to
/// import it by, if it's an item or an import there.
fn resolve_in_scope(text: &str, scope: Node, module: &Module, name: &str) -> Option<String> {
    let mut c = scope.walk();
    for n in scope.named_children(&mut c) {
        match n.kind() {
            "use_declaration" => {
                if let Some(arg) = n.child_by_field_name("argument")
                    && let Some(p) = use_path_of(arg, text, name)
                {
                    let p = absolute(&p, module);
                    return Some(p);
                }
            }
            k if k.ends_with("_item")
                && k != "impl_item"
                && k != "foreign_mod_item"
                && n.child_by_field_name("name")
                    .is_some_and(|nm| txt(text, nm) == name) =>
            {
                return Some(format!("{}::{name}", module.use_path()));
            }
            _ => {}
        }
    }
    None
}

/// The path a `use` tree imports `name` by, if it does.
fn use_path_of(arg: Node, text: &str, name: &str) -> Option<String> {
    match arg.kind() {
        "scoped_identifier" => {
            let n = arg.child_by_field_name("name")?;
            (txt(text, n) == name).then(|| txt(text, arg).to_string())
        }
        "identifier" => (txt(text, arg) == name).then(|| name.to_string()),
        "use_as_clause" => {
            let alias = arg.child_by_field_name("alias")?;
            (txt(text, alias) == name)
                .then(|| {
                    arg.child_by_field_name("path")
                        .map(|p| txt(text, p).to_string())
                })
                .flatten()
        }
        "scoped_use_list" => {
            let path = arg
                .child_by_field_name("path")
                .map(|p| txt(text, p).to_string());
            let list = arg.child_by_field_name("list")?;
            let mut c = list.walk();
            for leaf in list.named_children(&mut c) {
                if let Some(rest) = use_path_of(leaf, text, name) {
                    return Some(match &path {
                        Some(p) => format!("{p}::{rest}"),
                        None => rest,
                    });
                }
            }
            None
        }
        _ => None,
    }
}

/// A path written in `module` as one from the crate (`self::`/`super::`
/// resolved).
fn absolute(p: &str, module: &Module) -> String {
    let mut segs: Vec<&str> = p.split("::").collect();
    let mut base: Vec<String> = module.path.clone();
    match segs.first().copied() {
        Some("self") => {
            segs.remove(0);
        }
        Some("super") => {
            while segs.first() == Some(&"super") {
                segs.remove(0);
                base.pop();
            }
        }
        _ => return p.to_string(),
    }
    std::iter::once("crate".to_string())
        .chain(base)
        .chain(segs.into_iter().map(str::to_string))
        .collect::<Vec<_>>()
        .join("::")
}

/// Whether `name` is in scope in `scope` (an item, an import, or a glob).
fn in_scope(text: &str, scope: Node, name: &str) -> bool {
    let mut c = scope.walk();
    for n in scope.named_children(&mut c) {
        if n.kind() == "use_declaration" {
            if txt(text, n).contains('*') {
                return true;
            }
            if let Some(arg) = n.child_by_field_name("argument")
                && use_path_of(arg, text, name).is_some()
            {
                return true;
            }
        } else if n
            .child_by_field_name("name")
            .is_some_and(|nm| txt(text, nm) == name)
        {
            return true;
        }
    }
    false
}

/// The imports a call at `at` of `text` needs for the default values it
/// gains, as edits: names resolved in the function's module, imported
/// where they're not in scope (grouped by module, `use a::{B, C};`).
fn default_imports(
    ch: &SignatureChange,
    plan: &Plan,
    path: &Path,
    text: &str,
    at: usize,
) -> Vec<(Range<usize>, String)> {
    if !plan.order_changed {
        return Vec::new();
    }
    let names: Vec<String> = plan
        .after
        .params
        .iter()
        .filter(|p| p.origin.is_none() && !p.default.trim().is_empty())
        .flat_map(|p| names_in_default(&p.default))
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    // Only a call that will be rewritten (the right number of arguments).
    let Some((call, by_path)) = call_of(&tree, at) else {
        return Vec::new();
    };
    let Some(args) = call.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut c = args.walk();
    let count = args
        .named_children(&mut c)
        .filter(|a| !a.kind().ends_with("comment"))
        .count();
    let receiver = usize::from(plan.is_method && by_path);
    if count != plan.before.params.len() + receiver {
        return Vec::new();
    }
    let (fpath, ftext, fat) = &ch.function;
    let Some(ftree) = parse(ftext) else {
        return Vec::new();
    };
    let fmod = module_at(fpath, &ftree, ftext, *fat);
    let fscope = scope_at(&ftree, *fat);
    let umod = module_at(path, &tree, text, at);
    if umod == fmod {
        return Vec::new();
    }
    let uscope = scope_at(&tree, at);
    let mut by_parent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for n in names {
        if in_scope(text, uscope, &n) {
            continue;
        }
        if let Some(full) = resolve_in_scope(ftext, fscope, &fmod, &n)
            && let Some((parent, last)) = full.rsplit_once("::")
        {
            let list = by_parent.entry(parent.to_string()).or_default();
            if !list.iter().any(|x| x == last) {
                list.push(last.to_string());
            }
        }
    }
    let mut lines: Vec<String> = Vec::new();
    for (parent, mut names) in by_parent {
        names.sort();
        lines.push(if names.len() == 1 {
            format!("use {parent}::{};", names[0])
        } else {
            format!("use {parent}::{{{}}};", names.join(", "))
        });
    }
    if lines.is_empty() {
        return Vec::new();
    }
    vec![insert_uses(text, uscope, &lines)]
}

/// The names a type's text uses unqualified (`Vec<S>`: `Vec` and `S`),
/// not primitives, lifetimes or `Self`; qualified paths
/// (`crate::foo::S`) name nothing to import.
fn type_names(ty: &str) -> Vec<String> {
    let src = format!("type __T = {ty};");
    let Some(tree) = parse(&src) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if n.kind() == "type_identifier"
            && n.parent()
                .is_none_or(|p| p.kind() != "scoped_type_identifier")
        {
            let name = txt(&src, n).to_string();
            if name != "Self" && name != "__T" && !out.contains(&name) {
                out.push(name);
            }
        }
        // A qualified path's names are its own.
        if n.kind() == "scoped_type_identifier" || n.kind() == "scoped_identifier" {
            continue;
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

/// The type fields' completion (D-648), as RustRover's type fragments
/// complete: the primitives and the prelude's types, the types in scope at
/// the function, then the crate's other types with the path to import
/// them by; those whose names start with `prefix` (any case).
pub fn type_candidates(
    path: &Path,
    text: &str,
    at: usize,
    prefix: &str,
) -> Vec<oxide_workbench::language::TypeCandidate> {
    use oxide_workbench::language::TypeCandidate;
    const PRIMITIVES: &[&str] = &[
        "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32",
        "i64", "i128", "isize", "f32", "f64",
    ];
    const PRELUDE: &[(&str, &str)] = &[
        ("Box", "struct"),
        ("String", "struct"),
        ("Vec", "struct"),
        ("Option", "enum"),
        ("Result", "enum"),
    ];
    let fits = |n: &str| n.to_lowercase().starts_with(&prefix.to_lowercase());
    let mut out: Vec<TypeCandidate> = Vec::new();
    let mut push = |c: TypeCandidate| {
        if fits(&c.name) && !out.iter().any(|o| o.name == c.name && o.path == c.path) {
            out.push(c);
        }
    };
    for p in PRIMITIVES {
        push(TypeCandidate {
            name: p.to_string(),
            path: None,
            kind: "primitive".into(),
        });
    }
    for (n, k) in PRELUDE {
        push(TypeCandidate {
            name: n.to_string(),
            path: None,
            kind: k.to_string(),
        });
    }
    let disk = |p: &Path| std::fs::read_to_string(p).ok();
    let mut texts = BTreeMap::new();
    texts.insert(path.to_path_buf(), text.to_string());
    let fs = super::model::Fs::with(&disk, &texts);
    let model = super::model::Model::new(&fs, &[path]);
    let Some(from) = model.module_at(path, at) else {
        return out;
    };
    let mut defs: Vec<super::model::Def> = model
        .modules()
        .filter(|(id, _)| id.krate == from.krate)
        .flat_map(|(id, _)| model.items_of(id))
        .filter(|d| matches!(d.kind, "struct" | "enum" | "union" | "trait" | "type"))
        .collect();
    defs.sort_by(|a, b| a.name.cmp(&b.name));
    for d in defs {
        if !fits(&d.name) {
            continue;
        }
        // In scope as it is: no import; else by the path it'd be
        // imported by, if it can be seen from here.
        let here = model
            .resolve(&from, std::slice::from_ref(&d.name), super::model::TYPES)
            .is_some_and(|r| r == d);
        let path = if here {
            None
        } else {
            match model.find_path(&from, &d) {
                Some(p) => Some(p),
                None => continue,
            }
        };
        push(TypeCandidate {
            name: d.name.clone(),
            path,
            kind: d.kind.to_string(),
        });
    }
    out
}

/// The `use`s the function's module needs for its new types (D-648),
/// RustRover's `importTypeReferencesFromTy`: the items picked in the
/// dialog's type fields (`SignatureConfig::imports`) whose names the
/// types use, then each name a changed type uses that doesn't resolve
/// there but names one type in the crate. Not for a name the function's
/// own generics give, nor one already imported by that path.
fn function_imports(ch: &SignatureChange, plan: &Plan) -> Vec<(Range<usize>, String)> {
    let (fpath, ftext, fat) = &ch.function;
    // The types written anew: a parameter's changed or added, the return
    // type's changed.
    let mut tys: Vec<&str> = Vec::new();
    for p in &plan.after.params {
        let before = p.origin.and_then(|o| plan.before.params.get(o));
        if before.is_none_or(|b| b.ty.trim() != p.ty.trim()) && !p.ty.trim().is_empty() {
            tys.push(&p.ty);
        }
    }
    if plan.after.ret.trim() != plan.before.ret.trim() && !plan.after.ret.trim().is_empty() {
        tys.push(&plan.after.ret);
    }
    let mut names: Vec<String> = Vec::new();
    for t in &tys {
        for n in type_names(t) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    if names.is_empty() {
        return Vec::new();
    }
    let Some(tree) = parse(ftext) else {
        return Vec::new();
    };
    let Some(f) = function_at(&tree, *fat) else {
        return Vec::new();
    };
    // The function's own generics.
    let generics: Vec<String> = f
        .child_by_field_name("type_parameters")
        .map(|tp| {
            let mut c = tp.walk();
            tp.named_children(&mut c)
                .filter_map(|p| {
                    let n = p.child_by_field_name("name").or_else(|| {
                        let mut c2 = p.walk();
                        p.named_children(&mut c2)
                            .find(|k| k.kind() == "type_identifier")
                    })?;
                    Some(txt(ftext, n).to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let fmod = module_at(fpath, &tree, ftext, *fat);
    let fscope = scope_at(&tree, *fat);
    let mut paths: Vec<String> = Vec::new();
    // Picked: imported as picked, unless the scope has it by that path.
    for full in &plan.after.imports {
        let Some((_, last)) = full.rsplit_once("::") else {
            continue;
        };
        if !names.iter().any(|n| n == last) || generics.iter().any(|g| g == last) {
            continue;
        }
        if resolve_in_scope(ftext, fscope, &fmod, last).as_deref() == Some(full.as_str()) {
            continue;
        }
        if !paths.contains(full) {
            paths.push(full.clone());
        }
    }
    // Written: unique in the crate, when it doesn't resolve here.
    let rest: Vec<&String> = names
        .iter()
        .filter(|n| {
            !generics.contains(n)
                && !paths
                    .iter()
                    .any(|p| p.rsplit("::").next() == Some(n.as_str()))
                && !in_scope(ftext, fscope, n)
        })
        .collect();
    if !rest.is_empty() {
        let disk = |p: &Path| std::fs::read_to_string(p).ok();
        let mut texts = BTreeMap::new();
        texts.insert(fpath.clone(), ftext.clone());
        let fs = super::model::Fs::with(&disk, &texts);
        let model = super::model::Model::new(&fs, &[fpath.as_path()]);
        if let Some(from) = model.module_at(fpath, *fat) {
            for n in rest {
                if model
                    .resolve(&from, std::slice::from_ref(n), super::model::TYPES)
                    .is_some()
                {
                    continue;
                }
                let found: Vec<super::model::Def> = model
                    .modules()
                    .filter(|(id, _)| id.krate == from.krate)
                    .flat_map(|(id, _)| model.items_of(id))
                    .filter(|d| {
                        d.name == *n
                            && matches!(d.kind, "struct" | "enum" | "union" | "trait" | "type")
                    })
                    .collect();
                if let [d] = found.as_slice()
                    && let Some(p) = model.find_path(&from, d)
                    && !paths.contains(&p)
                {
                    paths.push(p);
                }
            }
        }
    }
    if paths.is_empty() {
        return Vec::new();
    }
    let lines: Vec<String> = paths.iter().map(|p| format!("use {p};")).collect();
    vec![insert_uses(ftext, fscope, &lines)]
}

/// Where `use` lines go in a scope, and their text: after its last `use`,
/// else before its first item (then a blank line), indented as it is.
fn insert_uses(text: &str, scope: Node, lines: &[String]) -> (Range<usize>, String) {
    let mut c = scope.walk();
    let kids: Vec<Node> = scope.named_children(&mut c).collect();
    let line_start = |b: usize| text[..b].rfind('\n').map_or(0, |i| i + 1);
    let indent_of = |b: usize| -> String {
        text[line_start(b)..b]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    };
    if let Some(last) = kids.iter().rev().find(|n| n.kind() == "use_declaration") {
        let indent = indent_of(last.start_byte());
        let at = last.end_byte();
        let added: String = lines.iter().map(|l| format!("\n{indent}{l}")).collect();
        return (at..at, added);
    }
    let first = kids.iter().find(|n| {
        !matches!(n.kind(), "inner_attribute_item")
            && !(n.kind().ends_with("comment") && txt(text, **n).starts_with("//!"))
    });
    match first {
        Some(f) => {
            let at = line_start(f.start_byte());
            let indent = indent_of(f.start_byte());
            let added: String = lines.iter().map(|l| format!("{indent}{l}\n")).collect();
            (at..at, format!("{added}\n"))
        }
        None => {
            let at = scope
                .end_byte()
                .saturating_sub(usize::from(scope.kind() == "declaration_list"));
            (at..at, lines.iter().map(|l| format!("{l}\n")).collect())
        }
    }
}

#[cfg(test)]
mod tests;
