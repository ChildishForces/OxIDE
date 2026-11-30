//! Move (F6, D-604) for Rust, RustRover's: a module's item (a function,
//! type, trait, constant, static, alias or macro) to another module file
//! of the same package. The edits:
//!
//! - the item (with its attributes and doc comments) cut from its file
//!   and added at the end of the target's;
//! - `pub(crate)` added if it had no visibility and is used outside its
//!   file;
//! - each reference the server found: a path to it (`state::Item`,
//!   `crate::state::Item`, `super::Item`) or a `use` of it points at the
//!   new module; in a `use` group it's taken out and imported on a line
//!   of its own; in the target, imports of it are dropped;
//! - the old file imports it if it still names it;
//! - the target imports what the item names: the old file's `use`s of
//!   those names, and the old module's other items it uses.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::{Node, Parser, Tree};
use oxide_workbench::language::{FileEdits, MoveInput};

const ITEMS: &[&str] = &[
    "function_item",
    "struct_item",
    "enum_item",
    "union_item",
    "trait_item",
    "const_item",
    "static_item",
    "type_item",
    "macro_definition",
];

fn parse(text: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

/// The module item whose name is at byte `at`: (item, name).
fn item_node<'t>(tree: &'t Tree, at: usize) -> Option<(Node<'t>, Node<'t>)> {
    let mut n = tree.root_node().named_descendant_for_byte_range(at, at)?;
    loop {
        if ITEMS.contains(&n.kind()) {
            // At the file's top level only (not in an impl or a function).
            if n.parent()?.kind() != "source_file" {
                return None;
            }
            let name = n.child_by_field_name("name")?;
            return (name.start_byte() <= at && at <= name.end_byte()).then_some((n, name));
        }
        n = n.parent()?;
    }
}

/// The name of the item that can move at byte `at`.
pub fn item_at(text: &str, at: usize) -> Option<String> {
    let tree = parse(text)?;
    let (_, name) = item_node(&tree, at)?;
    Some(text[name.byte_range()].to_string())
}

/// The package's folder (its `Cargo.toml`'s) for `file`.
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

/// The module path of a file under `src/` (`crate`, `crate::a::b`).
pub fn module_path(package: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(package.join("src")).ok()?;
    let mut parts: Vec<String> = rel
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let last = parts.pop()?;
    let stem = last.strip_suffix(".rs")?;
    let root = parts.is_empty() && matches!(stem, "lib" | "main");
    if !root && stem != "mod" {
        parts.push(stem.to_string());
    }
    Some(
        std::iter::once("crate".to_string())
            .chain(parts)
            .collect::<Vec<_>>()
            .join("::"),
    )
}

/// The files the item can move to: the package's other `.rs` files under
/// `src/`, sorted.
pub fn targets(source: &Path) -> Vec<PathBuf> {
    let Some(pkg) = package_of(source) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut dirs = vec![pkg.join("src")];
    while let Some(d) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") && p != source {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Where a file's `use` lines end (after the last top-level `use`), else
/// after its inner attributes and doc comments; and the text that goes
/// before an import added there.
fn import_at(tree: &Tree, text: &str) -> usize {
    let root = tree.root_node();
    let mut c = root.walk();
    let mut at = 0;
    for n in root.named_children(&mut c) {
        match n.kind() {
            "use_declaration" | "inner_attribute_item" => at = n.end_byte(),
            "line_comment" | "block_comment" if text[n.byte_range()].starts_with("//!") => {
                at = n.end_byte()
            }
            _ => {}
        }
    }
    if at == 0 {
        return 0; // nothing before: the top
    }
    // After the line it ends on.
    text[at..].find('\n').map_or(text.len(), |i| at + i + 1)
}

/// The item's bytes with the attributes and comments right above it, and
/// the line break after it.
fn item_span(item: Node, text: &str) -> Range<usize> {
    let mut start = item.start_byte();
    let mut prev = item.prev_sibling();
    while let Some(p) = prev {
        if !matches!(
            p.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        ) {
            break;
        }
        // Only those right above (no blank line between).
        if text[p.end_byte()..start].matches('\n').count() > 1 {
            break;
        }
        start = p.start_byte();
        prev = p.prev_sibling();
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let mut end = item.end_byte();
    if text[end..].starts_with('\n') {
        end += 1;
    }
    // A blank line after it goes too.
    if text[end..].starts_with('\n') {
        end += 1;
    }
    line_start..end
}

/// Names a node's text uses (identifiers and type names).
fn names_in(node: Node, text: &str, out: &mut BTreeSet<String>) {
    if matches!(node.kind(), "identifier" | "type_identifier") {
        out.insert(text[node.byte_range()].to_string());
    }
    let mut c = node.walk();
    for ch in node.children(&mut c) {
        names_in(ch, text, out);
    }
}

/// The last name a `use` brings in for each of its leaves, with the
/// leaf's text: `use a::{B, c::D as E}` gives `B` and `E`.
fn use_names(n: Node, text: &str, out: &mut Vec<String>) {
    match n.kind() {
        "use_as_clause" => {
            if let Some(a) = n.child_by_field_name("alias") {
                out.push(text[a.byte_range()].to_string());
            }
        }
        "scoped_identifier" => {
            if let Some(a) = n.child_by_field_name("name") {
                out.push(text[a.byte_range()].to_string());
            }
        }
        "identifier" => out.push(text[n.byte_range()].to_string()),
        _ => {
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                use_names(ch, text, out);
            }
        }
    }
}

/// The edits that move the item at `input.at`.
pub fn plan(input: &MoveInput) -> Result<Vec<FileEdits>, String> {
    let (src_path, src) = &input.source;
    let (dst_path, dst) = &input.target;
    let pkg = package_of(src_path).ok_or("The file isn't in a Cargo package")?;
    if package_of(dst_path).as_deref() != Some(pkg.as_path()) {
        return Err("Move to a file of the same package".into());
    }
    let old_mod = module_path(&pkg, src_path).ok_or("The file isn't a module under src/")?;
    let new_mod = module_path(&pkg, dst_path).ok_or("The target isn't a module under src/")?;
    let tree = parse(src).ok_or("Can't read the file")?;
    let (item, name_node) = item_node(&tree, input.at)
        .ok_or("Put the caret on the name of an item at the top of its file")?;
    let name = src[name_node.byte_range()].to_string();
    let span = item_span(item, src);
    let mut item_text = src[span.clone()].to_string();

    // Used outside its file: at least crate-visible.
    let elsewhere = input.refs.iter().any(|(p, ..)| p != src_path);
    let mut c = item.walk();
    let has_vis = item
        .children(&mut c)
        .any(|n| n.kind() == "visibility_modifier");
    if elsewhere && !has_vis {
        let at = item.start_byte() - span.start;
        item_text.insert_str(at, "pub(crate) ");
    }

    let mut edits: Vec<FileEdits> = Vec::new();
    let mut push =
        |path: &Path, r: Range<usize>, t: String| match edits.iter_mut().find(|(p, _)| p == path) {
            Some((_, v)) => v.push((r, t)),
            None => edits.push((path.to_path_buf(), vec![(r, t)])),
        };
    let import = |m: &str| format!("use {m}::{name};\n");

    // References: paths and uses.
    let mut source_still_names = false;
    for (path, text, r) in &input.refs {
        if path == src_path && span.start <= r.start && r.end <= span.end {
            continue; // inside the item itself (its name, recursion)
        }
        let Some(t) = parse(text) else { continue };
        let Some(n) = t
            .root_node()
            .named_descendant_for_byte_range(r.start, r.end)
        else {
            continue;
        };
        let in_use = {
            let mut a = n.parent();
            let mut found = None;
            while let Some(p) = a {
                if p.kind() == "use_declaration" {
                    found = Some(p);
                    break;
                }
                a = p.parent();
            }
            found
        };
        let parent = n.parent();
        let scoped = parent
            .filter(|p| p.kind() == "scoped_identifier" || p.kind() == "scoped_type_identifier");
        if let Some(u) = in_use {
            if path == dst_path {
                // An import of it in its new home: gone.
                let mut names = Vec::new();
                use_names(u, text, &mut names);
                if names.len() == 1 {
                    let mut e = u.end_byte();
                    if text[e..].starts_with('\n') {
                        e += 1;
                    }
                    push(path, u.start_byte()..e, String::new());
                } else {
                    push(path, leaf_with_comma(n, text), String::new());
                }
                continue;
            }
            let in_group = {
                let mut a = n.parent();
                let mut g = false;
                while let Some(p) = a {
                    if p.kind() == "use_list" {
                        g = true;
                        break;
                    }
                    a = p.parent();
                }
                g
            };
            match scoped {
                // `use a::b::Name;` or `use a::b::Name as N;`: the path
                // becomes the new module's.
                Some(s) if s.child_by_field_name("name") == Some(n) && !in_group => {
                    push(path, s.byte_range(), format!("{new_mod}::{name}"));
                }
                // In a group `use a::{X, Name}`: out of it, on its own line.
                _ => {
                    push(path, leaf_with_comma(n, text), String::new());
                    let e = u.end_byte();
                    let line_end = text[e..].find('\n').map_or(text.len(), |i| e + i + 1);
                    push(path, line_end..line_end, import(&new_mod));
                }
            }
            continue;
        }
        if let Some(s) = scoped
            && s.child_by_field_name("name") == Some(n)
        {
            // `module::Name` in code: the new module's path.
            if let Some(p) = s.child_by_field_name("path") {
                push(path, p.byte_range(), new_mod.clone());
            }
            continue;
        }
        // A bare name: through an import (rewritten above) or, in the old
        // file, its own module's.
        if path == src_path {
            source_still_names = true;
        }
    }
    if source_still_names {
        let at = import_at(&tree, src);
        push(src_path, at..at, import(&new_mod));
    }

    // Cut from the old file.
    push(src_path, span.clone(), String::new());

    // What the item needs in its new file: the old file's imports of the
    // names it uses, and the old module's other items it names.
    // Its attributes and doc comments too (a derive's names).
    let mut used = BTreeSet::new();
    let moved_text = &src[span.clone()];
    if let Some(t) = parse(moved_text) {
        names_in(t.root_node(), moved_text, &mut used);
    }
    used.remove(&name);
    let dst_tree = parse(dst).ok_or("Can't read the target")?;
    let mut have = Vec::new();
    {
        let root = dst_tree.root_node();
        let mut c = root.walk();
        for n in root.named_children(&mut c) {
            if n.kind() == "use_declaration" {
                use_names(n, dst, &mut have);
            } else if let Some(nm) = n.child_by_field_name("name") {
                have.push(dst[nm.byte_range()].to_string());
            }
        }
    }
    let mut imports = String::new();
    let mut sibling_vis = Vec::new();
    let root = tree.root_node();
    let mut c = root.walk();
    for n in root.named_children(&mut c) {
        if n.id() == item.id() {
            continue;
        }
        if n.kind() == "use_declaration" {
            let mut names = Vec::new();
            use_names(n, src, &mut names);
            if names.iter().any(|x| used.contains(x) && !have.contains(x)) {
                imports.push_str(&needed_use(n, src, &used));
                imports.push('\n');
            }
        } else if ITEMS.contains(&n.kind())
            && let Some(nm) = n.child_by_field_name("name")
        {
            let sibling = &src[nm.byte_range()];
            if used.contains(sibling) && !have.iter().any(|h| h == sibling) {
                imports.push_str(&format!("use {old_mod}::{sibling};\n"));
                // Seen from the new module: at least crate-visible.
                let mut c2 = n.walk();
                if !n
                    .children(&mut c2)
                    .any(|k| k.kind() == "visibility_modifier")
                {
                    sibling_vis.push(n.start_byte());
                }
            }
        }
    }
    if !imports.is_empty() {
        let at = import_at(&dst_tree, dst);
        push(dst_path, at..at, imports);
    }
    for at in sibling_vis {
        push(src_path, at..at, "pub(crate) ".into());
    }
    let end = dst.len();
    let sep = if dst.is_empty() || dst.ends_with("\n\n") {
        ""
    } else if dst.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    push(
        dst_path,
        end..end,
        format!(
            "{sep}{}",
            item_text.trim_end_matches('\n').to_string() + "\n"
        ),
    );
    Ok(edits)
}

/// A `use` cut down to the names in `used`: `use a::{B, C};` with only
/// `B` used is `use a::B;`. Others as written.
fn needed_use(u: Node, text: &str, used: &BTreeSet<String>) -> String {
    let Some(arg) = u.child_by_field_name("argument") else {
        return text[u.byte_range()].to_string();
    };
    if arg.kind() != "scoped_use_list" {
        return text[u.byte_range()].to_string();
    }
    let (Some(path), Some(list)) = (
        arg.child_by_field_name("path"),
        arg.child_by_field_name("list"),
    ) else {
        return text[u.byte_range()].to_string();
    };
    let mut c = list.walk();
    let leaves: Vec<&str> = list
        .named_children(&mut c)
        .filter(|leaf| {
            let mut names = Vec::new();
            use_names(*leaf, text, &mut names);
            names.iter().any(|n| used.contains(n))
        })
        .map(|leaf| &text[leaf.byte_range()])
        .collect();
    let path = &text[path.byte_range()];
    match leaves.as_slice() {
        [] => text[u.byte_range()].to_string(),
        [one] => format!("use {path}::{one};"),
        many => format!("use {path}::{{{}}};", many.join(", ")),
    }
}

/// A group's leaf with the comma (and space) beside it.
fn leaf_with_comma(n: Node, text: &str) -> Range<usize> {
    // The leaf itself: the name, or the `x::Name` / `Name as N` it's in.
    let mut leaf = n;
    while let Some(p) = leaf.parent() {
        if p.kind() == "use_list" {
            break;
        }
        leaf = p;
    }
    let r = leaf.byte_range();
    let after = &text[r.end..];
    let trimmed = after.trim_start_matches([' ', '\n']);
    if let Some(rest) = trimmed.strip_prefix(',') {
        let skip = after.len() - rest.len();
        let ws = rest.len() - rest.trim_start_matches([' ', '\n']).len();
        return r.start..r.end + skip + ws;
    }
    let before = &text[..r.start];
    let trimmed = before.trim_end_matches([' ', '\n']);
    match trimmed.strip_suffix(',') {
        Some(b) => b.len()..r.end,
        None => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxide-move-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        dir
    }

    fn apply(text: &str, edits: &[FileEdits], path: &Path) -> String {
        let mut e: Vec<(Range<usize>, String)> = edits
            .iter()
            .filter(|(p, _)| p == path)
            .flat_map(|(_, e)| e.clone())
            .collect();
        e.sort_by_key(|(r, _)| std::cmp::Reverse((r.start, r.end)));
        let mut out = text.to_string();
        for (r, t) in e {
            out.replace_range(r, &t);
        }
        out
    }

    /// What a derive names comes along: its import.
    #[test]
    fn a_derive_brings_its_import() {
        let dir = pkg().join("d");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"d\"\n").unwrap();
        let (models, state) = (dir.join("src/models.rs"), dir.join("src/state.rs"));
        let src = "use serde::{Deserialize, Serialize};\n\n#[derive(Debug, Deserialize)]\npub struct Update {\n    pub done: bool,\n}\n";
        let dst = "pub struct State;\n";
        let at = src.find("Update").unwrap();
        let edits = plan(&MoveInput {
            source: (models.clone(), src.into()),
            at,
            target: (state.clone(), dst.into()),
            refs: vec![(models.clone(), src.into(), at..at + 6)],
        })
        .unwrap();
        assert_eq!(
            apply(dst, &edits, &state),
            "use serde::Deserialize;\npub struct State;\n\n#[derive(Debug, Deserialize)]\npub struct Update {\n    pub done: bool,\n}\n"
        );
        assert_eq!(
            apply(src, &edits, &models),
            "use serde::{Deserialize, Serialize};\n\n"
        );
    }

    #[test]
    fn module_paths() {
        let p = Path::new("/p");
        assert_eq!(
            module_path(p, Path::new("/p/src/lib.rs")).as_deref(),
            Some("crate")
        );
        assert_eq!(
            module_path(p, Path::new("/p/src/state.rs")).as_deref(),
            Some("crate::state")
        );
        assert_eq!(
            module_path(p, Path::new("/p/src/routes/mod.rs")).as_deref(),
            Some("crate::routes")
        );
        assert_eq!(
            module_path(p, Path::new("/p/src/routes/todos.rs")).as_deref(),
            Some("crate::routes::todos")
        );
        assert_eq!(module_path(p, Path::new("/p/tests/a.rs")), None);
    }

    /// A function moved: cut with its doc comment, made crate-visible,
    /// added to the target with what it needs; a `use` of it rewritten, a
    /// group's taken apart, a qualified path pointed at the new module,
    /// the target's own import of it dropped, the old file importing it.
    #[test]
    fn moving_rewrites_references() {
        let dir = pkg();
        let (state, models, todos) = (
            dir.join("src/state.rs"),
            dir.join("src/models.rs"),
            dir.join("src/routes/todos.rs"),
        );
        let src = "use std::collections::HashMap;\nuse uuid::Uuid;\n\nstruct Store;\n\n/// Makes an id.\nfn make_id(m: &HashMap<Uuid, Store>) -> Uuid {\n    Uuid::nil()\n}\n\nfn other() {\n    make_id(&HashMap::new());\n}\n";
        let dst = "use crate::state::make_id;\n\npub struct Todo;\n";
        let routes = "use crate::state::{other, make_id};\nuse crate::state::make_id as mk;\n\nfn r() {\n    crate::state::make_id(&Default::default());\n}\n";
        let at = |t: &str, s: &str, nth: usize| t.match_indices(s).nth(nth).unwrap().0;
        let r = |t: &str, nth: usize| at(t, "make_id", nth)..at(t, "make_id", nth) + 7;
        let input = MoveInput {
            source: (state.clone(), src.into()),
            at: at(src, "make_id", 0) + 2,
            target: (models.clone(), dst.into()),
            refs: vec![
                (state.clone(), src.into(), r(src, 0)),
                (state.clone(), src.into(), r(src, 1)),
                (models.clone(), dst.into(), r(dst, 0)),
                (todos.clone(), routes.into(), r(routes, 0)),
                (todos.clone(), routes.into(), r(routes, 1)),
                (todos.clone(), routes.into(), r(routes, 2)),
            ],
        };
        let edits = plan(&input).unwrap();
        assert_eq!(
            apply(src, &edits, &state),
            "use std::collections::HashMap;\nuse uuid::Uuid;\nuse crate::models::make_id;\n\npub(crate) struct Store;\n\nfn other() {\n    make_id(&HashMap::new());\n}\n"
        );
        assert_eq!(
            apply(dst, &edits, &models),
            "use std::collections::HashMap;\nuse uuid::Uuid;\nuse crate::state::Store;\n\npub struct Todo;\n\n/// Makes an id.\npub(crate) fn make_id(m: &HashMap<Uuid, Store>) -> Uuid {\n    Uuid::nil()\n}\n"
        );
        assert_eq!(
            apply(routes, &edits, &todos),
            "use crate::state::{other};\nuse crate::models::make_id;\nuse crate::models::make_id as mk;\n\nfn r() {\n    crate::models::make_id(&Default::default());\n}\n"
        );
        assert_eq!(
            item_at(src, at(src, "make_id", 0)).as_deref(),
            Some("make_id")
        );
        assert!(
            item_at(src, at(src, "make_id", 1)).is_none(),
            "a call isn't the item"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
