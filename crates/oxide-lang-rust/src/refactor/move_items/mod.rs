//! Move (F6) for Rust items: intellij-rust's `RsMoveTopLevelItemsHandler`,
//! `RsMoveTopLevelItemsProcessor`, `RsMoveCommonProcessor`,
//! `RsMoveConflictsDetector`, `RsMoveRetargetReferencesProcessor`,
//! `RsMoveTraitMethodsProcessor`, `RsMovePathHelper`, `importUtils` and
//! `RsImportOptimizer.optimizeUseItems` (MIT, `../LICENSE-intellij-rust`),
//! ported and modified (D-611): tree-sitter and `model` stand in for the
//! plugin's PSI and its resolve, and the language server finds the
//! references to what moves.
//!
//! In outline, as the plugin's own overview has it:
//! 1. Conflicts: a name the target already has; references, from the
//!    moved items or to them, that won't be visible after the move;
//!    inherent impls and orphan rules across crates.
//! 2. `pub(in …)` widened to what holds both places; items used from
//!    outside the target made `pub`.
//! 3. The items moved, with their comments and attributes.
//! 4. References from the moved items retargeted: `super::` paths
//!    replaced, imports added for what the old module had in scope.
//! 5. References to them retargeted, keeping their style (`foo` stays
//!    `foo` with an import, `m::foo` becomes `n::foo` importing `n`), use
//!    groups split.
//! 6. The touched files' imports tidied: unused ones removed, groups
//!    sorted and unwrapped.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::{Node, Tree};
use oxide_workbench::language::{MoveNode, MoveOutcome, MoveRefs, MoveRequest};

use super::model::{
    Def, Fs, MACROS, ModId, Model, TYPES, UseLeaf, VALUES, Vis, container_node, item_kind, node_at,
    parse, split_path, txt, use_tree,
};

#[cfg(test)]
pub(super) mod harness;
#[cfg(test)]
mod own;
#[cfg(test)]
mod ported;

/// Where the items go: a file's module, or an inline `mod` (its first
/// byte).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    File(PathBuf),
    Inline(PathBuf, usize),
}

/// What Move needs: the items (their first bytes, in one module of
/// `source`), the target, the files, and the references to an item (by
/// its name's byte): each one's file and name's bytes.
pub struct Request<'a> {
    pub source: PathBuf,
    pub items: Vec<usize>,
    pub target: Target,
    pub read: &'a dyn Fn(&Path) -> Option<String>,
    pub refs: &'a MoveRefs<'a>,
    /// Moving files (`ModToMove` of files, D-612): the items are their
    /// modules written inline, placed as `mod x;` declarations are
    /// (`insertModDecl`), whatever they hold. These are the paths, from
    /// the source module, of each file written inline (`["foo"]`,
    /// `["foo", "inner"]`): their imports are tidied only where the move
    /// changed them, as the plugin tidies only the files it touched.
    pub files: Option<Vec<Vec<String>>>,
    /// Whether imports nothing uses are removed (`RsUnusedImportInspection`
    /// enabled, as it is by default; the plugin's file tests run without).
    pub remove_unused: bool,
}

/// The problems found (to confirm), and each changed file's new text.
#[derive(Debug, Default)]
pub struct Outcome {
    pub conflicts: Vec<String>,
    pub files: Vec<(PathBuf, String)>,
}

// ── Which items ────────────────────────────────────────────────────────────

/// Whether an item can move (`canMoveElement`): not a `use`, `extern
/// crate`, `extern` block or `mod x;`, nor a module declaring one.
pub fn movable(item: Node) -> bool {
    match item.kind() {
        "use_declaration"
        | "extern_crate_declaration"
        | "foreign_mod_item"
        | "macro_invocation"
        | "attribute_item"
        | "inner_attribute_item"
        | "line_comment"
        | "block_comment"
        | "empty_statement" => false,
        "mod_item" => item
            .child_by_field_name("body")
            .is_some_and(|b| !declares_mod_file(b)),
        "macro_definition" => false,
        k => k == "impl_item" || item_kind(item).is_some(),
    }
}

fn declares_mod_file(n: Node) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|ch| {
        (ch.kind() == "mod_item" && ch.child_by_field_name("body").is_none())
            || ch
                .child_by_field_name("body")
                .is_some_and(declares_mod_file)
    })
}

/// The items of the module the caret or selection is in: those the
/// selection touches, or the one at each caret (also just after it), as
/// first bytes; and the container's bytes (`collectInitialItems`).
pub fn items_at(text: &str, selections: &[Range<usize>]) -> Vec<usize> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let mut out: Vec<usize> = Vec::new();
    for s in selections {
        if s.is_empty() {
            let mut at = s.start;
            // Just after an item (`fn foo() {}|`): that item.
            let after_item = text[..at].ends_with(|c: char| !c.is_whitespace())
                && (at == text.len() || text[at..].starts_with(char::is_whitespace));
            if at > 0 && after_item {
                at -= 1;
            }
            if let Some(i) = top_item_at(&tree, at) {
                out.push(i.start_byte());
            }
        } else {
            // Whitespace at either end doesn't count (`getElementRange`).
            let a = s.start + (text[s.clone()].len() - text[s.clone()].trim_start().len());
            let b = s.start + text[s.clone()].trim_end().len();
            if a >= b {
                continue;
            }
            let chain_a = container_children(&tree, a);
            let chain_b = container_children(&tree, b - 1);
            let Some((ca, cb)) = chain_a.iter().find_map(|x| {
                chain_b
                    .iter()
                    .find(|y| y.parent().map(|p| p.id()) == x.parent().map(|p| p.id()))
                    .map(|y| (*x, *y))
            }) else {
                continue;
            };
            let Some(pa) = ca.parent() else { continue };
            let mut c = pa.walk();
            for n in pa.named_children(&mut c) {
                if n.start_byte() >= ca.start_byte() && n.end_byte() <= cb.end_byte() && movable(n)
                {
                    out.push(n.start_byte());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The children of modules' containers holding byte `at`, innermost
/// first.
fn container_children(tree: &Tree, at: usize) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut n = tree.root_node().descendant_for_byte_range(at, at);
    while let Some(x) = n {
        let p = x.parent();
        if p.is_some_and(|p| {
            p.kind() == "source_file"
                || (p.kind() == "declaration_list"
                    && p.parent().is_some_and(|g| g.kind() == "mod_item"))
        }) {
            out.push(x);
        }
        n = p;
    }
    out
}

/// The child of a module's container (the file, or an inline module's
/// `{ … }`) at byte `at`: the innermost such container's.
fn container_child_at(tree: &Tree, at: usize) -> Option<Node<'_>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        let p = n.parent()?;
        if p.kind() == "source_file"
            || (p.kind() == "declaration_list"
                && p.parent().is_some_and(|g| g.kind() == "mod_item"))
        {
            return Some(n);
        }
        n = p;
    }
}

/// The item of a module's container at byte `at` (inner items of a
/// function don't count; a module's own items do).
fn top_item_at(tree: &Tree, at: usize) -> Option<Node<'_>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    // Whitespace or a comment between items: the next item.
    let mut best = None;
    loop {
        let p = n.parent();
        let in_container = p.is_some_and(|p| {
            p.kind() == "source_file"
                || (p.kind() == "declaration_list"
                    && p.parent().is_some_and(|g| g.kind() == "mod_item"))
        });
        if in_container
            && (movable(n)
                || matches!(
                    n.kind(),
                    "attribute_item" | "line_comment" | "block_comment"
                ))
        {
            best = Some(n);
            break;
        }
        match p {
            Some(p) => n = p,
            None => break,
        }
    }
    let mut n = best?;
    // An attribute or comment above an item: the item.
    while matches!(
        n.kind(),
        "attribute_item" | "line_comment" | "block_comment"
    ) {
        n = n.next_named_sibling()?;
    }
    movable(n).then_some(n)
}

/// The items of a file's modules (for the dialog): name, kind, first
/// byte, and the module's path.
pub fn items_in_file(text: &str) -> Vec<(String, &'static str, usize)> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut c = tree.root_node().walk();
    for n in tree.root_node().named_children(&mut c) {
        if !movable(n) {
            continue;
        }
        let (name, kind) = describe_item(n, text);
        out.push((name, kind, n.start_byte()));
    }
    out
}

/// An item's name for lists (`impl Trait for Type`), and its kind.
pub fn describe_item(n: Node, text: &str) -> (String, &'static str) {
    if n.kind() == "impl_item" {
        let ty = n
            .child_by_field_name("type")
            .map(|t| txt(text, t))
            .unwrap_or("");
        let name = match n.child_by_field_name("trait") {
            Some(t) => format!("impl {} for {ty}", txt(text, t)),
            None => format!("impl {ty}"),
        };
        return (name, "impl");
    }
    let name = n
        .child_by_field_name("name")
        .map(|x| txt(text, x).to_string())
        .unwrap_or_default();
    (name, item_kind(n).unwrap_or("item"))
}

/// For each item, the impls of the same module that go with it: a
/// struct's or enum's (`impl S`, `impl T for S`), a trait's (`impl T for
/// X`) (`groupImplsByStructOrTrait`).
pub fn related_impls(text: &str, items: &[usize]) -> Vec<(usize, Vec<usize>)> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &at in items {
        let Some(item) = node_at(&tree, at, "") else {
            continue;
        };
        let Some(parent) = item.parent() else {
            continue;
        };
        let Some(name) = item
            .child_by_field_name("name")
            .map(|n| txt(text, n).to_string())
        else {
            continue;
        };
        let kind = item.kind();
        let mut impls = Vec::new();
        let mut c = parent.walk();
        for n in parent.named_children(&mut c) {
            if n.kind() != "impl_item" || items.contains(&n.start_byte()) {
                continue;
            }
            let ty = n
                .child_by_field_name("type")
                .map(|t| super::model::type_path(t, text));
            let tr = n
                .child_by_field_name("trait")
                .map(|t| super::model::type_path(t, text));
            let matches = match kind {
                "struct_item" | "enum_item" | "union_item" => {
                    ty.as_ref().and_then(|t| t.last()) == Some(&name)
                }
                "trait_item" => tr.as_ref().and_then(|t| t.last()) == Some(&name),
                _ => false,
            };
            if matches {
                impls.push(n.start_byte());
            }
        }
        if !impls.is_empty() {
            out.push((at, impls));
        }
    }
    out
}

// ── For the workbench ──────────────────────────────────────────────────────

/// The dialog's rows: the items of the module holding byte `at`, a
/// struct, enum, type or trait grouped with its impls ("struct Foo and
/// impls") first, then the rest (`createMemberSelectionPanel`).
pub fn nodes(text: &str, at: usize) -> Vec<MoveNode> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let container = container_children(&tree, at)
        .first()
        .and_then(|c| c.parent())
        .unwrap_or_else(|| tree.root_node());
    let mut w = container.walk();
    let items: Vec<Node> = container
        .named_children(&mut w)
        .filter(|n| movable(*n))
        .collect();
    let starts: Vec<usize> = items.iter().map(|n| n.start_byte()).collect();
    let groups = related_impls(text, &starts);
    let grouped: Vec<usize> = groups
        .iter()
        .flat_map(|(a, impls)| std::iter::once(*a).chain(impls.iter().copied()))
        .collect();
    let mut out = Vec::new();
    for (a, impls) in &groups {
        let Some(n) = items.iter().find(|n| n.start_byte() == *a) else {
            continue;
        };
        let keyword = match n.kind() {
            "struct_item" => "struct",
            "enum_item" => "enum",
            "type_item" => "type",
            "trait_item" => "trait",
            _ => "item",
        };
        let name = n.child_by_field_name("name").map_or("", |x| txt(text, x));
        let mut children = vec![(label_of(*n, text), *a)];
        for i in impls {
            if let Some(m) = items.iter().find(|m| m.start_byte() == *i) {
                children.push((label_of(*m, text), *i));
            }
        }
        out.push(MoveNode {
            label: format!("{keyword} {name} and impls"),
            at: None,
            children,
        });
    }
    for n in &items {
        if grouped.contains(&n.start_byte()) {
            continue;
        }
        out.push(MoveNode {
            label: label_of(*n, text),
            at: Some(n.start_byte()),
            children: Vec::new(),
        });
    }
    out
}

/// An item as the dialog lists it: `mod name`, else its signature (the
/// text before its body), whitespace collapsed.
fn label_of(n: Node, text: &str) -> String {
    if n.kind() == "mod_item" {
        return format!(
            "mod {}",
            n.child_by_field_name("name").map_or("", |x| txt(text, x))
        );
    }
    let start = first_keyword(n);
    let end = match n.kind() {
        "const_item" | "static_item" => n
            .child_by_field_name("value")
            .map_or(n.end_byte(), |v| v.start_byte()),
        "type_item" => n.end_byte(),
        _ => n
            .child_by_field_name("body")
            .map_or(n.end_byte(), |b| b.start_byte()),
    };
    let s = text[start..end.max(start)]
        .trim()
        .trim_end_matches(['=', ';'])
        .trim();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The byte of an item's name, if it has one.
pub fn name_at(text: &str, at: usize) -> Option<usize> {
    let tree = parse(text)?;
    let n = node_at(&tree, at, "")?;
    n.child_by_field_name("name").map(|x| x.start_byte())
}

/// A new file to move to: the texts making and declaring it.
pub fn new_target(
    path: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
) -> Result<Vec<(PathBuf, String)>, String> {
    create_target(path, read).map(|(_, edits)| edits)
}

/// The workbench's request, into a file.
pub fn plan_request(r: &MoveRequest) -> Result<MoveOutcome, String> {
    let out = plan(&Request {
        source: r.source.clone(),
        items: r.items.clone(),
        target: Target::File(r.target.clone()),
        read: r.read,
        refs: r.refs,
        files: None,
        remove_unused: true,
    })?;
    Ok(MoveOutcome {
        conflicts: out.conflicts,
        files: out.files,
    })
}

// ── Paths in code ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OccKind {
    /// A path in code.
    Path,
    /// A use tree's path (`use a::b;`, `use a::b as c`, a group's prefix).
    Use,
    /// A path in a use group (`use a::{b, c::d}`: `b`, `c::d`).
    UseGroup,
    /// A glob's path (`use a::*`: `a`).
    UseGlob,
    /// An identifier pattern (`Bar1 | Bar2 =>`: a variant, unit struct
    /// or constant, else a binding).
    PatIdent,
    /// In a macro's arguments.
    Macro,
    /// A macro's name (`gen!()`).
    MacroCall,
    /// A derive macro (`#[derive(Deserialize)]`).
    Derive,
}

/// A path: its segments' names and bytes, what a use group puts before
/// it, and where type arguments after its last segment end.
#[derive(Clone, Debug)]
struct Occ {
    file: PathBuf,
    segs: Vec<(String, Range<usize>)>,
    base: Vec<String>,
    args_end: Option<usize>,
    /// Type arguments before the last segment (`Vec::<T>::new`).
    inner_args: bool,
    leading: bool,
    kind: OccKind,
    /// The use declaration's first byte (use kinds).
    use_decl: Option<usize>,
}

impl Occ {
    /// The first `k` segments as a path, normalized.
    fn text(&self, k: usize) -> String {
        let mut s = if self.leading {
            "::".to_string()
        } else {
            String::new()
        };
        s.push_str(
            &self.segs[..k]
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join("::"),
        );
        s
    }

    fn names(&self, k: usize) -> Vec<String> {
        let mut v = self.base.clone();
        if self.leading {
            v.push("::".into());
        }
        v.extend(self.segs[..k].iter().map(|(n, _)| n.clone()));
        v
    }

    fn in_use(&self) -> bool {
        matches!(
            self.kind,
            OccKind::Use | OccKind::UseGroup | OccKind::UseGlob
        )
    }

    fn ns(&self, k: usize) -> u8 {
        if k < self.segs.len() {
            return TYPES;
        }
        match self.kind {
            OccKind::MacroCall | OccKind::Derive => MACROS | TYPES,
            OccKind::Use | OccKind::UseGroup => TYPES | VALUES | MACROS,
            _ => TYPES | VALUES,
        }
    }
}

/// The paths under `node` (not in attributes or `macro_rules!`), with
/// the names bound in each function left out (`locals` says whether a
/// name in a pattern is a constant-like item rather than a binding).
fn occurrences(
    node: Node,
    text: &str,
    file: &Path,
    locals_ok: &dyn Fn(&str, usize) -> bool,
) -> Vec<Occ> {
    let mut out = Vec::new();
    let mut scopes: Vec<HashSet<String>> = Vec::new();
    walk(node, text, file, false, &mut scopes, locals_ok, &mut out);
    out
}

const NAME_PARENTS: &[&str] = &[
    "function_item",
    "function_signature_item",
    "struct_item",
    "enum_item",
    "union_item",
    "trait_item",
    "type_item",
    "const_item",
    "static_item",
    "mod_item",
    "enum_variant",
    "field_declaration",
    "associated_type",
    "macro_definition",
    "const_parameter",
];

const PATTERN_KINDS: &[&str] = &[
    "tuple_pattern",
    "or_pattern",
    "slice_pattern",
    "ref_pattern",
    "mut_pattern",
    "captured_pattern",
    "reference_pattern",
    "match_pattern",
    "closure_parameters",
];

fn walk(
    n: Node,
    text: &str,
    file: &Path,
    in_pat: bool,
    scopes: &mut Vec<HashSet<String>>,
    locals_ok: &dyn Fn(&str, usize) -> bool,
    out: &mut Vec<Occ>,
) {
    match n.kind() {
        // `#[derive(A, b::C)]`: paths to derive macros.
        "attribute_item" => {
            if let Some(a) = n.named_child(0)
                && a.child(0).is_some_and(|p| txt(text, p) == "derive")
                && let Some(args) = a.child_by_field_name("arguments")
            {
                let before = out.len();
                macro_tokens(args, text, file, &[], out);
                for o in &mut out[before..] {
                    o.kind = OccKind::Derive;
                }
            }
            return;
        }
        "inner_attribute_item"
        | "macro_definition"
        | "line_comment"
        | "block_comment"
        | "visibility_modifier"
        | "lifetime"
        | "label"
        | "string_literal"
        | "raw_string_literal"
        | "char_literal"
        | "field_identifier"
        | "shorthand_field_identifier"
        | "primitive_type" => return,
        "use_declaration" => {
            if let Some(arg) = n.child_by_field_name("argument") {
                use_occurrences(arg, text, file, &[], n.start_byte(), false, out);
            }
            return;
        }
        "extern_crate_declaration" | "mod_item" if n.child_by_field_name("body").is_none() => {
            return;
        }
        "macro_invocation" => {
            if let Some(m) = n.child_by_field_name("macro")
                && let Some(mut o) = chain(m, text, file)
            {
                o.kind = OccKind::MacroCall;
                out.push(o);
            }
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                if ch.kind() == "token_tree" {
                    macro_tokens(ch, text, file, scopes, out);
                }
            }
            return;
        }
        "field_expression" => {
            if let Some(v) = n.child_by_field_name("value") {
                walk(v, text, file, false, scopes, locals_ok, out);
            }
            return;
        }
        _ => {}
    }
    // A scope's own names: type parameters, and a function's or closure's
    // bindings.
    let pushes = matches!(
        n.kind(),
        "function_item"
            | "impl_item"
            | "struct_item"
            | "enum_item"
            | "trait_item"
            | "type_item"
            | "union_item"
            | "closure_expression"
            | "function_signature_item"
    );
    if pushes {
        let mut names = HashSet::new();
        if let Some(tp) = n.child_by_field_name("type_parameters") {
            type_params(tp, text, &mut names);
        }
        if matches!(n.kind(), "function_item" | "closure_expression") {
            bindings(n, text, locals_ok, &mut names);
        }
        scopes.push(names);
    }
    if is_chain(n) {
        if let Some(mut o) = chain(n, text, file) {
            let single = o.segs.len() == 1 && !o.leading;
            let local = single && scopes.iter().any(|s| s.contains(&o.segs[0].0));
            if in_pat && n.kind() == "identifier" {
                o.kind = OccKind::PatIdent;
                out.push(o);
            } else if !local {
                out.push(o);
            }
        }
        // Type arguments inside the path.
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            let mut c = x.walk();
            for ch in x.named_children(&mut c) {
                if ch.kind() == "type_arguments" {
                    walk(ch, text, file, false, scopes, locals_ok, out);
                } else if is_chain(ch) || ch.kind() == "generic_type" {
                    stack.push(ch);
                }
            }
        }
        if pushes {
            scopes.pop();
        }
        return;
    }
    let mut c = n.walk();
    let kids: Vec<(Node, Option<&str>)> = {
        let mut v = Vec::new();
        for (i, ch) in n.children(&mut c).enumerate() {
            let _ = i;
            v.push((ch, None));
        }
        v
    };
    for (ch, _) in kids {
        if !ch.is_named() {
            continue;
        }
        let field = field_of(n, ch);
        if field == Some("name") && NAME_PARENTS.contains(&n.kind()) {
            continue;
        }
        if n.kind() == "type_parameters" || n.kind() == "lifetime_parameter" {
            // Bounds are paths; the parameters' names aren't.
            if ch.kind() == "type_identifier" {
                continue;
            }
        }
        if n.kind() == "constrained_type_parameter" && field == Some("left") {
            continue;
        }
        if n.kind() == "optional_type_parameter" && field == Some("name") {
            continue;
        }
        if n.kind() == "type_binding" && field == Some("name") {
            continue;
        }
        let pat = match (n.kind(), field) {
            ("let_declaration", Some("pattern"))
            | ("parameter", Some("pattern"))
            | ("for_expression", Some("pattern"))
            | ("let_condition", Some("pattern"))
            | ("field_pattern", Some("pattern"))
            | ("closure_parameters", _) => true,
            ("tuple_struct_pattern", Some("type")) | ("struct_pattern", Some("type")) => false,
            ("tuple_struct_pattern", _) => true,
            (k, _) if PATTERN_KINDS.contains(&k) => true,
            ("match_arm", Some("pattern")) => true,
            _ => in_pat && !matches!(n.kind(), "range_pattern"),
        };
        walk(ch, text, file, pat, scopes, locals_ok, out);
    }
    if pushes {
        scopes.pop();
    }
}

fn field_of<'t>(parent: Node<'t>, child: Node<'t>) -> Option<&'t str> {
    let mut c = parent.walk();
    let mut ok = c.goto_first_child();
    while ok {
        if c.node().id() == child.id() {
            return c.field_name();
        }
        ok = c.goto_next_sibling();
    }
    None
}

fn type_params(tp: Node, text: &str, out: &mut HashSet<String>) {
    let mut c = tp.walk();
    for p in tp.named_children(&mut c) {
        match p.kind() {
            "type_identifier" => {
                out.insert(txt(text, p).to_string());
            }
            "constrained_type_parameter" | "optional_type_parameter" => {
                if let Some(l) = p
                    .child_by_field_name("left")
                    .or_else(|| p.child_by_field_name("name"))
                {
                    out.insert(txt(text, l).to_string());
                }
            }
            "type_parameter" => {
                if let Some(l) = p.child_by_field_name("name") {
                    out.insert(txt(text, l).to_string());
                }
            }
            "const_parameter" => {
                if let Some(l) = p.child_by_field_name("name") {
                    out.insert(txt(text, l).to_string());
                }
            }
            _ => {}
        }
    }
}

/// The names patterns bind in a function or closure (not constant-like
/// items they name).
fn bindings(
    f: Node,
    text: &str,
    locals_ok: &dyn Fn(&str, usize) -> bool,
    out: &mut HashSet<String>,
) {
    fn pats(
        n: Node,
        text: &str,
        in_pat: bool,
        ok: &dyn Fn(&str, usize) -> bool,
        out: &mut HashSet<String>,
    ) {
        if n.kind() == "identifier" && in_pat {
            let name = txt(text, n);
            if !ok(name, n.start_byte()) {
                out.insert(name.to_string());
            }
            return;
        }
        if matches!(
            n.kind(),
            "function_item" | "closure_expression" | "mod_item" | "impl_item" | "trait_item"
        ) && !in_pat
        {
            // Their own scopes (a closure's are added when it's walked).
        }
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            if !ch.is_named() {
                continue;
            }
            let field = field_of(n, ch);
            let p = match (n.kind(), field) {
                ("let_declaration", Some("pattern"))
                | ("parameter", Some("pattern"))
                | ("for_expression", Some("pattern"))
                | ("let_condition", Some("pattern"))
                | ("field_pattern", Some("pattern"))
                | ("match_arm", Some("pattern"))
                | ("closure_parameters", _) => true,
                ("tuple_struct_pattern", Some("type")) | ("struct_pattern", Some("type")) => false,
                (k, _) if PATTERN_KINDS.contains(&k) => true,
                ("tuple_struct_pattern", _) => true,
                _ => in_pat,
            };
            if n.kind() == "field_pattern" && ch.kind() == "shorthand_field_identifier" {
                out.insert(txt(text, ch).to_string());
                continue;
            }
            pats(ch, text, p, ok, out);
        }
    }
    pats(f, text, false, locals_ok, out);
}

fn is_chain(n: Node) -> bool {
    matches!(
        n.kind(),
        "identifier"
            | "type_identifier"
            | "scoped_identifier"
            | "scoped_type_identifier"
            | "generic_type"
            | "generic_function"
            | "generic_type_with_turbofish"
            | "crate"
            | "super"
    )
}

/// A path node's segments.
fn chain(n: Node, text: &str, file: &Path) -> Option<Occ> {
    let mut o = Occ {
        file: file.to_path_buf(),
        segs: Vec::new(),
        base: Vec::new(),
        args_end: None,
        inner_args: false,
        leading: false,
        kind: OccKind::Path,
        use_decl: None,
    };
    fn go(n: Node, text: &str, o: &mut Occ) -> Option<()> {
        match n.kind() {
            "identifier" | "type_identifier" | "crate" | "super" | "self" | "metavariable" => {
                o.segs.push((txt(text, n).to_string(), n.byte_range()));
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                match n.child_by_field_name("path") {
                    Some(p) => {
                        go(p, text, o)?;
                        if o.args_end.take().is_some() {
                            o.inner_args = true;
                        }
                    }
                    None => {
                        if txt(text, n).starts_with("::") {
                            o.leading = true;
                        }
                    }
                }
                let name = n.child_by_field_name("name")?;
                o.segs
                    .push((txt(text, name).to_string(), name.byte_range()));
            }
            "generic_type" | "generic_type_with_turbofish" => {
                go(n.child_by_field_name("type")?, text, o)?;
                o.args_end = Some(n.end_byte());
            }
            "generic_function" => {
                let f = n.child_by_field_name("function")?;
                if f.kind() == "field_expression" {
                    return None;
                }
                go(f, text, o)?;
                o.args_end = Some(n.end_byte());
            }
            _ => return None,
        }
        Some(())
    }
    go(n, text, &mut o)?;
    (!o.segs.is_empty()).then_some(o)
}

/// The paths of a use tree.
fn use_occurrences(
    n: Node,
    text: &str,
    file: &Path,
    base: &[String],
    decl: usize,
    in_group: bool,
    out: &mut Vec<Occ>,
) {
    let kind = if in_group {
        OccKind::UseGroup
    } else {
        OccKind::Use
    };
    let push = |p: Node, kind: OccKind, out: &mut Vec<Occ>| {
        if let Some(mut o) = chain(p, text, file) {
            o.kind = kind;
            o.base = base.to_vec();
            o.use_decl = Some(decl);
            out.push(o);
        }
    };
    match n.kind() {
        "use_as_clause" => {
            if let Some(p) = n.child_by_field_name("path") {
                push(p, kind, out);
            }
        }
        "use_list" => {
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                use_occurrences(ch, text, file, base, decl, true, out);
            }
        }
        "scoped_use_list" => {
            let mut prefix = base.to_vec();
            if let Some(p) = n.child_by_field_name("path") {
                push(p, kind, out);
                prefix.extend(split_path(txt(text, p)));
            } else if txt(text, n).starts_with("::") {
                prefix.push("::".into());
            }
            if let Some(l) = n.child_by_field_name("list") {
                use_occurrences(l, text, file, &prefix, decl, true, out);
            }
        }
        "use_wildcard" => {
            let mut c = n.walk();
            if let Some(p) = n
                .named_children(&mut c)
                .find(|x| is_chain(*x) || x.kind() == "self")
            {
                push(p, OccKind::UseGlob, out);
            }
        }
        "self" => {}
        _ => push(n, kind, out),
    }
}

/// Paths in a macro's tokens: `a`, `a::b` runs of identifiers.
fn macro_tokens(tt: Node, text: &str, file: &Path, scopes: &[HashSet<String>], out: &mut Vec<Occ>) {
    let mut c = tt.walk();
    let kids: Vec<Node> = tt.children(&mut c).collect();
    let mut i = 0;
    while i < kids.len() {
        let k = kids[i];
        if k.kind() == "token_tree" {
            macro_tokens(k, text, file, scopes, out);
            i += 1;
            continue;
        }
        if matches!(k.kind(), "identifier" | "crate" | "super") {
            // Not a field or method (`.x`) or a named argument (`x =`).
            let after_dot = i > 0 && txt(text, kids[i - 1]) == ".";
            let mut segs = vec![(txt(text, k).to_string(), k.byte_range())];
            let mut j = i + 1;
            while j + 1 < kids.len()
                && txt(text, kids[j]) == "::"
                && kids[j + 1].kind() == "identifier"
            {
                segs.push((txt(text, kids[j + 1]).to_string(), kids[j + 1].byte_range()));
                j += 2;
            }
            let local = segs.len() == 1 && scopes.iter().any(|s| s.contains(&segs[0].0));
            if !after_dot && !local {
                out.push(Occ {
                    file: file.to_path_buf(),
                    segs,
                    base: Vec::new(),
                    args_end: None,
                    inner_args: false,
                    leading: false,
                    kind: OccKind::Macro,
                    use_decl: None,
                });
            }
            i = j;
            continue;
        }
        i += 1;
    }
}

/// Method calls (`x.m()`), field accesses and the fields of struct
/// literals and patterns under `node`: (name, byte, what kind, the
/// struct's path if written).
#[derive(Clone, Debug)]
struct Member {
    name: String,
    at: usize,
    kind: MemberKind,
    /// A literal's or pattern's struct path, as written.
    owner: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemberKind {
    Method,
    Field,
    /// A tuple struct's fields, all of them (`Foo(_)`).
    TupleFields,
}

fn members(node: Node, text: &str, skip: &dyn Fn(Node) -> bool) -> Vec<Member> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if skip(n) {
            continue;
        }
        match n.kind() {
            "call_expression" => {
                if let Some(f) = n.child_by_field_name("function")
                    && f.kind() == "field_expression"
                    && let Some(m) = f.child_by_field_name("field")
                {
                    out.push(Member {
                        name: txt(text, m).to_string(),
                        at: m.start_byte(),
                        kind: MemberKind::Method,
                        owner: None,
                    });
                    if let Some(v) = f.child_by_field_name("value") {
                        stack.push(v);
                    }
                    if let Some(a) = n.child_by_field_name("arguments") {
                        stack.push(a);
                    }
                    continue;
                }
            }
            "field_expression" => {
                if let Some(m) = n.child_by_field_name("field")
                    && m.kind() == "field_identifier"
                {
                    // `a.field` with `a: T` a parameter or a typed `let`:
                    // `T`'s field (the plugin knows every type; this,
                    // only these).
                    let owner = n
                        .child_by_field_name("value")
                        .filter(|v| v.kind() == "identifier")
                        .and_then(|v| binding_type(v, txt(text, v), text));
                    out.push(Member {
                        name: txt(text, m).to_string(),
                        at: m.start_byte(),
                        kind: MemberKind::Field,
                        owner,
                    });
                }
            }
            "struct_expression" | "struct_pattern" => {
                let owner = n
                    .child_by_field_name("name")
                    .or_else(|| n.child_by_field_name("type"))
                    .map(|t| super::model::type_path(t, text));
                let mut s = vec![n];
                while let Some(x) = s.pop() {
                    let mut c = x.walk();
                    for ch in x.named_children(&mut c) {
                        match ch.kind() {
                            "field_initializer" | "field_pattern" => {
                                if let Some(f) = ch
                                    .child_by_field_name("field")
                                    .or_else(|| ch.child_by_field_name("name"))
                                {
                                    out.push(Member {
                                        name: txt(text, f).to_string(),
                                        at: f.start_byte(),
                                        kind: MemberKind::Field,
                                        owner: owner.clone(),
                                    });
                                }
                            }
                            "shorthand_field_initializer" => {
                                out.push(Member {
                                    name: txt(text, ch).to_string(),
                                    at: ch.start_byte(),
                                    kind: MemberKind::Field,
                                    owner: owner.clone(),
                                });
                            }
                            "field_initializer_list" => s.push(ch),
                            _ => {}
                        }
                    }
                }
            }
            "tuple_struct_pattern" => {
                if let Some(t) = n.child_by_field_name("type") {
                    out.push(Member {
                        name: String::new(),
                        at: t.start_byte(),
                        kind: MemberKind::TupleFields,
                        owner: Some(super::model::type_path(t, text)),
                    });
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            stack.push(ch);
        }
    }
    out
}

/// The type path written for binding `name` used at `at`: a parameter
/// of the function around it, or a `let name: T` before it there.
fn binding_type(at: Node, name: &str, text: &str) -> Option<Vec<String>> {
    let mut n = at.parent();
    while let Some(x) = n {
        if matches!(x.kind(), "function_item" | "closure_expression") {
            let params = x.child_by_field_name("parameters")?;
            let mut c = params.walk();
            for p in params.named_children(&mut c) {
                if p.kind() == "parameter"
                    && p.child_by_field_name("pattern")
                        .is_some_and(|pt| pt.kind() == "identifier" && txt(text, pt) == name)
                    && let Some(t) = p.child_by_field_name("type")
                {
                    return Some(super::model::type_path(t, text));
                }
            }
            if x.kind() == "function_item" {
                return None;
            }
        }
        if x.kind() == "block" {
            let mut c = x.walk();
            for s in x.named_children(&mut c) {
                if s.start_byte() >= at.start_byte() {
                    break;
                }
                if s.kind() == "let_declaration"
                    && s.child_by_field_name("pattern")
                        .is_some_and(|pt| pt.kind() == "identifier" && txt(text, pt) == name)
                    && let Some(t) = s.child_by_field_name("type")
                {
                    return Some(super::model::type_path(t, text));
                }
            }
        }
        n = x.parent();
    }
    None
}

// ── Texts being changed ────────────────────────────────────────────────────

/// The files' texts as the change goes, and byte ranges in them kept in
/// place across edits.
struct Doc {
    texts: BTreeMap<PathBuf, String>,
    marks: Vec<(PathBuf, Range<usize>)>,
    touched: BTreeSet<PathBuf>,
}

impl Doc {
    fn text(&self, p: &Path) -> &str {
        self.texts.get(p).map_or("", String::as_str)
    }

    fn mark(&mut self, p: &Path, r: Range<usize>) -> usize {
        self.marks.push((p.to_path_buf(), r));
        self.marks.len() - 1
    }

    fn at(&self, m: usize) -> (PathBuf, Range<usize>) {
        self.marks[m].clone()
    }

    fn edit(&mut self, p: &Path, r: Range<usize>, new: &str) {
        let Some(t) = self.texts.get_mut(p) else {
            return;
        };
        if r.end > t.len() || r.start > r.end {
            return;
        }
        t.replace_range(r.clone(), new);
        self.touched.insert(p.to_path_buf());
        let delta = new.len() as isize - r.len() as isize;
        let sh = |x: usize| (x as isize + delta).max(0) as usize;
        for (f, m) in &mut self.marks {
            if f != p {
                continue;
            }
            if m.start >= r.end {
                *m = sh(m.start)..sh(m.end);
            } else if m.end <= r.start {
                if m.end == r.start && m.start == m.end && r.is_empty() {
                    // An insertion at a point: the point stays before.
                }
            } else if m.start <= r.start && m.end >= r.end {
                m.end = sh(m.end);
            } else if r.start <= m.start && r.end >= m.end {
                // Replaced: the replacement.
                *m = r.start..r.start + new.len();
            } else if m.start < r.start {
                m.end = r.start + new.len();
            } else {
                *m = r.start..sh(m.end);
            }
        }
    }
}

// ── The plan ───────────────────────────────────────────────────────────────

/// A reference to retarget (`RsMoveReferenceInfo`): the path (a mark per
/// segment of its occurrence), how many segments are the path, what it
/// names, and its new path.
#[derive(Clone, Debug)]
struct RefInfo {
    occ: Occ,
    marks: Vec<usize>,
    k: usize,
    target: Def,
    /// What the reference itself names (a moved module, where `target` is
    /// what's in it).
    orig_target: Def,
    accessible: Option<String>,
    fallback: Option<String>,
    force_direct: bool,
    /// Its module, before the move.
    module_before: ModId,
}

impl RefInfo {
    fn new_path(&self) -> Option<&String> {
        self.accessible.as_ref().or(self.fallback.as_ref())
    }
}

struct Mover<'a> {
    m0: Model<'a>,
    source_file: PathBuf,
    source: ModId,
    target: ModId,
    target_file: PathBuf,
    /// The items: first bytes, kinds, and defs (impls have none).
    items: Vec<(usize, Option<Def>)>,
    conflicts: Vec<String>,
    make_public: Vec<usize>,
    /// Files moving: see `Request::files`.
    files: Option<Vec<Vec<String>>>,
    remove_unused: bool,
}

pub fn plan(req: &Request) -> Result<Outcome, String> {
    let fs0 = Fs::new(req.read);
    let target_file = match &req.target {
        Target::File(p) | Target::Inline(p, _) => p.clone(),
    };
    let m0 = Model::new(&fs0, &[&req.source, &target_file]);
    let src0 = fs0.get(&req.source).ok_or("Can't read the file")?;
    let first = *req.items.first().ok_or("Nothing to move")?;
    let source = m0
        .module_at(&req.source, first)
        .ok_or("The file isn't in a crate")?;
    let target = match &req.target {
        Target::File(p) => m0.module_of_file(p),
        Target::Inline(p, at) => {
            let s = fs0.get(p).ok_or("Can't read the target")?;
            let n = node_at(&s.tree, *at, "mod_item").ok_or("No module there")?;
            let body = n.child_by_field_name("body").ok_or("No module there")?;
            m0.module_at(p, body.start_byte() + 1)
        }
    }
    .ok_or("The target isn't a module of the crate")?;
    if target == source {
        return Err("Source and destination modules should be different".into());
    }
    let mut items = Vec::new();
    for &at in &req.items {
        let n = node_at(&src0.tree, at, "")
            .or_else(|| node_at(&src0.tree, at, "impl_item"))
            .ok_or("No item there")?;
        if req.files.is_none() && !movable(n) {
            return Err("Can't move this item".into());
        }
        if m0.module_at(&req.source, at).as_ref() != Some(&source) {
            return Err("Items to move must be in one module".into());
        }
        items.push((at, m0.def_of_item(n, &src0.text, &req.source, &source)));
    }
    items.sort_by_key(|(a, _)| *a);
    let mut mv = Mover {
        m0,
        source_file: req.source.clone(),
        source,
        target,
        target_file,
        items,
        conflicts: Vec::new(),
        make_public: Vec::new(),
        files: req.files.clone(),
        remove_unused: req.remove_unused,
    };
    mv.run(req)
}

/// The kinds of items one-line runs keep without blank lines between.
fn one_line(kind: &str) -> bool {
    matches!(
        kind,
        "use_declaration" | "const_item" | "static_item" | "type_item" | "extern_crate_declaration"
    ) || kind == "mod_decl"
}

impl<'a> Mover<'a> {
    fn item_ranges(&self) -> Vec<Range<usize>> {
        let Some(src) = self.m0.fs.get(&self.source_file) else {
            return Vec::new();
        };
        self.items
            .iter()
            .filter_map(|(at, _)| {
                let n =
                    node_at(&src.tree, *at, "").or_else(|| node_at(&src.tree, *at, "impl_item"))?;
                Some(n.byte_range())
            })
            .collect()
    }

    /// Whether byte `at` of `file` is in a moved item.
    fn inside_moved(&self, file: &Path, at: usize) -> bool {
        file == self.source_file
            && self
                .item_ranges()
                .iter()
                .any(|r| r.start <= at && at < r.end)
    }

    /// Whether `d` is a moved item or inside one.
    fn def_inside_moved(&self, d: &Def) -> bool {
        d.file == self.source_file && self.inside_moved(&d.file, d.start)
            || self
                .moved_mods()
                .iter()
                .any(|m| d.module.within(m) || d.as_mod.as_ref().is_some_and(|x| x.within(m)))
    }

    fn moved_mods(&self) -> Vec<ModId> {
        self.items
            .iter()
            .filter_map(|(_, d)| d.as_ref().and_then(|d| d.as_mod.clone()))
            .collect()
    }

    fn describe(&self, d: &Def) -> String {
        let kind = match d.kind {
            "fn" => "function",
            "mod" | "crate" => "module",
            "variant" => "enum variant",
            "const" => "constant",
            "type" => "type alias",
            k => k,
        };
        let path = self
            .m0
            .path_in_crate(d, d.module.krate)
            .map(|p| p.replacen("crate", &self.m0.crates[d.module.krate].name, 1))
            .unwrap_or_else(|| d.name.clone());
        format!("{kind} {path}")
    }

    fn describe_mod(&self, m: &ModId) -> String {
        let mut p = vec![self.m0.crates[m.krate].name.clone()];
        p.extend(m.path.iter().cloned());
        format!("module {}", p.join("::"))
    }

    fn visibility_conflict(&self, from: &ModId, target: &Def) -> String {
        let s = format!(
            "{} uses {} which will be inaccessible after move",
            self.describe_mod(from),
            self.describe(target)
        );
        let mut c = s.chars();
        c.next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or(s)
    }

    fn run(&mut self, req: &Request) -> Result<Outcome, String> {
        let src0 = self
            .m0
            .fs
            .get(&self.source_file)
            .ok_or("Can't read the file")?;
        let text0 = src0.text.clone();
        // ── 1. Conflicts: names the target has already.
        let existing = self.m0.items_of(&self.target);
        for (_, d) in &self.items {
            let Some(d) = d else { continue };
            for e in &existing {
                if e.name == d.name && e.ns & d.ns != 0 {
                    self.conflicts.push(format!(
                        "Target file already contains item with name {}",
                        d.name
                    ));
                }
            }
        }
        // ── References from the moved items (`collectOutsideReferences`).
        let ranges = self.item_ranges();
        let mut outside: Vec<RefInfo> = Vec::new();
        let mut doc = Doc {
            texts: BTreeMap::new(),
            marks: Vec::new(),
            touched: BTreeSet::new(),
        };
        let consty = |m: &Model, file: &Path, name: &str, at: usize| -> bool {
            let Some(md) = m.module_at(file, at) else {
                return false;
            };
            m.resolve(&md, &[name.to_string()], VALUES)
                .is_some_and(|d| {
                    matches!(d.kind, "variant" | "const" | "static")
                        || (d.kind == "struct" && d.ns & VALUES != 0)
                })
        };
        let mut item_occs: Vec<Occ> = Vec::new();
        for r in &ranges {
            let Some(n) = node_at(&src0.tree, r.start, "")
                .or_else(|| node_at(&src0.tree, r.start, "impl_item"))
            else {
                continue;
            };
            let ok = |name: &str, at: usize| consty(&self.m0, &self.source_file, name, at);
            item_occs.extend(occurrences(n, &text0, &self.source_file, &ok));
            // Its attributes above it (siblings in the tree): derives.
            let span = item_span(n, &text0);
            let mut prev = n.prev_named_sibling();
            while let Some(p) = prev {
                if p.start_byte() < span.start {
                    break;
                }
                item_occs.extend(occurrences(p, &text0, &self.source_file, &ok));
                prev = p.prev_named_sibling();
            }
        }
        for o in &item_occs {
            let Some(md) = self.m0.module_at(&o.file, o.segs[0].1.start) else {
                continue;
            };
            if o.kind == OccKind::UseGroup {
                continue;
            }
            if o.kind == OccKind::PatIdent {
                let Some(t) = self.res0(o, &md, 1, VALUES) else {
                    continue;
                };
                if !(matches!(t.kind, "variant" | "const" | "static")
                    || (t.kind == "struct" && t.ns & VALUES != 0))
                {
                    continue;
                }
                if self.def_inside_moved(&t) {
                    continue;
                }
                if let Some(info) = self.outside_info(&mut doc, o, 1, &md, t) {
                    outside.push(info);
                }
                continue;
            }
            for k in 1..=o.segs.len() {
                let first = o.segs[0].0.as_str();
                let absolute = self.is_absolute(o, &md);
                if md != self.source && !absolute && first != "super" {
                    continue;
                }
                if matches!(first, "self" | "Self") {
                    continue;
                }
                let Some(t) = self.res0(o, &md, k, o.ns(k)) else {
                    continue;
                };
                if !self.simple(o, k, &md, &t) {
                    continue;
                }
                if o.kind == OccKind::MacroCall && t.module.krate == self.source.krate {
                    // `checkMacroCallPath`: the same crate's macros aren't
                    // retargeted.
                    continue;
                }
                if self.def_inside_moved(&t) {
                    continue;
                }
                if let Some(info) = self.outside_info(&mut doc, o, k, &md, t) {
                    outside.push(info);
                }
            }
        }
        // ── References to the moved items (`preprocessInsideReferences`).
        let mut inside: Vec<RefInfo> = Vec::new();
        let mut occ_cache: BTreeMap<PathBuf, Vec<Occ>> = BTreeMap::new();
        let mut seen: HashSet<(PathBuf, usize)> = HashSet::new();
        for (_, d) in self.items.clone() {
            let Some(d) = d else { continue };
            for (file, r) in (req.refs)(&d.file, d.name_at) {
                if !seen.insert((file.clone(), r.start)) {
                    continue;
                }
                let occs = occ_cache.entry(file.clone()).or_insert_with(|| {
                    let Some(s) = self.m0.fs.get(&file) else {
                        return Vec::new();
                    };
                    let ok = |name: &str, at: usize| consty(&self.m0, &file, name, at);
                    occurrences(s.tree.root_node(), &s.text, &file, &ok)
                });
                let Some((o, k)) = occs.iter().find_map(|o| {
                    o.segs
                        .iter()
                        .position(|(_, sr)| sr.start == r.start)
                        .map(|i| (o.clone(), i + 1))
                }) else {
                    continue;
                };
                if matches!(
                    o.segs[k - 1].0.as_str(),
                    "self" | "super" | "crate" | "Self"
                ) {
                    continue;
                }
                let Some(md) = self.m0.module_at(&file, r.start) else {
                    continue;
                };
                // The declaration's own name isn't a reference.
                if file == d.file && r.start == d.name_at {
                    continue;
                }
                if let Some(info) = self.inside_info(&mut doc, &o, k, &md, d.clone()) {
                    inside.push(info);
                }
            }
        }
        // Indirect: a moved item's paths to something inside a moved
        // module (`use foo1::func;` … `func()`).
        for o in &item_occs {
            if o.segs.len() != 1 || o.kind == OccKind::UseGroup {
                continue;
            }
            let Some(md) = self.m0.module_at(&o.file, o.segs[0].1.start) else {
                continue;
            };
            if md != self.source {
                continue;
            }
            let Some(t) = self.res0(o, &md, 1, o.ns(1)) else {
                continue;
            };
            if self.items.iter().any(|(_, d)| d.as_ref() == Some(&t)) || !self.def_inside_moved(&t)
            {
                continue;
            }
            if let Some(info) = self.inside_info(&mut doc, o, 1, &md, t) {
                inside.push(info);
            }
        }
        // ── Trait methods: what the moved code calls through a trait
        // the target must import, and what the rest calls of moved traits.
        let trait_outside = self.trait_refs_outside(&src0.tree, &text0, &ranges);
        let trait_inside = self.trait_refs_inside(&src0.tree, &text0, &ranges);
        // Their places, marked to follow the move.
        let mut trait_imports: Vec<(usize, String, bool)> = Vec::new();
        for (list, outside_ref) in [(&trait_outside, true), (&trait_inside, false)] {
            for (_, x) in list.iter() {
                if let Some((at, p)) = x {
                    trait_imports.push((
                        doc.mark(&self.source_file, *at..*at),
                        p.clone(),
                        outside_ref,
                    ));
                }
            }
        }
        // ── Visibility (`RsMoveConflictsDetector`).
        for info in &inside {
            let self_ref = self.inside_moved(&info.occ.file, info.occ.segs[0].1.start);
            if !self_ref && !info.module_before.within(&self.target) {
                let item = self
                    .items
                    .iter()
                    .find(|(_, d)| d.as_ref() == Some(&info.orig_target))
                    .map(|(a, _)| *a);
                // A module inside a moved one: its declaration.
                let item = item.or_else(|| {
                    if !self.def_inside_moved(&info.target) {
                        return None;
                    }
                    None
                });
                if let Some(a) = item
                    && !self.make_public.contains(&a)
                {
                    self.make_public.push(a);
                }
            }
        }
        for info in outside.iter() {
            if !self.accessible_ok(info, &self.target) {
                let c = self.visibility_conflict(&info.module_before, &info.target);
                self.conflicts.push(c);
            }
        }
        for info in inside.iter() {
            if info.accessible.is_none() || !self.accessible_ok(info, &info.module_before) {
                let c = self.visibility_conflict(&info.module_before, &info.target);
                self.conflicts.push(c);
            }
        }
        self.private_members_inside(&src0.tree, &text0, &ranges);
        self.private_members_outside(&src0.tree, &text0, &ranges);
        self.check_impls(&src0.tree, &text0);
        for (desc, ok) in trait_outside.iter().chain(trait_inside.iter()) {
            if ok.is_none() {
                self.conflicts.push(desc.clone());
            }
        }
        // ── 2.–3. The move.
        doc.texts.insert(self.source_file.clone(), text0.clone());
        if self.target_file != self.source_file {
            let t = self
                .m0
                .fs
                .get(&self.target_file)
                .map(|s| s.text.clone())
                .unwrap_or_default();
            doc.texts.insert(self.target_file.clone(), t);
        }
        for info in outside.iter().chain(inside.iter()) {
            if !doc.texts.contains_key(&info.occ.file) {
                let t = self
                    .m0
                    .fs
                    .get(&info.occ.file)
                    .map(|s| s.text.clone())
                    .unwrap_or_default();
                doc.texts.insert(info.occ.file.clone(), t);
            }
        }
        self.move_items(&mut doc, &src0.tree, &text0)?;
        // ── 4.–5. Retargeting, against the files as moved.
        let read = req.read;
        let fs1 = Fs::with(read, &doc.texts);
        let m1 = Model::new(&fs1, &[&self.source_file, &self.target_file]);
        let synced = doc.texts.clone();
        let mut files_to_optimize: BTreeSet<PathBuf> =
            [self.source_file.clone(), self.target_file.clone()].into();
        let mut r = Retarget {
            mv: self,
            fs1: &fs1,
            m1,
            synced,
            doc,
            optimize: &mut files_to_optimize,
            optimize_at: Vec::new(),
        };
        for direct in [true, false] {
            for info in outside
                .iter()
                .filter(|i| (i.occ.in_use() || i.force_direct) == direct)
            {
                r.retarget(info);
            }
        }
        for (mark, p, outside_ref) in &trait_imports {
            r.add_trait_import(*mark, p, *outside_ref);
        }
        inside.sort_by_key(|i| {
            (
                i.module_before.clone(),
                i.occ.file.clone(),
                i.occ.segs[0].1.start,
            )
        });
        for direct in [true, false] {
            for info in inside
                .iter()
                .filter(|i| (i.occ.in_use() || i.force_direct) == direct)
            {
                r.retarget(info);
            }
        }
        // Files moving: the files (written inline) where imports changed.
        let mut touched: BTreeSet<Vec<String>> = BTreeSet::new();
        if let Some(inlined) = &self.files {
            for &m in &r.optimize_at {
                let (f, at) = r.doc.at(m);
                if let Some(md) = r.module_now(&f, at.start)
                    && let Some(l) = inlined_file(inlined, &self.target, &md)
                {
                    touched.insert(l);
                }
            }
        }
        let mut doc = r.doc;
        // In a moved file nothing is tidied unless the move touched it;
        // nor are its empty modules closed.
        let target = self.target.clone();
        let inlined = self.files.clone();
        let skip_imports = |m: &ModId| {
            inlined
                .as_ref()
                .is_some_and(|l| inlined_file(l, &target, m).is_some_and(|f| !touched.contains(&f)))
        };
        let skip_close = |m: &ModId| {
            inlined
                .as_ref()
                .is_some_and(|l| inlined_file(l, &target, m).is_some())
        };
        // ── 6. Imports tidied, emptied modules closed up.
        for f in files_to_optimize.iter() {
            if let Some(t) = doc.texts.get(f).cloned() {
                let t2 =
                    optimize_use_items(&t, f, read, &doc.texts, &skip_imports, self.remove_unused);
                let t3 = if self.files.is_some() {
                    close_empty_modules_except(&t2, f, read, &doc.texts, &skip_close)
                } else {
                    close_empty_modules(&t2)
                };
                if t3 != t {
                    doc.texts.insert(f.clone(), t3);
                    doc.touched.insert(f.clone());
                }
            }
        }
        let mut files = Vec::new();
        for f in &doc.touched {
            let new = doc.texts[f].clone();
            let old = (req.read)(f).unwrap_or_default();
            if new != old {
                files.push((f.clone(), new));
            }
        }
        let mut conflicts = Vec::new();
        for c in std::mem::take(&mut self.conflicts) {
            if !conflicts.contains(&c) {
                conflicts.push(c);
            }
        }
        Ok(Outcome { conflicts, files })
    }

    /// What the first `k` segments of an occurrence name, before the move
    /// (the blocks around it first).
    fn res0(&self, o: &Occ, md: &ModId, k: usize, ns: u8) -> Option<Def> {
        let src = self.m0.fs.get(&o.file)?;
        self.m0.resolve_at(
            md,
            (&o.file, &src.text, &src.tree),
            o.segs[0].1.start,
            &o.names(k),
            ns,
        )
    }

    /// `isAbsolute`: `::a`, `crate::a`, or a crate's name first.
    fn is_absolute(&self, o: &Occ, md: &ModId) -> bool {
        if o.leading || !o.base.is_empty() && o.base[0] == "::" {
            return true;
        }
        let first = o.base.first().unwrap_or(&o.segs[0].0);
        if first == "super" || first == "self" {
            return false;
        }
        if first == "crate" {
            return true;
        }
        let src = self.m0.fs.get(&o.file);
        let at = o.segs[0].1.start;
        match src {
            Some(src) => self.m0.resolve_at(
                md,
                (&o.file, &src.text, &src.tree),
                at,
                std::slice::from_ref(first),
                TYPES,
            ),
            None => self.m0.resolve(md, std::slice::from_ref(first), TYPES),
        }
        .is_some_and(|d| d.kind == "crate")
    }

    /// `isSimplePath`: what it names isn't a module continued by more
    /// path, and everything before its last segment is a module.
    fn simple(&self, o: &Occ, k: usize, md: &ModId, t: &Def) -> bool {
        if o.inner_args && k == o.segs.len() {
            return false;
        }
        if t.as_mod.is_some() && k < o.segs.len() {
            return false;
        }
        for j in 1..k {
            match self.res0(o, md, j, TYPES) {
                Some(d) if d.as_mod.is_some() => {}
                _ => return false,
            }
        }
        true
    }

    fn track(&self, doc: &mut Doc, o: &Occ) -> Vec<usize> {
        o.segs
            .iter()
            .map(|(_, r)| doc.mark(&o.file, r.clone()))
            .collect()
    }

    /// `createOutsideReferenceInfo`.
    fn outside_info(
        &self,
        doc: &mut Doc,
        o: &Occ,
        k: usize,
        md: &ModId,
        t: Def,
    ) -> Option<RefInfo> {
        let marks = self.track(doc, o);
        let mk = |acc: Option<String>, fb: Option<String>, force: bool| RefInfo {
            occ: o.clone(),
            marks: marks.clone(),
            k,
            target: t.clone(),
            orig_target: t.clone(),
            accessible: acc,
            fallback: fb,
            force_direct: force,
            module_before: md.clone(),
        };
        if *md == self.source && t.module == self.target && t.as_mod.as_ref() != Some(&self.target)
        {
            return Some(mk(Some(t.name.clone()), Some(t.name.clone()), true));
        }
        if self.is_absolute(o, md) {
            let base = self.m0.resolve(md, &o.names(1), TYPES);
            if let Some(b) = &base
                && b.kind == "crate"
                && b.module.krate != self.source.krate
                && b.module.krate != self.target.krate
            {
                return None;
            }
            let text = o.text(k);
            if self.m0.path_ok(&self.target, &text, &t) {
                return None;
            }
        }
        let fallback = if *md == self.source {
            self.m0.path_relative_to(&t, &self.target)
        } else {
            self.m0.path_in_crate(&t, self.target.krate)
        };
        let accessible = self.m0.find_path(&self.target, &t);
        Some(mk(accessible, fallback, false))
    }

    /// `createInsideReferenceInfo` and `convertToFullReference`.
    fn inside_info(&self, doc: &mut Doc, o: &Occ, k: usize, md: &ModId, t: Def) -> Option<RefInfo> {
        let self_ref = self.inside_moved(&o.file, o.segs[0].1.start);
        let orig_target = t.clone();
        let k0 = k;
        let mut k = k;
        let mut t = t;
        // A path through a moved module to what's in it: the whole path,
        // its tail kept (`convertToFullReference`).
        let mut tail: Option<String> = None;
        if !o.in_use() && t.as_mod.is_some() && k < o.segs.len() {
            let mut best = None;
            for j in (k + 1)..=o.segs.len() {
                if let Some(d) = self.res0(o, md, j, o.ns(j))
                    && self.simple(o, j, md, &d)
                {
                    best = Some((j, d));
                }
            }
            if let Some((j, d)) = best {
                tail = Some(
                    o.segs[k0..j]
                        .iter()
                        .map(|(n, _)| n.as_str())
                        .collect::<Vec<_>>()
                        .join("::"),
                );
                k = j;
                t = d;
            }
        }
        let t_for_path = if tail.is_some() {
            orig_target.clone()
        } else {
            t.clone()
        };
        let with_tail = |p: Option<String>| match (&tail, p) {
            (Some(tl), Some(p)) => Some(format!("{p}::{tl}")),
            (_, p) => p,
        };
        let marks = self.track(doc, o);
        let mut info = RefInfo {
            occ: o.clone(),
            marks,
            k,
            target: t.clone(),
            orig_target,
            accessible: None,
            fallback: None,
            force_direct: false,
            module_before: md.clone(),
        };
        if self_ref && *md == self.source {
            if t_for_path.module == self.source {
                info.accessible = with_tail(Some(t_for_path.name.clone()));
                info.fallback = info.accessible.clone();
                return Some(info);
            }
            if let Some(abs) = self.m0.find_path(md, &t_for_path) {
                let prefix = if self.source.path.is_empty() {
                    "crate::".to_string()
                } else {
                    format!("crate::{}::", self.source.path.join("::"))
                };
                if let Some(rel) = abs.strip_prefix(&prefix) {
                    info.accessible = with_tail(Some(rel.to_string()));
                    info.fallback = info.accessible.clone();
                    return Some(info);
                }
            }
        }
        // The path from the reference's module to the item in the target
        // (`findPathAfterMove`), the item's name standing for what's in a
        // moved module.
        let name_path = self.path_after_move(md, &t_for_path);
        info.accessible = with_tail(name_path);
        info.fallback = with_tail(
            self.target_relative_to(md)
                .map(|p| format!("{p}::{}", self.inner_path(&t_for_path))),
        );
        Some(info)
    }

    /// What follows the target's path for `t`: its name, or its path
    /// from the moved module it's in.
    fn inner_path(&self, t: &Def) -> String {
        for m in self.moved_mods() {
            if t.as_mod.as_ref() == Some(&m) || t.module.within(&m) && t.as_mod.as_ref() != Some(&m)
            {
                let mut segs: Vec<String> = Vec::new();
                let home = t
                    .as_mod
                    .clone()
                    .and_then(|x| x.parent())
                    .unwrap_or_else(|| t.module.clone());
                segs.extend(home.path[m.path.len() - 1..].iter().cloned());
                if t.as_mod.as_ref() != Some(&m) {
                    segs.push(t.name.clone());
                } else {
                    segs = vec![t.name.clone()];
                }
                return segs.join("::");
            }
        }
        t.name.clone()
    }

    /// The target module's path from `context` (`qualifiedNameRelativeTo`).
    fn target_relative_to(&self, context: &ModId) -> Option<String> {
        let d = self.m0.mod_def(&self.target)?;
        self.m0.path_relative_to(&d, context)
    }

    /// `RsMovePathHelper.findPathAfterMove`.
    fn path_after_move(&self, context: &ModId, t: &Def) -> Option<String> {
        let name = self.inner_path(t);
        if *context == self.target {
            return Some(name);
        }
        // Through an existing public item of the target (re-exported by a
        // glob, say), unless re-exported by name.
        if let Some(other) = self.existing_public_item()
            && let Some(p) = self.find_path_simple_or_import(context, &other)
            && p.ends_with(&format!("::{}", other.name))
            && self.m0.path_ok(context, &p, &other)
        {
            return Some(format!(
                "{}{}",
                p.strip_suffix(&other.name).unwrap_or(&p),
                name
            ));
        }
        let td = self.m0.mod_def(&self.target)?;
        let mp = self.find_path_simple_or_import(context, &td)?;
        Some(format!("{mp}::{name}"))
    }

    /// A public item already in the target that isn't re-exported by name
    /// anywhere (the longest name first).
    fn existing_public_item(&self) -> Option<Def> {
        let mut items: Vec<Def> = self
            .m0
            .items_of(&self.target)
            .into_iter()
            .filter(|d| d.vis == Vis::Public && d.kind != "mod")
            .collect();
        items.sort_by_key(|d| std::cmp::Reverse(d.name.len()));
        items.into_iter().find(|d| !self.reexported_by_name(d))
    }

    fn reexported_by_name(&self, d: &Def) -> bool {
        for (id, info) in self.m0.modules() {
            let Some(src) = self.m0.fs.get(&info.file) else {
                continue;
            };
            let Some(c) = container_node(&src.tree, info.body.clone()) else {
                continue;
            };
            let mut w = c.walk();
            for n in c.named_children(&mut w) {
                if n.kind() != "use_declaration" {
                    continue;
                }
                let mut w2 = n.walk();
                if !n
                    .children(&mut w2)
                    .any(|x| x.kind() == "visibility_modifier")
                {
                    continue;
                }
                if let Some(arg) = n.child_by_field_name("argument") {
                    for leaf in use_tree(arg, &src.text, &[]) {
                        if let UseLeaf::Name { path, .. } = leaf
                            && path.last() == Some(&d.name)
                            && self.m0.resolve(id, &path, d.ns).as_ref() == Some(d)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// `RsMovePathHelper.findPath`: the canonical path relative to the
    /// context when it works, else the import helper's.
    fn find_path_simple_or_import(&self, context: &ModId, d: &Def) -> Option<String> {
        if let Some(p) = self.m0.path_relative_to(d, context)
            && self.m0.path_ok(context, &p, d)
        {
            return Some(p);
        }
        let p = self.m0.find_path(context, d)?;
        Some(self.m0.relative_if_possible(context, &p))
    }

    /// Whether a reference's new path is visible step by step from
    /// `from` (the moved item itself, not yet there, skipped).
    fn accessible_ok(&self, info: &RefInfo, from: &ModId) -> bool {
        let Some(p) = &info.accessible else {
            return false;
        };
        let segs = split_path(p);
        for i in 1..segs.len() {
            if matches!(segs[i - 1].as_str(), "crate" | "self" | "super" | "::") {
                continue;
            }
            let Some(d) = self.m0.resolve(from, &segs[..i], TYPES) else {
                continue;
            };
            if !self.m0.visible(&d, from) {
                return false;
            }
        }
        // The last: for outside references, the target itself.
        if let Some(d) = self.m0.resolve(from, &segs, TYPES | VALUES | MACROS)
            && !self.def_inside_moved(&d)
            && !self.m0.visible(&d, from)
        {
            return false;
        }
        true
    }

    /// Trait items the moved code uses (a method call, `Type::item`): the
    /// conflict to report and the trait's path from the target, if any
    /// (`preprocessOutsideReferences`).
    fn trait_refs_outside(
        &self,
        tree: &Tree,
        text: &str,
        ranges: &[Range<usize>],
    ) -> Vec<(String, Option<(usize, String)>)> {
        let mut out = Vec::new();
        for r in ranges {
            let Some(n) =
                node_at(tree, r.start, "").or_else(|| node_at(tree, r.start, "impl_item"))
            else {
                continue;
            };
            if n.kind() == "mod_item" {
                continue;
            }
            for (at, tr) in self.trait_uses(n, text) {
                if self.def_inside_moved(&tr) {
                    continue;
                }
                match self.m0.find_path(&self.target, &tr) {
                    Some(p) => out.push((String::new(), Some((at, p)))),
                    None => out.push((self.visibility_conflict(&self.source, &tr), None)),
                }
            }
        }
        out
    }

    /// The rest of the source module's uses of moved traits' items
    /// (`preprocessInsideReferences`).
    fn trait_refs_inside(
        &self,
        tree: &Tree,
        text: &str,
        ranges: &[Range<usize>],
    ) -> Vec<(String, Option<(usize, String)>)> {
        let moved_traits: Vec<Def> = self
            .items
            .iter()
            .filter_map(|(_, d)| d.clone().filter(|d| d.kind == "trait"))
            .collect();
        if moved_traits.is_empty() {
            return Vec::new();
        }
        let Some(info) = self.m0.module(&self.source) else {
            return Vec::new();
        };
        let Some(c) = container_node(tree, info.body.clone()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut w = c.walk();
        for n in c.named_children(&mut w) {
            if ranges.iter().any(|r| r.start == n.start_byte()) || n.kind() == "mod_item" {
                continue;
            }
            for (at, tr) in self.trait_uses(n, text) {
                if !moved_traits.contains(&tr) {
                    continue;
                }
                match self.path_after_move(&self.source, &tr) {
                    Some(p) => out.push((String::new(), Some((at, p)))),
                    None => out.push((self.visibility_conflict(&self.source, &tr), None)),
                }
            }
        }
        out
    }

    /// The traits whose items code under `n` uses: by a method call (a
    /// trait in the source module's scope with a method of that name),
    /// or a path through a type (`Foo::func`, `Foo::C`).
    fn trait_uses(&self, n: Node, text: &str) -> Vec<(usize, Def)> {
        let mut out = Vec::new();
        let scope_traits = self.traits_in_scope(&self.source);
        for m in members(n, text, &|_| false) {
            if m.kind != MemberKind::Method {
                continue;
            }
            // An inherent method of that name wins: skipped.
            for tr in &scope_traits {
                if self.m0.assoc(tr, &m.name).is_some() {
                    out.push((m.at, tr.clone()));
                    break;
                }
            }
        }
        let ok = |_: &str, _: usize| false;
        for o in occurrences(n, text, &self.source_file, &ok) {
            if o.segs.len() < 2 || o.in_use() {
                continue;
            }
            let Some(md) = self.m0.module_at(&o.file, o.segs[0].1.start) else {
                continue;
            };
            let k = o.segs.len();
            if let Some(d) = self.m0.resolve(&md, &o.names(k), VALUES)
                && let Some(tr) = &d.owner_trait
                && matches!(d.kind, "fn" | "const")
            {
                // Named through the trait itself (`Trait::f`): nothing to
                // import.
                let through_type = self
                    .m0
                    .resolve(&md, &o.names(k - 1), TYPES)
                    .is_some_and(|q| q.kind != "trait");
                if through_type {
                    out.push((o.segs[k - 1].1.start, (**tr).clone()));
                }
            }
        }
        out
    }

    fn traits_in_scope(&self, m: &ModId) -> Vec<Def> {
        let mut out: Vec<Def> = Vec::new();
        let Some(info) = self.m0.module(m) else {
            return out;
        };
        let Some(src) = self.m0.fs.get(&info.file) else {
            return out;
        };
        let Some(c) = container_node(&src.tree, info.body.clone()) else {
            return out;
        };
        let mut names: Vec<String> = Vec::new();
        let mut w = c.walk();
        for n in c.named_children(&mut w) {
            match n.kind() {
                "trait_item" => {
                    if let Some(x) = n.child_by_field_name("name") {
                        names.push(txt(&src.text, x).to_string());
                    }
                }
                "use_declaration" => {
                    if let Some(arg) = n.child_by_field_name("argument") {
                        for leaf in use_tree(arg, &src.text, &[]) {
                            match leaf {
                                UseLeaf::Name { name, .. } => names.push(name),
                                UseLeaf::Glob { path, .. } => {
                                    for (nm, d) in self.m0.glob_names(m, &path) {
                                        if d.kind == "trait" {
                                            names.push(nm);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for nm in names {
            if let Some(d) = self.m0.resolve(m, &[nm], TYPES)
                && d.kind == "trait"
                && !out.contains(&d)
            {
                out.push(d);
            }
        }
        out
    }

    /// The rest of the source file using moved items' private fields and
    /// methods (`detectPrivateFieldOrMethodInsideReferences`).
    fn private_members_inside(&mut self, tree: &Tree, text: &str, ranges: &[Range<usize>]) {
        let moved: Vec<(Node, Def)> = self
            .items
            .iter()
            .filter_map(|(a, d)| {
                Some((
                    node_at(tree, *a, "").or_else(|| node_at(tree, *a, "impl_item"))?,
                    d.clone()?,
                ))
            })
            .collect();
        let moved_impls: Vec<Node> = self
            .items
            .iter()
            .filter_map(|(a, _)| node_at(tree, *a, "impl_item"))
            .collect();
        let skip = |n: Node| {
            ranges
                .iter()
                .any(|r| r.start == n.start_byte() && r.end == n.end_byte())
        };
        let mut found = Vec::new();
        for m in members(tree.root_node(), text, &skip) {
            let Some(from) = self.m0.module_at(&self.source_file, m.at) else {
                continue;
            };
            if from.within(&self.target) {
                continue;
            }
            match m.kind {
                MemberKind::Field | MemberKind::TupleFields => {
                    for (n, d) in &moved {
                        if n.kind() != "struct_item" {
                            continue;
                        }
                        if let Some(owner) = &m.owner {
                            let Some(od) = self.m0.resolve(&from, owner, TYPES) else {
                                continue;
                            };
                            let od = self.alias_target(&od).unwrap_or(od);
                            if &od != d {
                                continue;
                            }
                        }
                        for (fname, fvis) in struct_fields(*n, text) {
                            let hit = if m.kind == MemberKind::TupleFields {
                                fname.parse::<usize>().is_ok()
                            } else {
                                fname == m.name
                            };
                            if hit && !self.vis_after_move(fvis.as_deref(), &from) {
                                found.push(self.visibility_conflict(&from, d));
                            }
                        }
                    }
                }
                MemberKind::Method => {
                    for im in &moved_impls {
                        if im.child_by_field_name("trait").is_some() {
                            continue;
                        }
                        for (mname, mvis) in impl_fns(*im, text) {
                            if mname == m.name && !self.vis_after_move(mvis.as_deref(), &from) {
                                let s = format!(
                                    "{} uses method {} which will be inaccessible after move",
                                    self.describe_mod(&from),
                                    mname
                                );
                                let mut c = s.chars();
                                found.push(
                                    c.next()
                                        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                        .unwrap_or(s),
                                );
                            }
                        }
                    }
                }
            }
        }
        // UFCS paths to moved impls' private functions.
        let ok = |_: &str, _: usize| false;
        for o in occurrences(tree.root_node(), text, &self.source_file, &ok) {
            if o.segs.len() < 2 || self.inside_moved(&o.file, o.segs[0].1.start) || o.in_use() {
                continue;
            }
            let Some(from) = self.m0.module_at(&o.file, o.segs[0].1.start) else {
                continue;
            };
            if from.within(&self.target) {
                continue;
            }
            let k = o.segs.len();
            if let Some(d) = self.m0.resolve(&from, &o.names(k), VALUES)
                && d.owner_trait.is_none()
                && d.kind == "fn"
                && self.inside_moved(&d.file, d.start)
                && !matches!(d.vis, Vis::Public)
                && !self.vis_after_move_def(&d, &from)
            {
                found.push(self.visibility_conflict(&from, &d));
            }
        }
        self.conflicts.extend(found);
    }

    fn alias_target(&self, d: &Def) -> Option<Def> {
        if d.kind != "type" {
            return None;
        }
        let src = self.m0.fs.get(&d.file)?;
        let n = node_at(&src.tree, d.start, "type_item")?;
        let ty = n.child_by_field_name("type")?;
        self.m0
            .resolve(&d.module, &super::model::type_path(ty, &src.text), TYPES)
    }

    /// Whether a moved member with visibility `written` is visible from
    /// `from` once it's in the target.
    fn vis_after_move(&self, written: Option<&str>, from: &ModId) -> bool {
        let v = self.m0.vis_of(written, &self.target);
        self.m0.vis_allows(&v, from)
    }

    fn vis_after_move_def(&self, d: &Def, from: &ModId) -> bool {
        let written = match &d.vis {
            Vis::Public => return true,
            Vis::Crate(_) => Some("pub(crate)"),
            Vis::In(m) if *m == d.module => None,
            Vis::In(_) => return self.m0.vis_allows(&d.vis, from),
        };
        self.vis_after_move(written, from)
    }

    /// The moved code using the rest's private fields and methods
    /// (`detectPrivateFieldOrMethodOutsideReferences`), and non-simple
    /// paths (UFCS) to what the target can't see.
    fn private_members_outside(&mut self, tree: &Tree, text: &str, ranges: &[Range<usize>]) {
        let mut found = Vec::new();
        for r in ranges {
            let Some(n) =
                node_at(tree, r.start, "").or_else(|| node_at(tree, r.start, "impl_item"))
            else {
                continue;
            };
            let ok = |_: &str, _: usize| false;
            for o in occurrences(n, text, &self.source_file, &ok) {
                if o.segs.len() < 2 || o.in_use() || matches!(o.segs[0].0.as_str(), "self" | "Self")
                {
                    continue;
                }
                let Some(md) = self.m0.module_at(&o.file, o.segs[0].1.start) else {
                    continue;
                };
                let k = o.segs.len();
                if self
                    .m0
                    .resolve(&md, &o.names(k - 1), TYPES)
                    .is_some_and(|q| q.as_mod.is_some())
                {
                    continue;
                }
                if let Some(d) = self.m0.resolve(&md, &o.names(k), VALUES)
                    && d.owner_trait.is_none()
                    && !self.def_inside_moved(&d)
                    && !self.m0.visible(&d, &self.target)
                {
                    found.push(self.visibility_conflict(&md, &d));
                }
            }
            for m in members(n, text, &|_| false) {
                if m.kind == MemberKind::Method || m.owner.is_none() {
                    continue;
                }
                let Some(md) = self.m0.module_at(&self.source_file, m.at) else {
                    continue;
                };
                let Some(owner) = &m.owner else { continue };
                let Some(st) = self.m0.resolve(&md, owner, TYPES) else {
                    continue;
                };
                // Through a type alias: its struct.
                let st = self.alias_target(&st).unwrap_or(st);
                if self.def_inside_moved(&st) || st.kind != "struct" {
                    continue;
                }
                let Some(src) = self.m0.fs.get(&st.file) else {
                    continue;
                };
                let Some(sn) = node_at(&src.tree, st.start, "struct_item") else {
                    continue;
                };
                for (fname, fvis) in struct_fields(sn, &src.text) {
                    let hit = if m.kind == MemberKind::TupleFields {
                        fname.parse::<usize>().is_ok()
                    } else {
                        fname == m.name
                    };
                    if hit {
                        let v = self.m0.vis_of(fvis.as_deref(), &st.module);
                        if !self.m0.vis_allows(&v, &self.target) {
                            found.push(self.visibility_conflict(&md, &st));
                        }
                    }
                }
            }
        }
        self.conflicts.extend(found);
    }

    /// Across crates: inherent impls go with their type, and trait impls
    /// keep to the orphan rules (`checkImpls`).
    fn check_impls(&mut self, tree: &Tree, text: &str) {
        if self.source.krate == self.target.krate {
            return;
        }
        let mut found = Vec::new();
        let mut types: Vec<Def> = Vec::new();
        for (a, _) in &self.items {
            let Some(n) = node_at(tree, *a, "").or_else(|| node_at(tree, *a, "impl_item")) else {
                continue;
            };
            let mut stack = vec![n];
            while let Some(x) = stack.pop() {
                if matches!(x.kind(), "struct_item" | "enum_item" | "union_item")
                    && let Some(home) = self.m0.module_at(&self.source_file, x.start_byte())
                    && let Some(d) = self.m0.def_of_item(x, text, &self.source_file, &home)
                {
                    types.push(d);
                    continue;
                }
                let mut w = x.walk();
                for ch in x.named_children(&mut w) {
                    if matches!(
                        ch.kind(),
                        "mod_item"
                            | "declaration_list"
                            | "struct_item"
                            | "enum_item"
                            | "union_item"
                    ) {
                        stack.push(ch);
                    }
                }
            }
        }
        let mut impls: Vec<Node> = Vec::new();
        for (a, _) in &self.items {
            let Some(n) = node_at(tree, *a, "").or_else(|| node_at(tree, *a, "impl_item")) else {
                continue;
            };
            let mut stack = vec![n];
            while let Some(x) = stack.pop() {
                if x.kind() == "impl_item" {
                    impls.push(x);
                    continue;
                }
                let mut w = x.walk();
                for ch in x.named_children(&mut w) {
                    if matches!(ch.kind(), "mod_item" | "declaration_list" | "impl_item") {
                        stack.push(ch);
                    }
                }
            }
        }
        let mut inherent_moved: Vec<usize> = Vec::new();
        for im in &impls {
            let Some(ty) = im.child_by_field_name("type") else {
                continue;
            };
            let home = self
                .m0
                .module_at(&self.source_file, im.start_byte())
                .unwrap_or(self.source.clone());
            let ty_def = self
                .m0
                .resolve(&home, &super::model::type_path(ty, text), TYPES);
            match im.child_by_field_name("trait") {
                None => {
                    inherent_moved.push(im.start_byte());
                    if let Some(d) = &ty_def
                        && !types.contains(d)
                    {
                        found.push(format!(
                            "Inherent implementation should be moved together with {}",
                            self.describe(d)
                        ));
                    }
                }
                Some(tr) => {
                    let tr_def = self
                        .m0
                        .resolve(&home, &super::model::type_path(tr, text), TYPES);
                    let local = |d: &Option<Def>| {
                        d.as_ref().is_some_and(|d| {
                            d.module.krate == self.target.krate || self.def_inside_moved(d)
                        })
                    };
                    // `impl Foreign<Local> for X` is allowed too.
                    let mut args_local = false;
                    let mut stack = vec![tr];
                    while let Some(x) = stack.pop() {
                        if matches!(x.kind(), "type_identifier" | "scoped_type_identifier")
                            && x.parent().is_some_and(|p| {
                                p.kind() == "type_arguments" || p.kind() == "generic_type"
                            })
                            && x.parent().is_some_and(|p| p.kind() == "type_arguments")
                        {
                            let d =
                                self.m0
                                    .resolve(&home, &super::model::type_path(x, text), TYPES);
                            if local(&d) {
                                args_local = true;
                            }
                        }
                        let mut w = x.walk();
                        for ch in x.named_children(&mut w) {
                            stack.push(ch);
                        }
                    }
                    if !local(&tr_def) && !local(&ty_def) && !args_local {
                        found.push(
                            "Orphan rules check failed for trait implementation after move"
                                .to_string(),
                        );
                    }
                }
            }
        }
        // A moved type's inherent impls left behind.
        for im in self.m0.impls(self.source.krate).iter() {
            if im.tr.is_some() || im.file != self.source_file || inherent_moved.contains(&im.start)
            {
                continue;
            }
            if let Some(d) = self.m0.resolve(&im.module, &im.ty_path, TYPES)
                && types.contains(&d)
            {
                found.push(format!(
                    "Inherent implementation should be moved together with {}",
                    self.describe(&d)
                ));
            }
        }
        self.conflicts.extend(found);
    }

    // ── The move itself ────────────────────────────────────────────────────

    /// Each item, with its comments and attributes, from the source into
    /// the target, visibility changed where needed; the marks inside them
    /// carried along.
    fn move_items(&mut self, doc: &mut Doc, tree: &Tree, text: &str) -> Result<(), String> {
        struct Piece {
            span: Range<usize>,
            space: Range<usize>,
            text: String,
            map: Vec<(usize, isize)>,
            kind: String,
        }
        let target_info = self.m0.module(&self.target).cloned().ok_or("No target")?;
        let target_src = self.m0.fs.get(&self.target_file).ok_or("No target")?;
        let target_text = target_src.text.clone();
        let target_indent = match &target_info.body {
            Some(b) => {
                let line_start = target_text[..b.start].rfind('\n').map_or(0, |i| i + 1);
                let base: String = target_text[line_start..]
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                format!("{base}    ")
            }
            None => String::new(),
        };
        let mut pieces = Vec::new();
        for (at, _) in self.items.clone() {
            let n = node_at(tree, at, "")
                .or_else(|| node_at(tree, at, "impl_item"))
                .ok_or("No item")?;
            let span = item_span(n, text);
            let ws_start = text[..span.start]
                .trim_end_matches([' ', '\t', '\n', '\r'])
                .len();
            let space = if ws_start < span.start {
                ws_start..span.start
            } else {
                let after = text[span.end..].len()
                    - text[span.end..]
                        .trim_start_matches([' ', '\t', '\n', '\r'])
                        .len();
                span.end..span.end + after
            };
            // Edits within the item: visibility, then re-indentation.
            let mut edits: Vec<(Range<usize>, String)> = Vec::new();
            for (r, new) in self.vis_edits(n, text) {
                edits.push((r, new));
            }
            let line_start = text[..span.start].rfind('\n').map_or(0, |i| i + 1);
            let src_indent: String = text[line_start..span.start]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let mut i = span.start;
            while let Some(nl) = text[i..span.end].find('\n') {
                let ls = i + nl + 1;
                if ls >= span.end {
                    break;
                }
                let line = &text[ls..span.end];
                if line.starts_with(&src_indent) && src_indent != target_indent {
                    edits.push((ls..ls + src_indent.len(), target_indent.clone()));
                } else if src_indent.is_empty()
                    && !target_indent.is_empty()
                    && !line.starts_with('\n')
                {
                    edits.push((ls..ls, target_indent.clone()));
                }
                i = ls;
            }
            edits.sort_by_key(|(r, _)| r.start);
            let mut out = String::new();
            let mut map = Vec::new();
            let mut pos = span.start;
            let mut delta: isize = 0;
            for (r, new) in &edits {
                if r.start < pos {
                    continue;
                }
                out.push_str(&text[pos..r.start]);
                out.push_str(new);
                delta += new.len() as isize - r.len() as isize;
                map.push((r.end, delta));
                pos = r.end;
            }
            out.push_str(&text[pos..span.end]);
            pieces.push(Piece {
                span,
                space,
                text: out,
                map,
                kind: n.kind().to_string(),
            });
        }
        // Files moving: placed as a `mod x;` declaration is.
        let (insert_at, insert_end, block, offsets) = if self.files.is_some() {
            let texts: Vec<&str> = pieces.iter().map(|p| p.text.as_str()).collect();
            mod_decl_place(
                &target_src.tree,
                &target_text,
                target_info.body.clone(),
                &target_indent,
                &texts,
            )
            .ok_or("No target")?
        } else {
            // The block to insert, and where.
            let (insert_at, insert_end, has_content, last_kind, close) = match &target_info.body {
                Some(b) => {
                    let inner = &target_text[b.start + 1..b.end - 1];
                    let content_end = b.start + 1 + inner.trim_end().len();
                    let has = !inner.trim().is_empty();
                    let close_indent = target_indent[..target_indent.len() - 4].to_string();
                    let last = last_item_kind(&target_src.tree, b.clone());
                    (
                        content_end,
                        b.end - 1,
                        has,
                        last,
                        format!("\n{close_indent}"),
                    )
                }
                None => {
                    let content_end = target_text.trim_end().len();
                    let has = !target_text.trim().is_empty();
                    let last = last_item_kind(&target_src.tree, 0..target_text.len());
                    (content_end, target_text.len(), has, last, "\n".to_string())
                }
            };
            let mut block = String::new();
            let mut offsets = Vec::new();
            let mut prev_kind = last_kind;
            for (i, p) in pieces.iter().enumerate() {
                let carried = text[p.space.clone()].matches('\n').count().max(1);
                let blank = match &prev_kind {
                    Some(k) => !(k == &p.kind && one_line(k)),
                    None => false,
                };
                let lines = if i == 0 && !has_content {
                    if target_info.body.is_some() { 1 } else { 0 }
                } else {
                    carried.max(if blank { 2 } else { 1 })
                };
                for _ in 0..lines {
                    block.push('\n');
                }
                if lines > 0 {
                    block.push_str(&target_indent);
                }
                offsets.push(block.len());
                block.push_str(&p.text);
                prev_kind = Some(p.kind.clone());
            }
            block.push_str(&close);
            (insert_at, insert_end, block, offsets)
        };
        // Marks inside the moved items: their places in the block.
        let mut moved_marks: Vec<(usize, usize, usize)> = Vec::new(); // (mark, piece, offset in piece)
        for (mi, (f, r)) in doc.marks.iter().enumerate() {
            if *f != self.source_file {
                continue;
            }
            for (pi, p) in pieces.iter().enumerate() {
                if p.span.start <= r.start && r.end <= p.span.end {
                    let rel = |x: usize| -> usize {
                        let d = p
                            .map
                            .iter()
                            .rev()
                            .find(|(e, _)| *e <= x)
                            .map_or(0, |(_, d)| *d);
                        ((x - p.span.start) as isize + d) as usize
                    };
                    moved_marks.push((mi, pi, rel(r.start)));
                    let _ = rel(r.end);
                }
            }
        }
        let lens: Vec<usize> = doc.marks.iter().map(|(_, r)| r.len()).collect();
        // Insert first (it's after or before every source item, or in
        // another file), then remove the items, last first.
        doc.edit(&self.target_file, insert_at..insert_end, &block);
        let mut base = insert_at;
        let mut gaps = Vec::new();
        for p in pieces.iter().rev() {
            let r = p.space.start.min(p.span.start)..p.span.end.max(p.space.end);
            // Shifted by the insertion if it came before, in one file.
            let shift = if self.target_file == self.source_file && insert_at <= r.start {
                block.len() as isize - (insert_end - insert_at) as isize
            } else {
                0
            };
            let r = ((r.start as isize + shift) as usize)..((r.end as isize + shift) as usize);
            if self.target_file == self.source_file && r.end <= base {
                base -= r.len();
            }
            doc.edit(&self.source_file, r.clone(), "");
            gaps.push(doc.mark(&self.source_file, r.start..r.start));
        }
        // Where items were removed between two that want a blank line
        // between them, it stays (the formatter's rule).
        for g in gaps {
            let (f, at) = doc.at(g);
            let t = doc.text(&f).to_string();
            let Some(tree) = parse(&t) else { continue };
            let Some(after) = container_child_at(
                &tree,
                (at.start + (t[at.start..].len() - t[at.start..].trim_start().len()))
                    .min(t.len().saturating_sub(1)),
            ) else {
                continue;
            };
            if !after.is_named() {
                continue;
            }
            let Some(before) = after.prev_named_sibling() else {
                // First in a module: right after its `{`, no blank line.
                if let Some(p) = after.parent()
                    && p.kind() == "declaration_list"
                {
                    let open = p.start_byte() + 1;
                    let gap = &t[open..after.start_byte()];
                    if gap.trim().is_empty() && gap.matches('\n').count() > 1 {
                        let ls = t[..after.start_byte()].rfind('\n').map_or(0, |i| i + 1);
                        let indent = t[ls..after.start_byte()].to_string();
                        let new = format!("\n{indent}");
                        let delta = new.len() as isize - gap.len() as isize;
                        if self.target_file == self.source_file && after.start_byte() <= base {
                            base = (base as isize + delta) as usize;
                        }
                        doc.edit(&f, open..after.start_byte(), &new);
                    }
                }
                continue;
            };
            if before.end_byte() > at.start || after.start_byte() < at.start {
                continue;
            }
            let gap = &t[before.end_byte()..after.start_byte()];
            let kinds = (item_kind_name(before), item_kind_name(after));
            if gap.matches('\n').count() == 1
                && !(kinds.0 == kinds.1 && one_line(&kinds.0))
                && gap.trim().is_empty()
            {
                let at = before.end_byte();
                if self.target_file == self.source_file && at < base {
                    base += 1;
                }
                doc.edit(&f, at..at, "\n");
            }
        }
        for (mi, pi, off) in moved_marks {
            let start = base + offsets[pi] + off;
            doc.marks[mi] = (self.target_file.clone(), start..start + lens[mi]);
        }
        Ok(())
    }

    /// An item's visibility as it moves: `pub` where it's used from
    /// outside the target; `pub(in …)` (its own and inside it) widened
    /// to what holds both places, or `pub` in another crate.
    fn vis_edits(&self, n: Node, text: &str) -> Vec<(Range<usize>, String)> {
        let mut out = Vec::new();
        let mut c = n.walk();
        let own = n
            .children(&mut c)
            .find(|x| x.kind() == "visibility_modifier");
        if own.is_none() && self.make_public.contains(&n.start_byte()) {
            // Before the item's keywords (after its attributes).
            let at = first_keyword(n);
            out.push((at..at, "pub ".to_string()));
        }
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            if x.kind() == "visibility_modifier" {
                let t = txt(text, x);
                let inner = t.trim_start_matches("pub").trim();
                if inner.starts_with('(') && !matches!(inner, "(crate)") {
                    let path = inner.trim_start_matches('(').trim_end_matches(')').trim();
                    if self.source.krate != self.target.krate {
                        out.push((x.byte_range(), "pub".to_string()));
                        continue;
                    }
                    if path == "self" {
                        continue;
                    }
                    let owner = self
                        .m0
                        .module_at(&self.source_file, x.start_byte())
                        .unwrap_or(self.source.clone());
                    let Vis::In(old) = self.m0.vis_of(Some(t), &owner) else {
                        continue;
                    };
                    let mut common = Vec::new();
                    for (a, b) in old.path.iter().zip(self.target.path.iter()) {
                        if a != b {
                            break;
                        }
                        common.push(a.clone());
                    }
                    let p = if common.is_empty() {
                        "crate".to_string()
                    } else {
                        format!("crate::{}", common.join("::"))
                    };
                    out.push((x.byte_range(), format!("pub(in {p})")));
                }
                continue;
            }
            let mut c = x.walk();
            for ch in x.named_children(&mut c) {
                stack.push(ch);
            }
        }
        out
    }
}

/// The byte an item's keywords start at (after attributes and comments
/// inside its node).
fn first_keyword(n: Node) -> usize {
    let mut c = n.walk();
    for ch in n.children(&mut c) {
        if !matches!(
            ch.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        ) {
            return ch.start_byte();
        }
    }
    n.start_byte()
}

/// Where `mod x;` declarations go in a module (`insertModDecl`), and how
/// the formatter leaves them: after the last `mod x;` (one per line), else
/// after the last import (a blank line between), else before the first
/// item (a blank line after), else at the end; `{}` becomes `{ mod x; }`.
/// The bytes to replace, the text, and where each piece starts in it.
fn mod_decl_place(
    tree: &Tree,
    text: &str,
    body: Option<Range<usize>>,
    indent: &str,
    pieces: &[&str],
) -> Option<(usize, usize, String, Vec<usize>)> {
    let container = container_node(tree, body.clone())?;
    let mut w = container.walk();
    let kids: Vec<Node> = container
        .named_children(&mut w)
        .filter(|n| {
            !matches!(
                n.kind(),
                "line_comment" | "block_comment" | "attribute_item" | "inner_attribute_item"
            )
        })
        .collect();
    let join = |sep: &str, block: &mut String, offsets: &mut Vec<usize>| {
        for (i, p) in pieces.iter().enumerate() {
            if i > 0 {
                block.push_str(sep);
            }
            offsets.push(block.len());
            block.push_str(p);
        }
    };
    let mut block = String::new();
    let mut offsets = Vec::new();
    let line = format!("\n{indent}");
    let anchor = kids
        .iter()
        .rfind(|n| item_kind_name(**n) == "mod_decl")
        .or_else(|| kids.iter().rfind(|n| n.kind() == "use_declaration"));
    if let Some(a) = anchor {
        block.push_str(if item_kind_name(*a) == "mod_decl" {
            "\n"
        } else {
            "\n\n"
        });
        block.push_str(indent);
        let mut ps = String::new();
        join(&line, &mut ps, &mut offsets);
        for o in &mut offsets {
            *o += block.len();
        }
        block.push_str(&ps);
        // What follows, if it's another kind and right on the next line,
        // a blank line from it.
        if let Some(i) = kids.iter().position(|k| k.id() == a.id())
            && let Some(next) = kids.get(i + 1)
        {
            let start = item_span(*next, text).start;
            let gap = &text[a.end_byte()..start];
            if gap.matches('\n').count() == 1 && item_kind_name(*next) != "mod_decl" {
                block.push('\n');
            }
        }
        return Some((a.end_byte(), a.end_byte(), block, offsets));
    }
    if let Some(first) = kids.first() {
        let at = decl_span_start(*first, text);
        join(&line, &mut block, &mut offsets);
        block.push_str("\n\n");
        block.push_str(indent);
        return Some((at, at, block, offsets));
    }
    match body {
        Some(b) => {
            let inner = &text[b.start + 1..b.end - 1];
            if !inner.contains('\n') {
                block.push(' ');
                let mut ps = String::new();
                join(" ", &mut ps, &mut offsets);
                for o in &mut offsets {
                    *o += 1;
                }
                block.push_str(&ps);
                block.push(' ');
                return Some((b.start + 1, b.end - 1, block, offsets));
            }
            let end = b.start + 1 + inner.trim_end().len();
            block.push_str(&line);
            let mut ps = String::new();
            join(&line, &mut ps, &mut offsets);
            for o in &mut offsets {
                *o += line.len();
            }
            block.push_str(&ps);
            Some((end, end, block, offsets))
        }
        None if text.trim().is_empty() => {
            join("\n", &mut block, &mut offsets);
            block.push('\n');
            Some((0, text.len(), block, offsets))
        }
        None => {
            block.push('\n');
            let mut ps = String::new();
            join("\n", &mut ps, &mut offsets);
            for o in &mut offsets {
                *o += 1;
            }
            block.push_str(&ps);
            block.push('\n');
            Some((text.trim_end().len(), text.len(), block, offsets))
        }
    }
}

/// An item's first byte with the attributes and comments above it, but
/// not a module's own doc comments (`//!`).
fn decl_span_start(item: Node, text: &str) -> usize {
    let mut start = item.start_byte();
    let mut prev = item.prev_sibling();
    while let Some(p) = prev {
        if !matches!(
            p.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        ) {
            break;
        }
        let t = txt(text, p);
        if t.starts_with("//!") || t.starts_with("/*!") {
            break;
        }
        if text[p.end_byte()..start].matches('\n').count() > 1 {
            break;
        }
        let ls = text[..p.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        if !text[ls..p.start_byte()].trim().is_empty() {
            break;
        }
        start = p.start_byte();
        prev = p.prev_sibling();
    }
    start
}

/// Files moving: of the files written inline (paths from the source
/// module, as `Request::files`), the one module `m` is in after the
/// move, if any: the longest whose module holds it.
fn inlined_file(inlined: &[Vec<String>], target: &ModId, m: &ModId) -> Option<Vec<String>> {
    if !m.within(target) {
        return None;
    }
    let rel = &m.path[target.path.len()..];
    inlined
        .iter()
        .filter(|l| rel.starts_with(l))
        .max_by_key(|l| l.len())
        .cloned()
}

/// An item with the comments and attributes right above it.
pub(super) fn item_span(item: Node, text: &str) -> Range<usize> {
    let mut start = item.start_byte();
    let mut prev = item.prev_sibling();
    while let Some(p) = prev {
        if !matches!(
            p.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        ) {
            break;
        }
        if text[p.end_byte()..start].matches('\n').count() > 1 {
            break;
        }
        // A comment ending a line of code isn't the item's.
        let ls = text[..p.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        if !text[ls..p.start_byte()].trim().is_empty() {
            break;
        }
        start = p.start_byte();
        prev = p.prev_sibling();
    }
    start..item.end_byte()
}

fn item_kind_name(n: Node) -> String {
    if n.kind() == "mod_item" && n.child_by_field_name("body").is_none() {
        "mod_decl".to_string()
    } else {
        n.kind().to_string()
    }
}

fn last_item_kind(tree: &Tree, body: Range<usize>) -> Option<String> {
    let c = if body.start == 0 {
        Some(tree.root_node())
    } else {
        container_node(tree, Some(body))
    }?;
    let mut w = c.walk();
    let last = c
        .named_children(&mut w)
        .filter(|n| !matches!(n.kind(), "line_comment" | "block_comment"))
        .last()?;
    let k = if last.kind() == "mod_item" && last.child_by_field_name("body").is_none() {
        "mod_decl".to_string()
    } else {
        last.kind().to_string()
    };
    Some(k)
}

/// A struct's fields: names (a tuple struct's by index) and written
/// visibility.
fn struct_fields(n: Node, text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let Some(body) = n.child_by_field_name("body") else {
        return out;
    };
    let mut c = body.walk();
    let mut i = 0;
    for f in body.named_children(&mut c) {
        let vis = {
            let mut w = f.walk();
            f.children(&mut w)
                .find(|x| x.kind() == "visibility_modifier")
                .map(|v| txt(text, v).to_string())
        };
        match f.kind() {
            "field_declaration" => {
                if let Some(nm) = f.child_by_field_name("name") {
                    out.push((txt(text, nm).to_string(), vis));
                }
            }
            "visibility_modifier" => {}
            _ if body.kind() == "ordered_field_declaration_list" => {
                // `(pub i32, u8)`: visibility nodes precede their types.
                let prev_vis = f
                    .prev_named_sibling()
                    .filter(|p| p.kind() == "visibility_modifier")
                    .map(|v| txt(text, v).to_string());
                out.push((i.to_string(), prev_vis));
                i += 1;
            }
            _ => {}
        }
    }
    out
}

/// An inherent impl's functions: names and written visibility.
fn impl_fns(n: Node, text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let Some(body) = n.child_by_field_name("body") else {
        return out;
    };
    let mut c = body.walk();
    for f in body.named_children(&mut c) {
        if f.kind() != "function_item" {
            continue;
        }
        let vis = {
            let mut w = f.walk();
            f.children(&mut w)
                .find(|x| x.kind() == "visibility_modifier")
                .map(|v| txt(text, v).to_string())
        };
        if let Some(nm) = f.child_by_field_name("name") {
            out.push((txt(text, nm).to_string(), vis));
        }
    }
    out
}

// ── Retargeting ────────────────────────────────────────────────────────────

struct Retarget<'m, 'a> {
    mv: &'m Mover<'a>,
    fs1: &'m Fs<'m>,
    m1: Model<'m>,
    /// The texts the model has.
    synced: BTreeMap<PathBuf, String>,
    doc: Doc,
    optimize: &'m mut BTreeSet<PathBuf>,
    /// Where imports were added or changed (marks), for files moving.
    optimize_at: Vec<usize>,
}

impl<'m, 'a> Retarget<'m, 'a> {
    /// The path's text now, and its bytes.
    fn path_now(&self, info: &RefInfo) -> Option<(PathBuf, Range<usize>, String)> {
        let (f, a) = self.doc.at(info.marks[0]);
        let (_, b) = self.doc.at(info.marks[info.k - 1]);
        let t = self.doc.text(&f);
        if a.start > b.end || b.end > t.len() {
            return None;
        }
        Some((f.clone(), a.start..b.end, t[a.start..b.end].to_string()))
    }

    /// The module at byte `at` of `f` as it reads now: the file's, and
    /// the inline modules around it.
    fn module_now(&self, f: &Path, at: usize) -> Option<ModId> {
        let mut m = self.m1.module_of_file(f)?;
        let t = self.doc.text(f);
        let tree = parse(t)?;
        let mut names = Vec::new();
        let mut n = tree.root_node().descendant_for_byte_range(at, at);
        while let Some(x) = n {
            if x.kind() == "mod_item"
                && let Some(b) = x.child_by_field_name("body")
                && b.start_byte() < at
                && let Some(name) = x.child_by_field_name("name")
            {
                names.push(txt(t, name).to_string());
            }
            n = x.parent();
        }
        names.reverse();
        m.path.extend(names);
        Some(m)
    }

    /// `retargetReferences` for one reference.
    /// The model brought up to the texts as they are.
    fn sync(&mut self) {
        let mut changed = false;
        for (f, t) in &self.doc.texts {
            if self.synced.get(f) != Some(t) {
                self.fs1.set(f, t.clone());
                self.synced.insert(f.clone(), t.clone());
                changed = true;
            }
        }
        if changed {
            self.m1.refresh();
        }
    }

    fn retarget(&mut self, info: &RefInfo) {
        self.sync();
        let in_use = info.occ.in_use();
        if in_use || info.force_direct {
            self.direct(info);
            return;
        }
        let Some((f, r, _)) = self.path_now(info) else {
            return;
        };
        let Some(md) = self.module_now(&f, r.start) else {
            return;
        };
        // Still naming it, and visible: nothing to do.
        let names = info.occ.names(info.k);
        let target_now = self.target_after_move(&info.target);
        let (now, visible) = {
            let t = self.doc.text(&f).to_string();
            match parse(&t) {
                Some(tree) => {
                    let at = |segs: &[String], ns: u8| {
                        self.m1.resolve_at(&md, (&f, &t, &tree), r.start, segs, ns)
                    };
                    let now = at(&names, info.occ.ns(info.k));
                    let visible = (1..=names.len()).all(|i| {
                        if matches!(names[i - 1].as_str(), "crate" | "self" | "super" | "::") {
                            return true;
                        }
                        let ns = if i == names.len() {
                            info.occ.ns(info.k)
                        } else {
                            TYPES
                        };
                        at(&names[..i], ns).is_some_and(|d| self.m1.visible(&d, &md))
                    });
                    (now, visible)
                }
                None => (None, false),
            }
        };
        if let Some(t) = &target_now
            && now.as_ref() == Some(t)
            && visible
        {
            return;
        }
        if info.occ.kind == OccKind::PatIdent {
            // Bindings can't be paths: imported instead.
            if let Some(p) = info.new_path() {
                let segs = split_path(p);
                if segs.len() > 1 {
                    let use_path = p.clone();
                    self.add_import(info.marks[0], &use_path, None);
                }
            }
            return;
        }
        let absolute = self.mv.is_absolute(&info.occ, &info.module_before);
        if absolute || !self.keep_style(info) {
            self.direct(info);
        }
    }

    /// The moved item's def in the files as moved.
    fn target_after_move(&self, t: &Def) -> Option<Def> {
        if t.kind == "extern" {
            return Some(t.clone());
        }
        if !self.mv.def_inside_moved(t) {
            // Not moved: the same item, found again by its path.
            let p = self.mv.m0.path_in_crate(t, t.module.krate)?;
            let root = ModId {
                krate: t.module.krate,
                path: Vec::new(),
            };
            return self.m1.resolve(&root, &split_path(&p), t.ns | TYPES);
        }
        let mut path = self.mv.target.path.clone();
        path.extend(split_path(&self.mv.inner_path(t)));
        let root = ModId {
            krate: self.mv.target.krate,
            path: Vec::new(),
        };
        let mut segs = vec!["crate".to_string()];
        segs.extend(path);
        self.m1.resolve(&root, &segs, t.ns | TYPES)
    }

    fn direct(&mut self, info: &RefInfo) {
        if let Some(p) = info.new_path().cloned() {
            self.replace(info, &p);
        }
    }

    /// `tryRetargetReferenceKeepExistingStyle`.
    fn keep_style(&mut self, info: &RefInfo) -> bool {
        let Some(new) = info.new_path().cloned() else {
            return false;
        };
        let old_segs = info.k;
        let new_segs = split_path(&new);
        let n = self.adjust_segments(info, old_segs);
        self.keep_style_n(info, &new_segs, n)
    }

    fn keep_style_n(&mut self, info: &RefInfo, new_segs: &[String], n: usize) -> bool {
        if n >= new_segs.len() {
            return false;
        }
        let short = new_segs[new_segs.len() - n..].join("::");
        let use_path = new_segs[..new_segs.len() - n + 1].join("::");
        let old_name = &info.occ.segs[info.k - 1].0;
        let alias = (info.k == 1 && !info.occ.leading && n == 1 && *old_name != short)
            .then(|| old_name.clone());
        let Some((f, r, _)) = self.path_now(info) else {
            return false;
        };
        let Some(md) = self.module_now(&f, r.start) else {
            return false;
        };
        let short_text = alias.clone().unwrap_or_else(|| short.clone());
        // The short path's first name already means something else here.
        let first = split_path(&short_text)
            .into_iter()
            .next()
            .unwrap_or_default();
        let here = {
            let t = self.doc.text(&f).to_string();
            parse(&t).and_then(|tree| {
                self.m1.resolve_at(
                    &md,
                    (&f, &t, &tree),
                    r.start,
                    std::slice::from_ref(&first),
                    TYPES | VALUES | MACROS,
                )
            })
        };
        let to_import = self
            .m1
            .resolve(&md, &split_path(&use_path), TYPES | VALUES | MACROS);
        if let (Some(h), Some(ti)) = (&here, &to_import)
            && h != ti
        {
            return self.keep_style_n(info, new_segs, n + 1);
        }
        self.add_import(info.marks[0], &use_path, alias.as_deref());
        self.replace(info, &short_text);
        true
    }

    /// `adjustPathNewNumberSegments`: functions are imported by their
    /// module (`m::f()`), and `super::` paths get a full import.
    fn adjust_segments(&self, info: &RefInfo, n: usize) -> usize {
        let is_fn = info.target.kind == "fn";
        if info.occ.segs[0].0 == "super" {
            return if is_fn { 2 } else { 1 };
        }
        if n != 1 || !is_fn {
            return n;
        }
        // As the plugin sees it after the move: from the source module to
        // a moved item, or from moved code to the source module's.
        let from = &info.module_before;
        let self_ref = self
            .mv
            .inside_moved(&info.occ.file, info.occ.segs[0].1.start);
        let moved_item = self
            .mv
            .items
            .iter()
            .any(|(_, d)| d.as_ref() == Some(&info.target));
        let between = (!self_ref && *from == self.mv.source && moved_item)
            || (self_ref
                && *from == self.mv.source
                && info.target.module == self.mv.source
                && !self.mv.def_inside_moved(&info.target));
        if between { 2 } else { n }
    }

    /// `replacePathOld`.
    fn replace(&mut self, info: &RefInfo, new: &str) {
        let Some((f, r, old)) = self.path_now(info) else {
            return;
        };
        if info.occ.kind == OccKind::PatIdent {
            if !new.contains("::") {
                self.doc.edit(&f, r, new);
            }
            return;
        }
        if info.occ.kind == OccKind::UseGroup && self.replace_in_use_group(info, &f, r.clone(), new)
        {
            return;
        }
        let old_norm: String = old.split_whitespace().collect();
        if old_norm == new {
            return;
        }
        // `use crate::mod2::bar;` in a function moved into `mod2`: gone.
        if info.occ.kind == OccKind::Use && !new.contains("::") && info.occ.base.is_empty() {
            let t = self.doc.text(&f).to_string();
            if let Some(tree) = parse(&t)
                && let Some(decl) = enclosing_use(&tree, r.start)
                && decl_is_single(&decl, &t, r.clone())
            {
                let dr = line_range(&t, decl.byte_range());
                self.doc.edit(&f, dr, "");
                return;
            }
        }
        // With a leading `::`.
        let r = if info.occ.leading && r.start >= 2 && self.doc.text(&f)[..r.start].ends_with("::")
        {
            r.start - 2..r.end
        } else {
            r
        };
        self.doc.edit(&f, r, new);
    }

    /// `use a::{b, c}`: `b` leaves the group as an import of its own
    /// (`tryReplacePathOldInUseGroup`).
    fn replace_in_use_group(
        &mut self,
        info: &RefInfo,
        f: &Path,
        r: Range<usize>,
        new: &str,
    ) -> bool {
        let t = self.doc.text(f).to_string();
        let Some(tree) = parse(&t) else { return false };
        let Some(leaf) = tree.root_node().descendant_for_byte_range(r.start, r.end) else {
            return false;
        };
        // The speck: the group's direct child holding the path.
        let mut speck = leaf;
        while let Some(p) = speck.parent() {
            if p.kind() == "use_list" {
                break;
            }
            speck = p;
        }
        let Some(list) = speck.parent() else {
            return false;
        };
        if list.kind() != "use_list" {
            return false;
        }
        let Some(decl) = enclosing_use(&tree, r.start) else {
            return false;
        };
        // The speck with its path replaced.
        let speck_text = format!(
            "{}{}{}",
            &t[speck.start_byte()..r.start],
            new,
            &t[r.end..speck.end_byte()]
        );
        // The declaration with this speck as its whole tree, keeping
        // attributes and visibility.
        let arg = decl.child_by_field_name("argument");
        let new_decl = arg.map(|a| {
            format!(
                "{}{}{}",
                &t[decl.start_byte()..a.start_byte()],
                speck_text,
                &t[a.end_byte()..decl.end_byte()]
            )
        });
        let attrs = attributes_above(&decl, &t);
        // Remove the speck with a comma beside it.
        let del = with_comma(&t, speck);
        self.doc.edit(f, del.clone(), "");
        self.optimize.insert(f.to_path_buf());
        let m = self.doc.mark(f, del.start..del.start);
        self.optimize_at.push(m);
        if speck_text.contains("::")
            && let Some(nd) = new_decl
        {
            let item = format!("{attrs}{nd}");
            let anchor = info.marks[0];
            self.insert_use_item_text(
                anchor,
                &item,
                &speck_text,
                !attrs.is_empty() || has_vis(&decl),
            );
        }
        true
    }

    /// A trait the code at `mark` uses an item of, imported there unless
    /// it's in scope (`addTraitImportsForReferences`). Its path is from
    /// the target (code that moved) or the source module.
    fn add_trait_import(&mut self, mark: usize, path: &str, moved: bool) {
        self.sync();
        let (f, r) = self.doc.at(mark);
        let Some(md) = self.module_now(&f, r.start) else {
            return;
        };
        let from = if moved {
            &self.mv.target
        } else {
            &self.mv.source
        };
        let Some(tr) = self.m1.resolve(from, &split_path(path), TYPES) else {
            return;
        };
        if self.trait_in_scope(&md, &tr) {
            return;
        }
        self.add_import(mark, path, None);
    }

    fn trait_in_scope(&self, md: &ModId, tr: &Def) -> bool {
        let mut m = Some(md.clone());
        // The module's names (a block's own imports aren't seen).
        if let Some(md) = m.take() {
            let Some(info) = self.m1.module(&md) else {
                return false;
            };
            let Some(src) = self.m1.fs.get(&info.file) else {
                return false;
            };
            let Some(c) = container_node(&src.tree, info.body.clone()) else {
                return false;
            };
            let mut w = c.walk();
            for n in c.named_children(&mut w) {
                if let Some(name) = n.child_by_field_name("name")
                    && n.kind() == "trait_item"
                    && self
                        .m1
                        .resolve(&md, &[txt(&src.text, name).to_string()], TYPES)
                        .as_ref()
                        == Some(tr)
                {
                    return true;
                }
                if n.kind() == "use_declaration"
                    && let Some(arg) = n.child_by_field_name("argument")
                {
                    for leaf in use_tree(arg, &src.text, &[]) {
                        match leaf {
                            UseLeaf::Name { path, .. } => {
                                if self.m1.resolve(&md, &path, TYPES).as_ref() == Some(tr) {
                                    return true;
                                }
                            }
                            UseLeaf::Glob { path, .. } => {
                                if self.m1.glob_names(&md, &path).iter().any(|(_, d)| d == tr) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
        }
        false
    }

    /// `addImport`: `use path [as alias];` in the nearest block with
    /// imports, else the module.
    fn add_import(&mut self, mark: usize, use_path: &str, alias: Option<&str>) {
        if !use_path.contains("::") {
            return;
        }
        let item = match alias {
            Some(a) => format!("use {use_path} as {a};"),
            None => format!("use {use_path};"),
        };
        let speck = match alias {
            Some(a) => format!("{use_path} as {a}"),
            None => use_path.to_string(),
        };
        self.insert_use_item_text(mark, &item, &speck, false);
    }

    /// `insertUseItem`: grouped with an import of the same parent, else
    /// in order among the imports, else first.
    fn insert_use_item_text(&mut self, mark: usize, item: &str, speck: &str, no_group: bool) {
        let (f, r) = self.doc.at(mark);
        let t = self.doc.text(&f).to_string();
        let Some(tree) = parse(&t) else { return };
        let Some(scope) = import_scope(&tree, r.start) else {
            return;
        };
        self.optimize.insert(f.clone());
        self.optimize_at.push(mark);
        let indent = scope_indent(&t, scope);
        let uses: Vec<Node> = {
            let mut w = scope.walk();
            scope
                .named_children(&mut w)
                .filter(|n| n.kind() == "use_declaration")
                .collect()
        };
        // Grouping.
        let new_segs = split_path(speck.split(" as ").next().unwrap_or(speck));
        let alias = speck.split(" as ").nth(1);
        let new_name = match alias {
            Some(a) => format!("{} as {a}", new_segs.last().cloned().unwrap_or_default()),
            None => new_segs.last().cloned().unwrap_or_default(),
        };
        let new_parent: Vec<String> = new_segs[..new_segs.len().saturating_sub(1)].to_vec();
        if !no_group && !new_parent.is_empty() {
            for u in &uses {
                if has_vis(u) || !attributes_above(u, &t).is_empty() {
                    continue;
                }
                let Some(arg) = u.child_by_field_name("argument") else {
                    continue;
                };
                if arg.kind() == "use_wildcard" {
                    continue;
                }
                let (parent, names, group): (Vec<String>, Vec<String>, Option<Node>) =
                    match arg.kind() {
                        "scoped_use_list" => {
                            let p = arg
                                .child_by_field_name("path")
                                .map(|p| split_path(txt(&t, p)))
                                .unwrap_or_default();
                            let Some(l) = arg.child_by_field_name("list") else {
                                continue;
                            };
                            let mut w = l.walk();
                            let names = l
                                .named_children(&mut w)
                                .map(|x| txt(&t, x).to_string())
                                .collect();
                            (p, names, Some(l))
                        }
                        "use_as_clause" => {
                            let p = arg
                                .child_by_field_name("path")
                                .map(|p| split_path(txt(&t, p)))
                                .unwrap_or_default();
                            let a = arg
                                .child_by_field_name("alias")
                                .map(|a| txt(&t, a).to_string())
                                .unwrap_or_default();
                            let last = p.last().cloned().unwrap_or_default();
                            (
                                p[..p.len().saturating_sub(1)].to_vec(),
                                vec![format!("{last} as {a}")],
                                None,
                            )
                        }
                        _ => {
                            let p = split_path(txt(&t, arg));
                            let last = p.last().cloned().unwrap_or_default();
                            (p[..p.len().saturating_sub(1)].to_vec(), vec![last], None)
                        }
                    };
                if parent != new_parent {
                    continue;
                }
                if names.contains(&new_name) {
                    return;
                }
                let sorted = group.is_none_or(|_| is_sorted_specks(&names));
                let mut all = names.clone();
                all.push(new_name.clone());
                if sorted {
                    sort_specks(&mut all);
                }
                let new_arg = format!("{}::{{{}}}", parent.join("::"), all.join(", "));
                self.doc.edit(&f, arg.byte_range(), &new_arg);
                return;
            }
        }
        // In order among the imports.
        if !uses.is_empty() {
            let key = use_key(speck);
            let mut before: Option<Node> = None;
            let mut after: Option<Node> = None;
            for u in &uses {
                let k = u
                    .child_by_field_name("argument")
                    .map(|a| use_key(speck_path(a, &t)))
                    .unwrap_or_default();
                if k < key {
                    before = Some(*u);
                } else if after.is_none() {
                    after = Some(*u);
                }
            }
            if let Some(b) = before {
                let at = b.end_byte();
                // Last of the imports, before an item: a blank line
                // between (the formatter's, around what it inserts).
                let next = b.next_named_sibling();
                let module_scope = matches!(scope.kind(), "source_file" | "declaration_list");
                let gap = next.map(|n| &t[b.end_byte()..n.start_byte()]);
                let blank = module_scope
                    && next.is_some_and(|n| n.kind() != "use_declaration")
                    && gap.is_some_and(|g| g.matches('\n').count() < 2);
                let tail = if blank { "\n" } else { "" };
                self.doc
                    .edit(&f, at..at, &format!("\n{indent}{item}{tail}"));
            } else if let Some(a) = after {
                let at = line_start_after_attrs(a);
                self.doc.edit(&f, at..at, &format!("{item}\n{indent}"));
            }
            return;
        }
        // After `extern crate`s, else before the first item.
        let mut w = scope.walk();
        let kids: Vec<Node> = scope
            .named_children(&mut w)
            .filter(|n| {
                !matches!(
                    n.kind(),
                    "line_comment" | "block_comment" | "inner_attribute_item"
                )
            })
            .collect();
        if let Some(ec) = kids
            .iter()
            .rev()
            .find(|n| n.kind() == "extern_crate_declaration")
        {
            let at = ec.end_byte();
            self.doc.edit(&f, at..at, &format!("\n\n{indent}{item}"));
            return;
        }
        let first = scope_first_item(scope);
        match first {
            Some(at) => self.doc.edit(&f, at..at, &format!("{item}\n\n{indent}")),
            None => {
                // An empty module or block.
                if scope.kind() == "source_file" {
                    let at = t.trim_end().len();
                    let sep = if at == 0 { "" } else { "\n" };
                    self.doc.edit(&f, at..t.len(), &format!("{sep}{item}\n"));
                } else {
                    let open = scope.start_byte() + 1;
                    let close = scope.end_byte() - 1;
                    let outer = &indent[..indent.len().saturating_sub(4)];
                    self.doc
                        .edit(&f, open..close, &format!("\n{indent}{item}\n{outer}"));
                }
            }
        }
    }
}

fn has_vis(n: &Node) -> bool {
    let mut w = n.walk();
    n.children(&mut w)
        .any(|x| x.kind() == "visibility_modifier")
}

fn attributes_above(n: &Node, text: &str) -> String {
    let mut out = Vec::new();
    let mut prev = n.prev_named_sibling();
    let indent = {
        let ls = text[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        text[ls..n.start_byte()].to_string()
    };
    while let Some(p) = prev {
        if p.kind() != "attribute_item" {
            break;
        }
        out.push(format!("{}\n{indent}", txt(text, p)));
        prev = p.prev_named_sibling();
    }
    out.reverse();
    out.concat()
}

fn line_start_after_attrs(n: Node) -> usize {
    let mut start = n.start_byte();
    let mut prev = n.prev_named_sibling();
    while let Some(p) = prev {
        if p.kind() != "attribute_item" {
            break;
        }
        start = p.start_byte();
        prev = p.prev_named_sibling();
    }
    start
}

/// The `use` declaration around byte `at`.
fn enclosing_use(tree: &Tree, at: usize) -> Option<Node<'_>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        if n.kind() == "use_declaration" {
            return Some(n);
        }
        n = n.parent()?;
    }
}

fn decl_is_single(decl: &Node, text: &str, r: Range<usize>) -> bool {
    decl.child_by_field_name("argument").is_some_and(|a| {
        a.kind() != "use_as_clause" && a.byte_range() == r || txt(text, a) == &text[r]
    })
}

/// A node's whole lines (with the line break after it), if it's alone on
/// them.
fn line_range(text: &str, r: Range<usize>) -> Range<usize> {
    let ls = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let le = text[r.end..]
        .find('\n')
        .map_or(text.len(), |i| r.end + i + 1);
    if text[ls..r.start].trim().is_empty() && text[r.end..le].trim().is_empty() {
        // Joined with the previous line's break instead, at the end.
        if le == text.len() && ls > 0 {
            return ls - 1..r.end;
        }
        ls..le
    } else {
        r
    }
}

/// A list element with the comma after it (or before it, if last).
fn with_comma(text: &str, n: Node) -> Range<usize> {
    let mut end = n.end_byte();
    let rest = &text[end..];
    let trimmed = rest.trim_start();
    if trimmed.starts_with(',') {
        end += rest.len() - trimmed.len() + 1;
        let after = &text[end..];
        end += after.len() - after.trim_start_matches([' ', '\t']).len();
        // A list over lines: the line break too.
        if text[end..].starts_with('\n') {
            let ls = text[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
            if text[ls..n.start_byte()].trim().is_empty() {
                return ls..end + 1;
            }
        }
        return n.start_byte()..end;
    }
    // The last: the comma before.
    let before = &text[..n.start_byte()];
    let tb = before.trim_end();
    if tb.ends_with(',') {
        return tb.len() - 1..n.end_byte();
    }
    n.byte_range()
}

/// Where imports for code at `at` go: the innermost block that has
/// imports of its own, else the module.
fn import_scope(tree: &Tree, at: usize) -> Option<Node<'_>> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        if n.kind() == "block" {
            let mut w = n.walk();
            if n.named_children(&mut w)
                .any(|c| c.kind() == "use_declaration")
            {
                return Some(n);
            }
        }
        if n.kind() == "declaration_list" && n.parent().is_some_and(|p| p.kind() == "mod_item") {
            return Some(n);
        }
        if n.kind() == "source_file" {
            return Some(n);
        }
        n = n.parent()?;
    }
}

fn scope_indent(text: &str, scope: Node) -> String {
    if scope.kind() == "source_file" {
        return String::new();
    }
    // The first item's indentation, else the opening line's plus four.
    let mut w = scope.walk();
    if let Some(first) = scope.named_children(&mut w).next() {
        let ls = text[..first.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        if ls > scope.start_byte() {
            return text[ls..first.start_byte()].to_string();
        }
    }
    let ls = text[..scope.start_byte()].rfind('\n').map_or(0, |i| i + 1);
    let base: String = text[ls..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    format!("{base}    ")
}

/// The first item's (or its attributes' and comments') first byte.
fn scope_first_item(scope: Node) -> Option<usize> {
    let mut w = scope.walk();
    let first = scope
        .named_children(&mut w)
        .find(|n| !matches!(n.kind(), "inner_attribute_item" | "shebang"))?;
    Some(first.start_byte())
}

/// A use tree's path, as imports are ordered by (`pathText`): a group's
/// prefix, a renaming's path.
fn speck_path<'t>(a: Node, text: &'t str) -> &'t str {
    match a.kind() {
        "scoped_use_list" | "use_as_clause" => {
            a.child_by_field_name("path").map_or("", |p| txt(text, p))
        }
        "use_wildcard" => txt(text, a).trim_end_matches('*').trim_end_matches("::"),
        _ => txt(text, a),
    }
}

/// Imports' order (`UseItemWrapper`): the standard library, other
/// crates, then `crate::`, `super::`, `self::`; then by path.
fn use_key(path: &str) -> (u8, String) {
    let p = path.trim().trim_start_matches("::");
    let first = p.split("::").next().unwrap_or("");
    let level = match first {
        "std" | "core" | "alloc" => 1,
        "self" => 6,
        "super" => 5,
        "crate" => 4,
        _ => 3,
    };
    (level, p.split_whitespace().collect())
}

/// A use group's names in order (`COMPARATOR_FOR_SPECKS_IN_USE_GROUP`):
/// `self` first, then by path, ignoring case.
fn sort_specks(v: &mut [String]) {
    v.sort_by(|a, b| {
        let ka = (a != "self", a.to_lowercase(), a.clone());
        let kb = (b != "self", b.to_lowercase(), b.clone());
        ka.cmp(&kb)
    });
}

fn is_sorted_specks(v: &[String]) -> bool {
    let mut s = v.to_vec();
    sort_specks(&mut s);
    s == v
}

// ── Imports tidied (`RsImportOptimizer.optimizeUseItems`) ──────────────────

/// In each module of `text`: imports nothing uses removed, groups of one
/// unwrapped, groups sorted (if they were), empty ones removed.
fn optimize_use_items(
    text: &str,
    file: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
    texts: &BTreeMap<PathBuf, String>,
    skip: &dyn Fn(&ModId) -> bool,
    remove_unused: bool,
) -> String {
    let mut text = text.to_string();
    // Repeated until nothing changes: each pass handles one declaration.
    for _ in 0..64 {
        let fs = Fs::with(read, texts);
        fs.set(file, text.clone());
        let model = Model::new(&fs, &[file]);
        let Some(tree) = parse(&text) else {
            return text;
        };
        let Some((r, new)) = next_use_fix(&tree, &text, file, &model, skip, remove_unused) else {
            break;
        };
        text.replace_range(r, &new);
    }
    text
}

/// The first import to change, and how.
fn next_use_fix(
    tree: &Tree,
    text: &str,
    file: &Path,
    model: &Model,
    skip: &dyn Fn(&ModId) -> bool,
    remove_unused: bool,
) -> Option<(Range<usize>, String)> {
    let mut scopes = vec![tree.root_node()];
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        let mut w = n.walk();
        for ch in n.named_children(&mut w) {
            if ch.kind() == "mod_item"
                && let Some(b) = ch.child_by_field_name("body")
            {
                scopes.push(b);
                stack.push(b);
            }
        }
    }
    for scope in scopes {
        let mut w = scope.walk();
        let uses: Vec<Node> = scope
            .named_children(&mut w)
            .filter(|n| n.kind() == "use_declaration")
            .collect();
        for u in uses {
            let Some(arg) = u.child_by_field_name("argument") else {
                continue;
            };
            let md = model.module_at(file, u.start_byte());
            if md.as_ref().is_some_and(skip) {
                continue;
            }
            match fix_tree(
                arg,
                text,
                (scope, u),
                md.as_ref(),
                model,
                &[],
                remove_unused,
            ) {
                Fix::Keep => {}
                Fix::Remove => {
                    // The last of several imports, before other items:
                    // with the whitespace before it, so the blank line
                    // after the imports stays.
                    let r = with_attrs(u);
                    let prev_use = u
                        .prev_named_sibling()
                        .is_some_and(|p| p.kind() == "use_declaration");
                    let next_item = u
                        .next_named_sibling()
                        .is_some_and(|n| n.kind() != "use_declaration");
                    if prev_use && next_item {
                        let before = text[..r.start]
                            .trim_end_matches([' ', '\t', '\n', '\r'])
                            .len();
                        return Some((before..r.end, String::new()));
                    }
                    return Some((removal_range(text, r), String::new()));
                }
                Fix::Replace(r, new) => return Some((r, new)),
            }
        }
    }
    None
}

/// An item removed with the whitespace after it, or before it when it's
/// last in its block (`(useItem.nextSibling as? PsiWhiteSpace)?.delete()`).
fn removal_range(text: &str, r: Range<usize>) -> Range<usize> {
    let after = &text[r.end..];
    let ws = after.len() - after.trim_start().len();
    let next = after.trim_start().chars().next();
    if next.is_none() || next == Some('}') {
        let before = text[..r.start]
            .trim_end_matches([' ', '\t', '\n', '\r'])
            .len();
        // A file's first item: what follows up to the end.
        if next.is_none() && before == 0 {
            return 0..text.len();
        }
        return before..r.end;
    }
    r.start..r.end + ws
}

fn with_attrs(u: Node) -> Range<usize> {
    let start = line_start_after_attrs(u);
    start..u.end_byte()
}

enum Fix {
    Keep,
    Remove,
    Replace(Range<usize>, String),
}

/// `optimizeUseSpeck`, for one tree (`at`: its scope and declaration).
fn fix_tree(
    n: Node,
    text: &str,
    at: (Node, Node),
    md: Option<&ModId>,
    model: &Model,
    prefix: &[String],
    remove_unused: bool,
) -> Fix {
    match n.kind() {
        "scoped_use_list" => {
            let mut p = prefix.to_vec();
            if let Some(pp) = n.child_by_field_name("path") {
                p.extend(split_path(txt(text, pp)));
            }
            let Some(list) = n.child_by_field_name("list") else {
                return Fix::Keep;
            };
            let mut w = list.walk();
            let kids: Vec<Node> = list.named_children(&mut w).collect();
            for k in &kids {
                match fix_tree(*k, text, at, md, model, &p, remove_unused) {
                    Fix::Keep => {}
                    Fix::Remove => return Fix::Replace(with_comma(text, *k), String::new()),
                    r => return r,
                }
            }
            if kids.is_empty() {
                return Fix::Remove;
            }
            // One left: no braces (`a::{b}` → `a::b`; `{self}` → `a`).
            if kids.len() == 1 && kids[0].kind() != "use_list" {
                let path = n
                    .child_by_field_name("path")
                    .map(|x| txt(text, x).to_string());
                let inner = txt(text, kids[0]);
                let new = match (path, inner) {
                    (Some(p), "self") => p,
                    (Some(p), i) => format!("{p}::{i}"),
                    (None, i) => i.to_string(),
                };
                return Fix::Replace(n.byte_range(), new);
            }
            // Sorted.
            let names: Vec<String> = kids.iter().map(|k| txt(text, *k).to_string()).collect();
            let mut sorted = names.clone();
            sort_specks(&mut sorted);
            if sorted != names && !txt(text, list).contains('\n') {
                return Fix::Replace(list.byte_range(), format!("{{{}}}", sorted.join(", ")));
            }
            Fix::Keep
        }
        "use_list" => {
            let mut w = n.walk();
            let kids: Vec<Node> = n.named_children(&mut w).collect();
            for k in &kids {
                match fix_tree(*k, text, at, md, model, prefix, remove_unused) {
                    Fix::Keep => {}
                    Fix::Remove => return Fix::Replace(with_comma(text, *k), String::new()),
                    r => return r,
                }
            }
            if kids.is_empty() {
                return Fix::Remove;
            }
            Fix::Keep
        }
        _ => {
            if !remove_unused || used(n, text, at.0, at.1, md, model, prefix) {
                Fix::Keep
            } else {
                Fix::Remove
            }
        }
    }
}

/// Whether an import leaf is used in its scope: its name appears in the
/// scope's code (not its imports, not inner modules); a glob, if a name
/// it brings does, or it's an enum's; what doesn't resolve counts as used.
fn used(
    n: Node,
    text: &str,
    scope: Node,
    decl: Node,
    md: Option<&ModId>,
    model: &Model,
    prefix: &[String],
) -> bool {
    let leaves = use_tree(n, text, prefix);
    let Some(md) = md else { return true };
    let names = scope_names(scope, text);
    for leaf in leaves {
        match leaf {
            UseLeaf::Name { path, name, .. } => {
                let std = matches!(
                    path.first().map(String::as_str),
                    Some("std" | "core" | "alloc")
                );
                let resolves = model.resolve(md, &path, TYPES | VALUES | MACROS).is_some()
                    || path.last().is_some_and(|l| l == "self")
                        && model.resolve(md, &path[..path.len() - 1], TYPES).is_some();
                if !resolves && !std {
                    return true;
                }
                if names.contains(&name) {
                    return true;
                }
                // A trait: used by calling its items.
                if let Some(d) = model.resolve(md, &path, TYPES)
                    && d.kind == "trait"
                    && trait_item_names(model, &d)
                        .iter()
                        .any(|n| names.contains(n))
                {
                    return true;
                }
                // Another import continuing it (`use a; use a::b;`).
                if used_by_other_use(scope, text, decl, &name) {
                    return true;
                }
                // Glob re-exports and `pub use` keep it.
                if has_vis(&decl) {
                    return true;
                }
            }
            UseLeaf::Glob { path, .. } => {
                if has_vis(&decl) {
                    return true;
                }
                let Some(base) = model.resolve(md, &path, TYPES) else {
                    return true;
                };
                if base.kind == "enum" {
                    return true;
                }
                for (nm, _) in model.glob_names(md, &path) {
                    if names.contains(&nm) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn trait_item_names(model: &Model, tr: &Def) -> Vec<String> {
    let Some(src) = model.fs.get(&tr.file) else {
        return Vec::new();
    };
    let Some(n) = node_at(&src.tree, tr.start, "trait_item") else {
        return Vec::new();
    };
    let Some(body) = n.child_by_field_name("body") else {
        return Vec::new();
    };
    let mut w = body.walk();
    body.named_children(&mut w)
        .filter_map(|it| {
            it.child_by_field_name("name")
                .map(|x| txt(&src.text, x).to_string())
        })
        .collect()
}

fn used_by_other_use(scope: Node, text: &str, decl: Node, name: &str) -> bool {
    let mut w = scope.walk();
    for u in scope.named_children(&mut w) {
        if u.kind() != "use_declaration" || u.id() == decl.id() {
            continue;
        }
        if let Some(arg) = u.child_by_field_name("argument") {
            let t = txt(text, arg);
            let first = t
                .trim_start_matches("::")
                .split("::")
                .next()
                .unwrap_or("")
                .trim();
            if first == name && t.contains("::") {
                return true;
            }
        }
    }
    false
}

/// The names a scope's code (not imports, not inner modules) mentions.
fn scope_names(scope: Node, text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut stack: Vec<Node> = {
        let mut w = scope.walk();
        scope
            .named_children(&mut w)
            .filter(|n| n.kind() != "use_declaration")
            .collect()
    };
    while let Some(n) = stack.pop() {
        if n.kind() == "mod_item" && n.child_by_field_name("body").is_some() {
            continue;
        }
        if matches!(
            n.kind(),
            "identifier" | "type_identifier" | "field_identifier"
        ) {
            out.insert(txt(text, n).to_string());
        }
        let mut w = n.walk();
        for ch in n.children(&mut w) {
            stack.push(ch);
        }
    }
    out
}

/// `close_empty_modules`, but not in the modules `skip` names.
fn close_empty_modules_except(
    text: &str,
    file: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
    texts: &BTreeMap<PathBuf, String>,
    skip: &dyn Fn(&ModId) -> bool,
) -> String {
    let mut text = text.to_string();
    let mut kept: HashSet<usize> = HashSet::new();
    for _ in 0..256 {
        let Some(tree) = parse(&text) else {
            return text;
        };
        let fs = Fs::with(read, texts);
        fs.set(file, text.clone());
        let model = Model::new(&fs, &[file]);
        let mut found = None;
        let mut stack = vec![tree.root_node()];
        while let Some(n) = stack.pop() {
            if n.kind() == "declaration_list"
                && n.parent().is_some_and(|p| p.kind() == "mod_item")
                && n.byte_range().len() > 2
                && text[n.start_byte() + 1..n.end_byte() - 1].trim().is_empty()
                && !kept.contains(&n.start_byte())
            {
                let m = model.module_at(file, n.start_byte() + 1);
                if m.as_ref().is_some_and(skip) {
                    kept.insert(n.start_byte());
                } else {
                    found = Some(n.start_byte() + 1..n.end_byte() - 1);
                    break;
                }
            }
            let mut w = n.walk();
            for ch in n.named_children(&mut w) {
                stack.push(ch);
            }
        }
        match found {
            Some(r) => {
                let len = r.len();
                kept = kept
                    .into_iter()
                    .map(|k| if k > r.start { k - len } else { k })
                    .collect();
                text.replace_range(r, "");
            }
            None => break,
        }
    }
    if text.trim().is_empty() {
        return String::new();
    }
    text
}

/// `mod m {\n}` (only whitespace inside) as `mod m {}`.
fn close_empty_modules(text: &str) -> String {
    let mut text = text.to_string();
    loop {
        let Some(tree) = parse(&text) else {
            return text;
        };
        let mut found = None;
        let mut stack = vec![tree.root_node()];
        while let Some(n) = stack.pop() {
            if n.kind() == "declaration_list"
                && n.parent().is_some_and(|p| p.kind() == "mod_item")
                && n.byte_range().len() > 2
                && text[n.start_byte() + 1..n.end_byte() - 1].trim().is_empty()
            {
                found = Some(n.start_byte() + 1..n.end_byte() - 1);
                break;
            }
            let mut w = n.walk();
            for ch in n.named_children(&mut w) {
                stack.push(ch);
            }
        }
        match found {
            Some(r) => text.replace_range(r, ""),
            None => break,
        }
    }
    // A file left with nothing but whitespace: empty.
    if text.trim().is_empty() {
        return String::new();
    }
    text
}

/// A new file for the items (`getOrCreateTargetMod`): empty, declared by
/// a `mod` in its parent module's file unless it's a crate root
/// (`src/lib.rs`, `src/main.rs`). The file and the files' new texts.
pub fn create_target(
    path: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
) -> Result<(PathBuf, Vec<(PathBuf, String)>), String> {
    if read(path).is_some() {
        return Ok((path.to_path_buf(), Vec::new()));
    }
    let dir = path.parent().ok_or("No folder")?;
    let file_name = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (name, parent_dir) = if file_name == "mod.rs" {
        (
            dir.file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default(),
            dir.parent().ok_or("No folder")?.to_path_buf(),
        )
    } else {
        (
            file_name.trim_end_matches(".rs").to_string(),
            dir.to_path_buf(),
        )
    };
    let is_src = parent_dir.file_name().is_some_and(|n| n == "src")
        && parent_dir
            .parent()
            .is_some_and(|p| p.join("Cargo.toml").is_file());
    if is_src && file_name != "mod.rs" && matches!(name.as_str(), "lib" | "main") {
        return Ok((
            path.to_path_buf(),
            vec![(path.to_path_buf(), String::new())],
        ));
    }
    let parent = if is_src {
        [parent_dir.join("lib.rs"), parent_dir.join("main.rs")]
            .into_iter()
            .find(|p| read(p).is_some())
    } else {
        let d = parent_dir.clone();
        let n = d
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        [d.with_file_name(format!("{n}.rs")), d.join("mod.rs")]
            .into_iter()
            .find(|p| read(p).is_some())
    }
    .ok_or("No module to declare the new file in")?;
    if !super::change_signature::is_identifier_pub(&name) {
        return Err(format!("{name} isn't a valid module name"));
    }
    let text = read(&parent).unwrap_or_default();
    let tree = parse(&text).ok_or("Can't read the parent module")?;
    let mut w = tree.root_node().walk();
    let last_decl = tree
        .root_node()
        .named_children(&mut w)
        .filter(|n| n.kind() == "mod_item" && n.child_by_field_name("body").is_none())
        .last();
    let new = match last_decl {
        Some(d) => {
            let mut t = text.clone();
            t.insert_str(d.end_byte(), &format!("\nmod {name};"));
            t
        }
        None if text.trim().is_empty() => format!("mod {name};\n"),
        None => {
            let first = {
                let mut w = tree.root_node().walk();
                tree.root_node()
                    .named_children(&mut w)
                    .find(|n| {
                        !(n.kind() == "inner_attribute_item" || txt(&text, *n).starts_with("//!"))
                    })
                    .map_or(0, |n| n.start_byte())
            };
            let mut t = text.clone();
            t.insert_str(first, &format!("mod {name};\n\n"));
            t
        }
    };
    Ok((
        path.to_path_buf(),
        vec![(parent, new), (path.to_path_buf(), String::new())],
    ))
}
