//! Move (F6) for Rust files and folders: intellij-rust's
//! `RsMoveFilesOrDirectoriesHandler`, `RsMoveFilesOrDirectoriesProcessor`
//! and `RsMoveFilesOrDirectoriesDialog` (MIT, `../LICENSE-intellij-rust`),
//! ported and modified (D-612).
//!
//! The plugin hands each file to `RsMoveCommonProcessor` as a `ModToMove`,
//! the same as an inline module moving, and moves its `mod` declaration
//! into the new parent module itself (`insertModDecl`). Here the same
//! happens through `move_items`: each moved file (and the files of its
//! submodules) is written inline where it's declared, `mod foo;` becoming
//! `mod foo { … }`; the references the language server found are mapped
//! into that text; the inline module moves to the new parent module as a
//! declaration is placed; and the moved module is written back out as its
//! files, `mod foo;` left in its place. The files and folders themselves
//! then move as any do.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::Node;
use oxide_workbench::language::{MoveFilesOutcome, MoveFilesRequest, MoveFilesStart};

use super::model::{Fs, ModId, Model, node_at, parse, path_attribute, root_dir, txt};
use super::move_items::{self, Request, Target, item_span};

#[cfg(test)]
mod harness;
#[cfg(test)]
mod own;
#[cfg(test)]
mod ported;

/// The plugin's messages (`RsBundle`, `RefactoringBundle`).
pub const NOT_IN_TREE: &str = "File will not be included in module tree after move. Continue?";
pub const SAME_DIRECTORY: &str = "Please choose target directory different from current";
pub const MOD_EXISTS: &str = "Cannot move. Mod with same crate relative path already exists";

/// A file module that moves: its file, its module, and its declaration
/// (file, first byte, name's byte).
struct ToMove {
    file: PathBuf,
    id: ModId,
    decl: (PathBuf, usize, usize),
}

/// What moves, adjusted as the handler's `adjustForMove` does: a folder
/// is its module's file (`foo/mod.rs`, or `foo.rs` beside it), a file
/// takes its folder of submodules along; nothing inside something else
/// moving. The files (each a module) and everything that moves.
fn adjust(
    paths: &[PathBuf],
    read: &dyn Fn(&Path) -> Option<String>,
) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    let paths = filter_ancestors(paths.to_vec());
    let mut files = Vec::new();
    let mut elements = Vec::new();
    for p in &paths {
        let file = adjust_one(p, read)?;
        let dir = owned_directory(&file);
        if !files.contains(&file) {
            files.push(file.clone());
        }
        elements.push(file.clone());
        if dir.is_dir() {
            elements.push(dir);
        } else if p != &file {
            elements.push(p.clone());
        }
    }
    elements.dedup();
    let mut seen = Vec::new();
    for e in elements {
        if !seen.contains(&e) {
            seen.push(e);
        }
    }
    Some((files, filter_ancestors(seen)))
}

/// A folder's module file at its default place (`getOwningModAtDefaultLocation`):
/// `foo/mod.rs`, or `foo.rs` beside it, if just one of them is there.
fn owning_file(dir: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Option<PathBuf> {
    let f1 = dir.join("mod.rs");
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let f2 = dir.parent()?.join(format!("{name}.rs"));
    match (read(&f1).is_some(), read(&f2).is_some()) {
        (true, false) => Some(f1),
        (false, true) => Some(f2),
        _ => None,
    }
}

/// `adjustForMove` of one: a Rust file itself, a folder its module file.
fn adjust_one(p: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Option<PathBuf> {
    if p.extension().is_some_and(|e| e == "rs") && !p.is_dir() {
        return Some(p.to_path_buf());
    }
    if p.is_dir() {
        return owning_file(p, read);
    }
    None
}

/// The folder a file module's submodules are in (`getOwnedDirectory`).
fn owned_directory(file: &Path) -> PathBuf {
    root_dir(file)
}

/// Without those inside another (`PsiTreeUtil.filterAncestors`).
fn filter_ancestors(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| !paths.iter().any(|q| q != *p && p.starts_with(q)))
        .cloned()
        .collect()
}

/// The handler's `canMove`, before a target is known: each a Rust file
/// module in a crate's tree of the 2018 edition or later, not a crate's
/// root, its declaration without `#[path]`, all in one parent module.
fn to_move(m: &Model, files: &[PathBuf]) -> Option<Vec<ToMove>> {
    let mut out = Vec::new();
    for f in files {
        // The plugin doesn't move 2015 edition modules (`canBeMoved`'s
        // `isAtLeastEdition2018`): the plain move takes them (D-649).
        if super::model::package_of(f).is_none_or(|p| super::model::package_edition(&p) < 2018) {
            return None;
        }
        let id = m.module_of_file(f)?;
        if id.path.is_empty() {
            return None;
        }
        let info = m.module(&id)?;
        let decl = info.decl.clone()?;
        let src = m.fs.get(&decl.0)?;
        let n = node_at(&src.tree, decl.1, "mod_item")?;
        if path_attribute(n, &src.text).is_some() {
            return None;
        }
        out.push(ToMove {
            file: f.clone(),
            id,
            decl,
        });
    }
    let parent = out.first()?.id.parent();
    if out.iter().any(|t| t.id.parent() != parent) {
        return None;
    }
    Some(out)
}

/// For the workbench: whether these move as Rust modules (the handler's
/// `canMove`), what moves, and the `mod` declarations whose references
/// the move needs.
pub fn start(paths: &[PathBuf], read: &dyn Fn(&Path) -> Option<String>) -> Option<MoveFilesStart> {
    let (files, elements) = adjust(paths, read)?;
    let fs = Fs::new(read);
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let m = Model::new(&fs, &refs);
    let moving = to_move(&m, &files)?;
    Some(MoveFilesStart {
        elements,
        decls: moving
            .iter()
            .map(|t| (t.decl.0.clone(), t.decl.2))
            .collect(),
    })
}

/// The module whose folder `dir` is (`getOwningMod`), in crate `k`: its
/// root, else the module there by default, else any whose folder it is.
fn owning_mod(m: &Model, k: usize, dir: &Path) -> Option<ModId> {
    let dirs = module_dirs(m, k);
    let root = ModId {
        krate: k,
        path: Vec::new(),
    };
    if dirs.get(&root).is_some_and(|d| d == dir) {
        return Some(root);
    }
    let mut best: Option<(u8, ModId)> = None;
    for (id, d) in &dirs {
        if d != dir {
            continue;
        }
        let rank = match m.module(id) {
            Some(i) if i.body.is_none() => 0,
            _ => 1,
        };
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, id.clone()));
        }
    }
    best.map(|(_, id)| id)
}

/// Each module's folder in crate `k`: a file's (`foo/` for `foo.rs`, its
/// own for `mod.rs`), an inline module's its parent's and its name.
fn module_dirs(m: &Model, k: usize) -> BTreeMap<ModId, PathBuf> {
    let mut out: BTreeMap<ModId, PathBuf> = BTreeMap::new();
    let mut ids: Vec<(&ModId, _)> = m.modules().filter(|(id, _)| id.krate == k).collect();
    ids.sort_by_key(|(id, _)| id.path.len());
    for (id, info) in ids {
        let d = match &info.body {
            None => root_dir(&info.file),
            Some(_) => match id.parent().and_then(|p| out.get(&p).cloned()) {
                Some(p) => p.join(id.path.last().cloned().unwrap_or_default()),
                None => continue,
            },
        };
        out.insert(id.clone(), d);
    }
    out
}

// ── The inline text ────────────────────────────────────────────────────────

const SYNTHETIC: u32 = u32::MAX;

/// A text made from files: each byte's file (an index) and byte there,
/// or none for what was added.
#[derive(Default)]
struct Built {
    text: String,
    origin: Vec<(u32, u32)>,
}

impl Built {
    fn added(&mut self, s: &str) {
        self.text.push_str(s);
        self.origin
            .extend(std::iter::repeat_n((SYNTHETIC, 0), s.len()));
    }

    fn copied(&mut self, s: &str, file: u32, from: usize) {
        self.text.push_str(s);
        self.origin
            .extend((0..s.len()).map(|i| (file, (from + i) as u32)));
    }

    fn append(&mut self, o: Built) {
        self.text.push_str(&o.text);
        self.origin.extend(o.origin);
    }

    /// Each line that isn't empty indented by `ind`.
    fn indented(self, ind: &str) -> Built {
        let mut out = Built::default();
        let mut at = 0;
        for line in self.text.split_inclusive('\n') {
            if line != "\n" {
                out.added(ind);
            }
            out.text.push_str(line);
            out.origin
                .extend_from_slice(&self.origin[at..at + line.len()]);
            at += line.len();
        }
        out
    }
}

/// A file written inline: its module's name, the inline modules of its
/// parent's file around its declaration, its file and text, and its own
/// files written inline.
struct Inlined {
    name: String,
    chain: Vec<String>,
    file: PathBuf,
    text: String,
    kids: Vec<Inlined>,
}

impl Inlined {
    /// Its path and its files' from the source module (`Request::files`).
    fn paths(&self, base: &[String], out: &mut Vec<Vec<String>>) {
        let mut p = base.to_vec();
        p.extend(self.chain.iter().cloned());
        p.push(self.name.clone());
        out.push(p.clone());
        for k in &self.kids {
            k.paths(&p, out);
        }
    }
}

/// The leading spaces and tabs of the line holding byte `at`.
fn line_indent(text: &str, at: usize) -> String {
    let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
    text[ls..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// `text` (file `fi`, module `id`) with each declaration of a file
/// submodule (`mod x;` in it, its `#[path]`-less ones) written inline.
fn inline_file(
    m: &Model,
    id: &ModId,
    fi: u32,
    text: &str,
    files: &mut Vec<PathBuf>,
) -> Option<(Built, Vec<Inlined>)> {
    let tree = parse(text)?;
    let file = files[fi as usize].clone();
    // The file submodules declared here.
    let mut decls: Vec<(usize, Range<usize>, String, ModId)> = Vec::new();
    for (cid, info) in m.modules() {
        if !cid.within(id) || cid == id || info.body.is_some() {
            continue;
        }
        let Some((df, start, _)) = &info.decl else {
            continue;
        };
        if *df != file {
            continue;
        }
        let Some(n) = node_at(&tree, *start, "mod_item") else {
            continue;
        };
        if path_attribute(n, text).is_some() {
            continue;
        }
        let Some(semi) = semicolon(n) else { continue };
        let ind = line_indent(text, item_span(n, text).start);
        decls.push((*start, semi, ind, cid.clone()));
    }
    decls.sort_by_key(|d| d.0);
    let mut out = Built::default();
    let mut kids = Vec::new();
    let mut pos = 0;
    for (_, semi, ind, cid) in decls {
        let Some(info) = m.module(&cid) else { continue };
        let Some(src) = m.fs.get(&info.file) else {
            continue;
        };
        let child_text = src.text.clone();
        let ci = files.len() as u32;
        files.push(info.file.clone());
        let Some((mut built, grand)) = inline_file(m, &cid, ci, &child_text, files) else {
            continue;
        };
        if !built.text.is_empty() && !built.text.ends_with('\n') {
            built.added("\n");
        }
        out.copied(&text[pos..semi.start], fi, pos);
        out.added(" {\n");
        out.append(built.indented(&format!("{ind}    ")));
        out.added(&ind);
        out.added("}");
        pos = semi.end;
        kids.push(Inlined {
            name: cid.path.last().cloned().unwrap_or_default(),
            chain: cid.path[id.path.len()..cid.path.len() - 1].to_vec(),
            file: info.file.clone(),
            text: child_text,
            kids: grand,
        });
    }
    out.copied(&text[pos..], fi, pos);
    Some((out, kids))
}

/// A `mod x;`'s `;`.
fn semicolon(n: Node) -> Option<Range<usize>> {
    let mut c = n.walk();
    n.children(&mut c)
        .find(|ch| ch.kind() == ";")
        .map(|ch| ch.byte_range())
}

// ── Back to files ──────────────────────────────────────────────────────────

/// The container (file, or inline module's `{ … }`) reached from `root`
/// through the inline modules named by `chain`.
fn descend<'t>(root: Node<'t>, text: &str, chain: &[String]) -> Option<Node<'t>> {
    let mut c = root;
    for name in chain {
        c = child_mod(c, text, name)?.child_by_field_name("body")?;
    }
    Some(c)
}

/// An inline `mod name { … }` among a container's items.
fn child_mod<'t>(container: Node<'t>, text: &str, name: &str) -> Option<Node<'t>> {
    let mut w = container.walk();
    container.named_children(&mut w).find(|n| {
        n.kind() == "mod_item"
            && n.child_by_field_name("body").is_some()
            && n.child_by_field_name("name")
                .is_some_and(|x| txt(text, x).trim_start_matches("r#") == name)
    })
}

/// A module written inline, as its file's text again: its body without
/// the braces' lines, each line without the indentation it was given.
fn body_text(text: &str, body: Node) -> String {
    let inner = &text[body.start_byte() + 1..body.end_byte() - 1];
    if inner.trim().is_empty() {
        return String::new();
    }
    let Some(rest) = inner.strip_prefix('\n') else {
        return format!("{}\n", inner.trim());
    };
    let Some(last) = rest.rfind('\n') else {
        return format!("{}\n", rest.trim());
    };
    let close = &rest[last + 1..];
    if !close.trim().is_empty() {
        return format!("{}\n", rest.trim_end());
    }
    let prefix = format!("{close}    ");
    let mut out = String::new();
    for line in rest[..last + 1].split_inclusive('\n') {
        if let Some(l) = line.strip_prefix(&prefix) {
            out.push_str(l);
        } else if line.trim().is_empty() {
            out.push('\n');
        } else {
            let ws = line.len() - line.trim_start_matches([' ', '\t']).len();
            out.push_str(&line[ws.min(prefix.len())..]);
        }
    }
    out
}

/// The module `name` (inline in `container`'s file at `chain`) written
/// back as `mod name;`, and its files' texts, its submodules' too.
fn write_out(
    text: &mut String,
    chain: &[String],
    item: &Inlined,
    out: &mut Vec<(PathBuf, String)>,
) -> Option<()> {
    let tree = parse(text)?;
    let container = descend(tree.root_node(), text, chain)?;
    let n = child_mod(container, text, &item.name)?;
    let name = n.child_by_field_name("name")?;
    let body = n.child_by_field_name("body")?;
    let mut content = body_text(text, body);
    let r = name.end_byte()..body.end_byte();
    for k in &item.kids {
        write_out(&mut content, &k.chain, k, out)?;
    }
    if !item.text.ends_with('\n') && content.ends_with('\n') {
        content.pop();
    }
    text.replace_range(r, ";");
    out.push((item.file.clone(), content));
    Some(())
}

// ── The move ───────────────────────────────────────────────────────────────

/// The dialog's checks, then the processor's: the files' new texts (by
/// their paths before the move) and the moves.
pub fn plan(req: &MoveFilesRequest) -> Result<MoveFilesOutcome, String> {
    plan_with(req, true)
}

/// `plan`, imports nothing uses removed or not (`Request::remove_unused`).
/// Then file references follow (D-649).
pub(super) fn plan_with(
    req: &MoveFilesRequest,
    remove_unused: bool,
) -> Result<MoveFilesOutcome, String> {
    let mut out = plan_modules(req, remove_unused)?;
    retarget_file_refs(&mut out, req.read, req.search);
    Ok(out)
}

/// The paths files and folders will have after `moves`.
fn moved_to(moves: &[(PathBuf, PathBuf)], p: &Path) -> PathBuf {
    for (from, to) in moves {
        if let Ok(rest) = p.strip_prefix(from) {
            return if rest.as_os_str().is_empty() {
                to.clone()
            } else {
                to.join(rest)
            };
        }
    }
    p.to_path_buf()
}

/// `p` with `.` and `..` worked out (lexically).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// `to` relative to the folder `from`, with `/` (as Rust source writes).
fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".to_string(); a.len() - common];
    parts.extend(
        b[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// A file's references to other files (D-649), as intellij-rust's
/// `RsFileReferenceProvider` makes them: `#[path = "…"]` on a `mod`
/// (relative to the file's folder; inside inline modules, that folder,
/// the file's stem unless it's a `mod.rs`-like root, and the modules'
/// names, as the Rust reference has it), and the string an `include!`,
/// `include_str!` or `include_bytes!` starts with (relative to the
/// file's folder). Each: the literal's content's bytes, the value, and
/// the folder it's relative to, for the file at `file`.
fn file_refs(text: &str, file: &Path) -> Vec<(Range<usize>, String, PathBuf)> {
    let Some(tree) = parse(text) else {
        return Vec::new();
    };
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mod_rs = matches!(stem.as_str(), "mod" | "lib" | "main");
    let content = |lit: Node| -> Option<(Range<usize>, String)> {
        if lit.kind() != "string_literal" {
            return None;
        }
        let raw = txt(text, lit);
        let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
        if inner.contains('\\') {
            return None;
        }
        Some((lit.start_byte() + 1..lit.end_byte() - 1, inner.to_string()))
    };
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "mod_item" if n.child_by_field_name("body").is_none() => {
                // Its outer attributes come before it, as siblings.
                let mut prev = n.prev_named_sibling();
                while let Some(a) = prev.filter(|a| a.kind() == "attribute_item") {
                    if let Some(attr) = a.named_child(0)
                        && attr.kind() == "attribute"
                        && attr.named_child(0).is_some_and(|i| txt(text, i) == "path")
                        && let Some(v) = attr.child_by_field_name("value")
                        && let Some((r, value)) = content(v)
                    {
                        // Inline modules around it: their names.
                        let mut inline: Vec<String> = Vec::new();
                        let mut up = n.parent();
                        while let Some(u) = up {
                            if u.kind() == "mod_item"
                                && let Some(nm) = u.child_by_field_name("name")
                            {
                                inline.push(txt(text, nm).to_string());
                            }
                            up = u.parent();
                        }
                        inline.reverse();
                        let mut base = dir.clone();
                        if !inline.is_empty() {
                            if !mod_rs {
                                base.push(&stem);
                            }
                            for i in &inline {
                                base.push(i);
                            }
                        }
                        out.push((r, value, base));
                    }
                    prev = a.prev_named_sibling();
                }
            }
            "macro_invocation" => {
                let name = n
                    .child_by_field_name("macro")
                    .map(|m| txt(text, m).rsplit("::").next().unwrap_or("").to_string())
                    .unwrap_or_default();
                if matches!(name.as_str(), "include" | "include_str" | "include_bytes")
                    && let Some(args) =
                        n.named_child((n.named_child_count() as u32).saturating_sub(1))
                    && args.kind() == "token_tree"
                    && let Some(first) = args.named_child(0)
                    && let Some((r, value)) = content(first)
                {
                    out.push((r, value, dir.clone()));
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

/// File references follow a move (D-649), as IntelliJ's file move keeps
/// them: in the moved Rust files (always, `encodeFileReferences`), and
/// in the package's other Rust files when references are searched for,
/// each still naming the file it named, wherever both now are.
fn retarget_file_refs(
    out: &mut MoveFilesOutcome,
    read: &dyn Fn(&Path) -> Option<String>,
    search: bool,
) {
    let moves = out.moves.clone();
    if moves.is_empty() {
        return;
    }
    // The Rust files to look in: those moving, and the package's others.
    let mut files: Vec<PathBuf> = Vec::new();
    let walk = |dir: &Path, files: &mut Vec<PathBuf>| {
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if p.is_dir() {
                    if name != "target" && !name.starts_with('.') {
                        todo.push(p);
                    }
                } else if p.extension().is_some_and(|x| x == "rs") && !files.contains(&p) {
                    files.push(p);
                }
            }
        }
    };
    for (from, _) in &moves {
        if from.is_dir() {
            walk(from, &mut files);
        } else if from.extension().is_some_and(|x| x == "rs") && !files.contains(from) {
            files.push(from.clone());
        }
    }
    if search && let Some(pkg) = moves.first().and_then(|(f, _)| super::model::package_of(f)) {
        walk(&pkg, &mut files);
    }
    for f in files {
        let moving = moves.iter().any(|(from, _)| f.starts_with(from));
        if !moving && !search {
            continue;
        }
        let text = out
            .files
            .iter()
            .find(|(p, _)| *p == f)
            .map(|(_, t)| t.clone())
            .or_else(|| read(&f));
        let Some(text) = text else { continue };
        let f_new = moved_to(&moves, &f);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (r, value, base) in file_refs(&text, &f) {
            if Path::new(&value).is_absolute() {
                continue;
            }
            let target = normalize(&base.join(&value));
            let target_new = moved_to(&moves, &target);
            // The same folder, seen from where the file goes.
            let base_new = match base.strip_prefix(f.parent().unwrap_or(Path::new(""))) {
                Ok(rest) => f_new.parent().map(|p| p.join(rest)).unwrap_or_default(),
                Err(_) => base.clone(),
            };
            if target_new == target && base_new == base {
                continue;
            }
            let new_value = relative(&normalize(&base_new), &target_new);
            if new_value != value {
                edits.push((r, new_value));
            }
        }
        if edits.is_empty() {
            continue;
        }
        let mut t = text;
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, v) in edits {
            t.replace_range(r, &v);
        }
        match out.files.iter_mut().find(|(p, _)| *p == f) {
            Some(e) => e.1 = t,
            None => out.files.push((f, t)),
        }
    }
}

/// Any other move of files (D-649): the package's Rust files whose
/// `#[path]` and `include*!` references follow, by their paths before.
pub fn file_refs_after(
    moves: &[(PathBuf, PathBuf)],
    read: &dyn Fn(&Path) -> Option<String>,
) -> Vec<(PathBuf, String)> {
    let mut out = MoveFilesOutcome {
        moves: moves.to_vec(),
        ..Default::default()
    };
    retarget_file_refs(&mut out, read, true);
    out.files
}

/// The plan itself (`plan_with` without the file references).
fn plan_modules(req: &MoveFilesRequest, remove_unused: bool) -> Result<MoveFilesOutcome, String> {
    let read = req.read;
    let (files, elements) =
        adjust(&req.paths, read).ok_or("One of moved file is not included in module tree")?;
    let target_dir = req.target.clone();
    // The dialog's checks (`performMove`).
    for e in &elements {
        let name = e
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if e.parent() == Some(target_dir.as_path()) {
            return Err(SAME_DIRECTORY.into());
        }
        if target_dir.starts_with(e) {
            return Err(format!("Cannot move '{name}' into itself"));
        }
        if target_dir.join(&name).exists() || read(&target_dir.join(&name)).is_some() {
            return Err(format!(
                "File '{name}' already exists in directory '{}'",
                target_dir.display()
            ));
        }
    }
    let moves: Vec<(PathBuf, PathBuf)> = elements
        .iter()
        .filter_map(|e| Some((e.clone(), target_dir.join(e.file_name()?))))
        .collect();
    let plain = MoveFilesOutcome {
        moves: moves.clone(),
        ..Default::default()
    };
    if !req.search {
        return Ok(plain);
    }
    let fs = Fs::new(read);
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let m = Model::new(&fs, &refs);
    let moving = to_move(&m, &files).ok_or("One of moved file is not included in module tree")?;
    let k = moving[0].id.krate;
    let Some(target) = owning_mod(&m, k, &target_dir) else {
        return Ok(MoveFilesOutcome {
            question: Some(NOT_IN_TREE.into()),
            ..plain
        });
    };
    for t in &moving {
        let name = t.id.path.last().cloned().unwrap_or_default();
        if m.module(&target.child(&name)).is_some() {
            return Err(MOD_EXISTS.into());
        }
    }
    let source = moving[0].id.parent().ok_or("No parent module")?;
    let parent_file = moving[0].decl.0.clone();
    let p_src = fs.get(&parent_file).ok_or("Can't read the parent module")?;
    let p_text = p_src.text.clone();
    // ── The parent's text with the moved files written inline.
    let mut names: Vec<PathBuf> = vec![parent_file.clone()];
    let mut built = Built::default();
    let mut tops: Vec<Inlined> = Vec::new();
    let mut sorted: Vec<&ToMove> = moving.iter().collect();
    sorted.sort_by_key(|t| t.decl.1);
    let mut pos = 0;
    for t in &sorted {
        let n = node_at(&p_src.tree, t.decl.1, "mod_item").ok_or("No declaration")?;
        let semi = semicolon(n).ok_or("No declaration")?;
        let ind = line_indent(&p_text, item_span(n, &p_text).start);
        let text = fs.get(&t.file).map(|s| s.text.clone()).unwrap_or_default();
        let fi = names.len() as u32;
        names.push(t.file.clone());
        let (mut b, kids) =
            inline_file(&m, &t.id, fi, &text, &mut names).ok_or("Can't read a moved file")?;
        if !b.text.is_empty() && !b.text.ends_with('\n') {
            b.added("\n");
        }
        built.copied(&p_text[pos..semi.start], 0, pos);
        built.added(" {\n");
        built.append(b.indented(&format!("{ind}    ")));
        built.added(&ind);
        built.added("}");
        pos = semi.end;
        tops.push(Inlined {
            name: t.id.path.last().cloned().unwrap_or_default(),
            chain: Vec::new(),
            file: t.file.clone(),
            text,
            kids,
        });
    }
    built.copied(&p_text[pos..], 0, pos);
    // Each file's bytes in the inline text.
    let mut maps: Vec<Vec<usize>> = names
        .iter()
        .map(|f| {
            let len = if *f == parent_file {
                p_text.len()
            } else {
                fs.get(f).map_or(0, |s| s.text.len())
            };
            vec![usize::MAX; len + 1]
        })
        .collect();
    for (v, &(fi, off)) in built.origin.iter().enumerate() {
        if fi != SYNTHETIC
            && let Some(slot) = maps[fi as usize].get_mut(off as usize)
        {
            *slot = v;
        }
    }
    let map_pos = |file: &Path, at: usize| -> Option<usize> {
        let i = names.iter().position(|f| f == file)?;
        let v = *maps[i].get(at)?;
        (v != usize::MAX).then_some(v)
    };
    let map_range = |file: &Path, r: &Range<usize>| -> Option<Range<usize>> {
        let a = map_pos(file, r.start)?;
        let b = if r.is_empty() {
            a
        } else {
            map_pos(file, r.end - 1)? + 1
        };
        Some(a..b)
    };
    let virt = built.text.clone();
    // ── The move of the inline modules.
    let vread = |p: &Path| {
        if p == parent_file {
            Some(virt.clone())
        } else {
            read(p)
        }
    };
    let items: Vec<usize> = sorted
        .iter()
        .map(|t| map_pos(&parent_file, t.decl.1).ok_or("No declaration"))
        .collect::<Result<_, _>>()?;
    let decl_names: Vec<(usize, usize)> = sorted
        .iter()
        .filter_map(|t| Some((map_pos(&parent_file, t.decl.2)?, t.decl.2)))
        .collect();
    let target_info = m.module(&target).ok_or("No target module")?;
    let target_file = target_info.file.clone();
    let engine_target = match &target_info.body {
        None => Target::File(target_file.clone()),
        Some(_) => {
            let (f, start, _) = target_info.decl.clone().ok_or("No target module")?;
            let at = if f == parent_file {
                map_pos(&f, start).ok_or("No target module")?
            } else {
                start
            };
            Target::Inline(f, at)
        }
    };
    let found = req.refs;
    let refs = |file: &Path, at: usize| -> Vec<(PathBuf, Range<usize>)> {
        let Some(&(_, orig)) = decl_names
            .iter()
            .find(|(v, _)| file == parent_file && *v == at)
        else {
            return Vec::new();
        };
        found(&parent_file, orig)
            .into_iter()
            .filter_map(|(f, r)| {
                if names.contains(&f) {
                    Some((parent_file.clone(), map_range(&f, &r)?))
                } else {
                    Some((f, r))
                }
            })
            .collect()
    };
    let mut inlined = Vec::new();
    for t in &tops {
        t.paths(&[], &mut inlined);
    }
    let out = move_items::plan(&Request {
        source: parent_file.clone(),
        items,
        target: engine_target,
        read: &vread,
        refs: &refs,
        files: Some(inlined),
        remove_unused,
    })?;
    // ── Back to files.
    let mut texts: BTreeMap<PathBuf, String> = BTreeMap::new();
    texts.insert(parent_file.clone(), virt.clone());
    for (f, t) in out.files {
        texts.insert(f, t);
    }
    let file_mod = m.module_of_file(&target_file).ok_or("No target module")?;
    let chain: Vec<String> = target.path[file_mod.path.len()..].to_vec();
    let mut moved_texts = Vec::new();
    {
        let t = texts
            .get_mut(&target_file)
            .ok_or("The move didn't reach the target")?;
        for top in &tops {
            write_out(t, &chain, top, &mut moved_texts)
                .ok_or("Can't write the moved module back to its file")?;
        }
    }
    let _ = source;
    let mut files_out = Vec::new();
    for (f, t) in texts {
        let old = read(&f).unwrap_or_default();
        if t != old {
            files_out.push((f, t));
        }
    }
    for (f, t) in moved_texts {
        let old = read(&f).unwrap_or_default();
        if t != old {
            files_out.push((f, t));
        }
    }
    Ok(MoveFilesOutcome {
        question: None,
        conflicts: out.conflicts,
        files: files_out,
        moves,
    })
}
