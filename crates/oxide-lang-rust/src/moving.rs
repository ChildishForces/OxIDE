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
//!
//! Several items, a new file and another package (D-608): items in a
//! selection move one after another; a new module file is made beside the
//! item's own module and declared; to another package of the workspace,
//! paths name that crate (`models::Todo` from outside it), the item is
//! `pub` and so are the modules on its way, after checking that every
//! package using it depends on that one and that the target has what the
//! item uses.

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

/// The items that can move within `range` of `text` (any part of them):
/// each name and its byte.
pub fn items_in(text: &str, range: Range<usize>) -> Vec<(String, usize)> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let root = tree.root_node();
    let mut c = root.walk();
    root.named_children(&mut c)
        .filter(|n| ITEMS.contains(&n.kind()))
        .filter(|n| n.start_byte() < range.end.max(range.start + 1) && range.start < n.end_byte())
        .filter_map(|n| {
            let name = n.child_by_field_name("name")?;
            Some((text[name.byte_range()].to_string(), name.start_byte()))
        })
        .collect()
}

/// A package's crate name (its `[package]` name, `-` as `_`).
fn crate_name(package: &Path) -> Option<String> {
    let text = std::fs::read_to_string(package.join("Cargo.toml")).ok()?;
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
            return Some(v.trim().trim_matches('"').replace('-', "_"));
        }
    }
    None
}

/// Whether `package`'s manifest names `dep` (`-` and `_` alike) in a
/// dependency table.
fn depends_on(package: &Path, dep: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(package.join("Cargo.toml")) else {
        return false;
    };
    let norm = |s: &str| s.replace('-', "_");
    let dep = norm(dep);
    let mut in_deps = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            let table = t.trim_matches(['[', ']']);
            if let Some(name) = table
                .strip_prefix("dependencies.")
                .or_else(|| table.strip_prefix("dev-dependencies."))
                && norm(name) == dep
            {
                return true;
            }
            in_deps = table.ends_with("dependencies");
            continue;
        }
        if in_deps {
            let key: String = t
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !key.is_empty() && norm(&key) == dep {
                return true;
            }
        }
    }
    false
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

/// The files the item can move to: the other `.rs` files under `src/` of
/// its package, then of the workspace's other packages (D-608), sorted
/// within each.
pub fn targets(source: &Path) -> Vec<PathBuf> {
    let Some(pkg) = package_of(source) else {
        return Vec::new();
    };
    let mut out = src_files(&pkg, source);
    let root = crate::workspace_root(source).unwrap_or_else(|| pkg.clone());
    for other in packages_under(&root) {
        if other != pkg {
            out.extend(src_files(&other, source));
        }
    }
    out
}

/// The packages in a workspace's folder (not in `target` or hidden ones).
fn packages_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        if d.join("Cargo.toml").is_file() && d.join("src").is_dir() {
            out.push(d.clone());
        }
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() && !name.starts_with('.') && name != "target" && name != "src" {
                dirs.push(p);
            }
        }
    }
    out.sort();
    out
}

/// A package's `.rs` files under `src/` but `skip`, sorted.
fn src_files(pkg: &Path, skip: &Path) -> Vec<PathBuf> {
    let source = skip;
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

/// A new module file `name` beside `source`'s module (D-608): its path,
/// and the edit declaring it in the parent module's file.
pub fn new_target(
    source: &Path,
    name: &str,
    text_of: &dyn Fn(&Path) -> Option<String>,
) -> Result<(PathBuf, Vec<FileEdits>), String> {
    let ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(format!(
            "`{name}` isn't a module name (lowercase, digits and _)"
        ));
    }
    let pkg = package_of(source).ok_or("The file isn't in a Cargo package")?;
    let src = pkg.join("src");
    let rel = source
        .strip_prefix(&src)
        .map_err(|_| "The file isn't under src/".to_string())?;
    let root_file = |dir: &Path| {
        ["lib.rs", "main.rs"]
            .into_iter()
            .map(|f| dir.join(f))
            .find(|p| p.is_file())
    };
    let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let is_root = rel.components().count() == 1 && matches!(stem, "lib" | "main");
    // Beside the source's module: the folder its siblings are in, and the
    // file that declares them.
    let (dir, decl, nested) = if is_root {
        (src.clone(), source.to_path_buf(), false)
    } else {
        let mut dir = source.parent().unwrap_or(&src).to_path_buf();
        if stem == "mod" {
            dir = dir.parent().unwrap_or(&src).to_path_buf();
        }
        let decl = if dir == src {
            root_file(&src).ok_or("The package has no lib.rs or main.rs")?
        } else {
            let as_file = dir.with_extension("rs");
            if as_file.is_file() {
                as_file
            } else {
                dir.join("mod.rs")
            }
        };
        let nested = dir != src;
        (dir, decl, nested)
    };
    let target = dir.join(format!("{name}.rs"));
    if target.exists() || dir.join(name).join("mod.rs").exists() {
        return Err(format!("{name}.rs is there already"));
    }
    let text = text_of(&decl).ok_or("Can't read the parent module's file")?;
    let tree = parse(&text).ok_or("Can't read the parent module's file")?;
    // After the last `mod` declaration, else after the imports.
    let root = tree.root_node();
    let mut c = root.walk();
    let after_mods = root
        .named_children(&mut c)
        .filter(|n| n.kind() == "mod_item")
        .map(|n| n.end_byte())
        .last()
        .map(|e| text[e..].find('\n').map_or(text.len(), |i| e + i + 1));
    let at = after_mods.unwrap_or_else(|| import_at(&tree, &text));
    let vis = if nested { "pub(crate) " } else { "" };
    let mut line = format!("{vis}mod {name};\n");
    if after_mods.is_none() && at > 0 && !text[..at].ends_with("\n\n") {
        line.insert(0, '\n');
    }
    Ok((target, vec![(decl, vec![(at..at, line)])]))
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
        // A group's path isn't a name it brings in (D-609).
        "scoped_use_list" => {
            if let Some(list) = n.child_by_field_name("list") {
                use_names(list, text, out);
            }
        }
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
    let dst_pkg = package_of(dst_path).ok_or("The target isn't in a Cargo package")?;
    let cross = dst_pkg != pkg;
    let old_mod = module_path(&pkg, src_path).ok_or("The file isn't a module under src/")?;
    let new_mod = module_path(&dst_pkg, dst_path).ok_or("The target isn't a module under src/")?;
    // To another package (D-608): its crate's name, as seen from outside.
    let dst_crate = if cross {
        if !dst_pkg.join("src/lib.rs").is_file() {
            return Err(format!(
                "{} isn't a library: other packages can't use what's in it",
                dst_pkg
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ));
        }
        crate_name(&dst_pkg).ok_or("Can't read the target package's name")?
    } else {
        String::new()
    };
    // The new module's path as written in `file`.
    let path_in = |file: &Path| -> String {
        if !cross || package_of(file).as_deref() == Some(dst_pkg.as_path()) {
            new_mod.clone()
        } else {
            new_mod.replacen("crate", &dst_crate, 1)
        }
    };
    if cross {
        // Every package using it must depend on the target's.
        let mut missing: Vec<String> = Vec::new();
        for (p, ..) in &input.refs {
            let Some(user) = package_of(p) else { continue };
            if user != dst_pkg
                && !depends_on(&user, &dst_crate)
                && let Some(n) = crate_name(&user)
                && !missing.contains(&n)
            {
                missing.push(n);
            }
        }
        if !missing.is_empty() {
            return Err(format!(
                "{} doesn't depend on {dst_crate}: add it to its dependencies first",
                missing.join(", ")
            ));
        }
    }
    let tree = parse(src).ok_or("Can't read the file")?;
    let (item, name_node) = item_node(&tree, input.at)
        .ok_or("Put the caret on the name of an item at the top of its file")?;
    let name = src[name_node.byte_range()].to_string();
    let span = item_span(item, src);
    let mut item_text = src[span.clone()].to_string();

    // Used outside its file: at least crate-visible; from another
    // package, public.
    let elsewhere = input.refs.iter().any(|(p, ..)| p != src_path);
    let mut c = item.walk();
    let vis = item
        .children(&mut c)
        .find(|n| n.kind() == "visibility_modifier");
    let used_outside = cross
        && input
            .refs
            .iter()
            .any(|(p, ..)| package_of(p).as_deref() != Some(dst_pkg.as_path()));
    match vis {
        Some(v) if used_outside && &src[v.byte_range()] != "pub" => {
            let r = v.start_byte() - span.start..v.end_byte() - span.start;
            item_text.replace_range(r, "pub");
        }
        None if used_outside => {
            item_text.insert_str(item.start_byte() - span.start, "pub ");
        }
        None if elsewhere => {
            item_text.insert_str(item.start_byte() - span.start, "pub(crate) ");
        }
        _ => {}
    }

    let mut edits: Vec<FileEdits> = Vec::new();
    let mut push =
        |path: &Path, r: Range<usize>, t: String| match edits.iter_mut().find(|(p, _)| p == path) {
            Some((_, v)) => v.push((r, t)),
            None => edits.push((path.to_path_buf(), vec![(r, t)])),
        };
    // From another package, the modules on its way public (D-608).
    if used_outside {
        for (file, at, len) in private_mods(&dst_pkg, dst_path) {
            push(&file, at..at + len, "pub mod".into());
        }
    }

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
                    push(path, s.byte_range(), format!("{}::{name}", path_in(path)));
                }
                // In a group `use a::{X, Name}`: out of it, on its own line.
                _ => {
                    push(path, leaf_with_comma(n, text), String::new());
                    let e = u.end_byte();
                    let line_end = text[e..].find('\n').map_or(text.len(), |i| e + i + 1);
                    let (r, t) = add_import(text, &path_in(path), &name, line_end);
                    push(path, r, t);
                }
            }
            continue;
        }
        if let Some(s) = scoped
            && s.child_by_field_name("name") == Some(n)
        {
            // `module::Name` in code: the new module's path.
            if let Some(p) = s.child_by_field_name("path") {
                push(path, p.byte_range(), path_in(path));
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
        let (r, t) = add_import(src, &path_in(src_path), &name, at);
        push(src_path, r, t);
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
                let line = needed_use(n, src, &used);
                if cross {
                    // From its own package, or a crate the target lacks.
                    let path = line.trim_start_matches("use ").trim_start();
                    let first: String = path
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if matches!(first.as_str(), "crate" | "self" | "super") {
                        return Err(format!(
                            "`{name}` uses `{}` from its own package: move it within the package, or move that too",
                            line.trim_end_matches(';').trim_start_matches("use ")
                        ));
                    }
                    if !matches!(first.as_str(), "std" | "core" | "alloc")
                        && !depends_on(&dst_pkg, &first)
                    {
                        return Err(format!(
                            "`{name}` uses {first}, which {dst_crate} doesn't depend on: add it first"
                        ));
                    }
                }
                imports.push_str(&line);
                imports.push('\n');
            }
        } else if ITEMS.contains(&n.kind())
            && let Some(nm) = n.child_by_field_name("name")
        {
            let sibling = &src[nm.byte_range()];
            if used.contains(sibling) && !have.iter().any(|h| h == sibling) {
                if cross {
                    return Err(format!(
                        "`{name}` uses `{sibling}` from its own module: move them together"
                    ));
                }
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
    // Where its imports go; at the end too (an empty file), one insertion
    // so they come first.
    let import_end = import_at(&dst_tree, dst);
    if !imports.is_empty() && import_end < dst.len() {
        push(dst_path, import_end..import_end, imports.clone());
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
    let mut tail = format!(
        "{sep}{}",
        item_text.trim_end_matches('\n').to_string() + "\n"
    );
    if !imports.is_empty() && import_end >= dst.len() {
        tail = format!("{imports}\n{}", tail.trim_start_matches('\n'));
    }
    push(dst_path, end..end, tail);
    Ok(edits)
}

/// Import `path::name` in `text` (D-608): into an import from the same
/// module if there's one (`use path::A;` becomes `use path::{A, name};`,
/// a group gains it), else a line of its own at `fallback`.
fn add_import(text: &str, path: &str, name: &str, fallback: usize) -> (Range<usize>, String) {
    if let Some(tree) = parse(text) {
        let root = tree.root_node();
        let mut c = root.walk();
        for u in root.named_children(&mut c) {
            if u.kind() != "use_declaration" {
                continue;
            }
            let Some(arg) = u.child_by_field_name("argument") else {
                continue;
            };
            match arg.kind() {
                "scoped_identifier" => {
                    let (Some(p), Some(n)) = (
                        arg.child_by_field_name("path"),
                        arg.child_by_field_name("name"),
                    ) else {
                        continue;
                    };
                    if &text[p.byte_range()] == path {
                        let other = &text[n.byte_range()];
                        if other == name {
                            return (fallback..fallback, String::new());
                        }
                        return (arg.byte_range(), format!("{path}::{{{other}, {name}}}"));
                    }
                }
                "scoped_use_list" => {
                    let (Some(p), Some(list)) = (
                        arg.child_by_field_name("path"),
                        arg.child_by_field_name("list"),
                    ) else {
                        continue;
                    };
                    if &text[p.byte_range()] == path {
                        let mut names = Vec::new();
                        use_names(list, text, &mut names);
                        if names.iter().any(|n| n == name) {
                            return (fallback..fallback, String::new());
                        }
                        let close = list.end_byte() - 1;
                        return (close..close, format!(", {name}"));
                    }
                }
                _ => {}
            }
        }
    }
    (fallback..fallback, format!("use {path}::{name};\n"))
}

/// The `mod` declarations on the way to `file`'s module that aren't
/// public: (file, byte of `mod`, its length) to make `pub mod`.
fn private_mods(pkg: &Path, file: &Path) -> Vec<(PathBuf, usize, usize)> {
    let src = pkg.join("src");
    let Ok(rel) = file.strip_prefix(&src) else {
        return Vec::new();
    };
    let mut parts: Vec<String> = rel
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let last = parts.pop().unwrap_or_default();
    let stem = last.trim_end_matches(".rs").to_string();
    if stem != "mod" && !(parts.is_empty() && matches!(stem.as_str(), "lib" | "main")) {
        parts.push(stem);
    }
    let mut out = Vec::new();
    let mut dir = src.clone();
    for (i, m) in parts.iter().enumerate() {
        // The file declaring `m`: the crate root, else its parent module's.
        let decl = if i == 0 {
            src.join("lib.rs")
        } else if dir.with_extension("rs").is_file() {
            dir.with_extension("rs")
        } else {
            dir.join("mod.rs")
        };
        let Ok(text) = std::fs::read_to_string(&decl) else {
            break;
        };
        if let Some(tree) = parse(&text) {
            let root = tree.root_node();
            let mut c = root.walk();
            for n in root.named_children(&mut c) {
                if n.kind() != "mod_item" {
                    continue;
                }
                let named = n
                    .child_by_field_name("name")
                    .is_some_and(|nm| &text[nm.byte_range()] == m);
                let mut c2 = n.walk();
                let public = n
                    .children(&mut c2)
                    .any(|k| k.kind() == "visibility_modifier" && &text[k.byte_range()] == "pub");
                if named && !public {
                    // `mod x;` or `pub(crate) mod x;`: all of it before the name.
                    let start = n.start_byte();
                    let name_at = n
                        .child_by_field_name("name")
                        .map_or(start, |nm| nm.start_byte());
                    out.push((decl.clone(), start, name_at - start - 1));
                }
            }
        }
        dir = dir.join(m);
    }
    out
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

    /// Items in a selection, any part of each; none outside it.
    #[test]
    fn items_in_a_selection() {
        let src = "use x::Y;\n\nfn a() {}\n\nstruct B;\n\nconst C: u8 = 0;\n";
        let names = |r: Range<usize>| {
            items_in(src, r)
                .into_iter()
                .map(|(n, _)| n)
                .collect::<Vec<_>>()
        };
        let (a, c) = (src.find("fn a").unwrap(), src.find("const").unwrap());
        assert_eq!(names(a + 5..c + 2), ["a", "B", "C"]);
        assert_eq!(names(0..3), Vec::<String>::new());
        let (n, at) = &items_in(src, 0..src.len())[1];
        assert_eq!((n.as_str(), &src[*at..*at + 1]), ("B", "B"));
    }

    /// A new module beside the source's: at the crate root after the last
    /// `mod`; nested, `pub(crate)` in the parent module's file; a bad or
    /// taken name refused.
    #[test]
    fn new_targets() {
        let dir =
            std::env::temp_dir().join(format!("oxide-newmod-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"n\"\n").unwrap();
        let main = "use std::io;\n\nmod state;\nmod routes;\n\nfn main() {}\n";
        let routes = "pub mod todos;\n";
        std::fs::write(dir.join("src/main.rs"), main).unwrap();
        std::fs::write(dir.join("src/routes.rs"), routes).unwrap();
        std::fs::write(dir.join("src/state.rs"), "").unwrap();
        let text_of = |p: &Path| std::fs::read_to_string(p).ok();
        let (t, e) = new_target(&dir.join("src/state.rs"), "store", &text_of).unwrap();
        assert_eq!(t, dir.join("src/store.rs"));
        assert_eq!(e[0].0, dir.join("src/main.rs"));
        assert_eq!(
            e[0].1,
            [(
                main.find("\n\nfn").unwrap() + 1..main.find("\n\nfn").unwrap() + 1,
                "mod store;\n".to_string()
            )]
        );
        let (t, e) = new_target(&dir.join("src/routes/todos.rs"), "users", &text_of).unwrap();
        assert_eq!(t, dir.join("src/routes/users.rs"));
        assert_eq!(e[0].0, dir.join("src/routes.rs"));
        assert_eq!(e[0].1[0].1, "pub(crate) mod users;\n");
        assert!(new_target(&dir.join("src/state.rs"), "Bad-Name", &text_of).is_err());
        assert!(
            new_target(&dir.join("src/state.rs"), "state", &text_of).is_err(),
            "taken"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// To another package: the paths name its crate from outside it and
    /// `crate` within; the item and its module public; a package that
    /// doesn't depend on it, or a use of the old package, refused.
    #[test]
    fn moving_between_packages() {
        let ws = std::env::temp_dir().join(format!("oxide-ws-{:?}", std::thread::current().id()));
        let (app, core) = (ws.join("app"), ws.join("core-lib"));
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::create_dir_all(core.join("src")).unwrap();
        std::fs::write(
            ws.join("Cargo.toml"),
            "[workspace]\nmembers = [\"app\", \"core-lib\"]\n",
        )
        .unwrap();
        std::fs::write(
            app.join("Cargo.toml"),
            "[package]\nname = \"app\"\n\n[dependencies]\ncore-lib = { path = \"../core-lib\" }\n",
        )
        .unwrap();
        std::fs::write(core.join("Cargo.toml"), "[package]\nname = \"core-lib\"\n").unwrap();
        let lib = "mod shapes;\n";
        std::fs::write(core.join("src/lib.rs"), lib).unwrap();
        let (src_p, dst_p, user_p) = (
            app.join("src/geo.rs"),
            core.join("src/shapes.rs"),
            app.join("src/main.rs"),
        );
        let src = "use std::fmt;\n\nfn area(r: f64) -> f64 {\n    r * r\n}\n";
        let user = "mod geo;\nuse crate::geo::area;\n\nfn main() {\n    area(1.0);\n    crate::geo::area(2.0);\n}\n";
        let dst = "";
        let at = |t: &str, nth: usize| t.match_indices("area").nth(nth).unwrap().0;
        let r = |t: &str, nth: usize| at(t, nth)..at(t, nth) + 4;
        let input = MoveInput {
            source: (src_p.clone(), src.into()),
            at: at(src, 0),
            target: (dst_p.clone(), dst.into()),
            refs: vec![
                (src_p.clone(), src.into(), r(src, 0)),
                (user_p.clone(), user.into(), r(user, 0)),
                (user_p.clone(), user.into(), r(user, 1)),
                (user_p.clone(), user.into(), r(user, 2)),
            ],
        };
        let edits = plan(&input).unwrap();
        assert_eq!(
            apply(user, &edits, &user_p),
            "mod geo;\nuse core_lib::shapes::area;\n\nfn main() {\n    area(1.0);\n    core_lib::shapes::area(2.0);\n}\n"
        );
        assert_eq!(
            apply(dst, &edits, &dst_p),
            "pub fn area(r: f64) -> f64 {\n    r * r\n}\n"
        );
        assert_eq!(
            apply(lib, &edits, &core.join("src/lib.rs")),
            "pub mod shapes;\n"
        );
        // Without the dependency: refused, saying which.
        std::fs::write(app.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        let e = plan(&input).unwrap_err();
        assert!(e.contains("app doesn't depend on core_lib"), "{e}");
        std::fs::write(
            app.join("Cargo.toml"),
            "[package]\nname = \"app\"\n[dependencies]\ncore_lib = \"1\"\n",
        )
        .unwrap();
        // Using its own package's code: refused.
        let src2 = "use crate::util::helper;\n\nfn area(r: f64) -> f64 {\n    helper(r)\n}\n";
        let input2 = MoveInput {
            source: (src_p.clone(), src2.into()),
            at: at(src2, 0),
            refs: vec![(user_p.clone(), user.into(), r(user, 0))],
            ..input
        };
        assert!(plan(&input2).unwrap_err().contains("from its own package"));
        let _ = std::fs::remove_dir_all(ws);
    }

    /// An import joins one from the same module; else it's a line.
    #[test]
    fn imports_join_their_module() {
        let t = "use crate::a::X;\nuse crate::b::{Y, Z};\n";
        let ins = |path, name| {
            let (r, s) = add_import(t, path, name, 0);
            let mut out = t.to_string();
            out.replace_range(r, &s);
            out
        };
        assert_eq!(
            ins("crate::a", "N"),
            "use crate::a::{X, N};\nuse crate::b::{Y, Z};\n"
        );
        assert_eq!(
            ins("crate::b", "N"),
            "use crate::a::X;\nuse crate::b::{Y, Z, N};\n"
        );
        assert_eq!(
            ins("crate::c", "N"),
            "use crate::c::N;\nuse crate::a::X;\nuse crate::b::{Y, Z};\n"
        );
        assert_eq!(ins("crate::b", "Y"), t, "already");
    }

    /// Into an empty file: its imports first, then the item.
    #[test]
    fn into_an_empty_file_imports_come_first() {
        let dir = pkg().join("e");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"e\"\n").unwrap();
        let (models, inputs) = (dir.join("src/models.rs"), dir.join("src/inputs.rs"));
        let src = "use serde::Deserialize;\n\n#[derive(Deserialize)]\npub struct A;\n";
        let at = src.find("A;").unwrap();
        let edits = plan(&MoveInput {
            source: (models.clone(), src.into()),
            at,
            target: (inputs.clone(), String::new()),
            refs: vec![(models.clone(), src.into(), at..at + 1)],
        })
        .unwrap();
        assert_eq!(
            apply("", &edits, &inputs),
            "use serde::Deserialize;\n\n#[derive(Deserialize)]\npub struct A;\n"
        );
    }

    /// A second item into a file the first went to: no second import.
    #[test]
    fn a_second_item_imports_nothing_twice() {
        let dir = pkg().join("t");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"t\"\n").unwrap();
        let (models, inputs) = (dir.join("src/models.rs"), dir.join("src/inputs.rs"));
        let src = "use serde::{Deserialize, Serialize};\n\n#[derive(Debug, Deserialize)]\npub struct C {\n    #[serde(default)]\n    pub t: Vec<String>,\n}\n";
        let dst = "use serde::Deserialize;\n\n#[derive(Debug, Deserialize)]\npub struct U {\n    pub d: Option<bool>,\n}\n";
        let at = src.find("C {").unwrap();
        let edits = plan(&MoveInput {
            source: (models.clone(), src.into()),
            at,
            target: (inputs.clone(), dst.into()),
            refs: vec![(models.clone(), src.into(), at..at + 1)],
        })
        .unwrap();
        let out = apply(dst, &edits, &inputs);
        assert_eq!(out.matches("use serde").count(), 1, "{out}");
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
