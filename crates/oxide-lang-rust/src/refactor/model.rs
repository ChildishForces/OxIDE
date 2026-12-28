//! A crate's modules and the names in them, read with tree-sitter: enough
//! of rustc's path resolution for refactorings to ask what a path names,
//! what it would name written elsewhere or after a change, and whether
//! it's visible there (D-611).
//!
//! Modules come from the crate roots (`src/lib.rs`, `src/main.rs`) down
//! through `mod` items, inline or in files (`#[path]` honoured). A module's
//! names are its items, its imports (`use`, renamed or grouped), its glob
//! imports, and then the crates it can name. The standard library and other
//! crates outside the project aren't read: their paths resolve to nothing.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_syntax::tree_sitter::{Node, Parser, Tree};

pub fn parse(text: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

pub fn txt<'a>(text: &'a str, n: Node) -> &'a str {
    &text[n.byte_range()]
}

/// A parsed file.
pub struct Src {
    pub text: String,
    pub tree: Tree,
}

/// The files, as they are or as a change would leave them.
pub struct Fs<'a> {
    read: &'a dyn Fn(&Path) -> Option<String>,
    texts: RefCell<BTreeMap<PathBuf, Option<Rc<Src>>>>,
}

impl<'a> Fs<'a> {
    pub fn new(read: &'a dyn Fn(&Path) -> Option<String>) -> Self {
        Fs {
            read,
            texts: RefCell::default(),
        }
    }

    /// The same files with these texts instead.
    pub fn with(
        read: &'a dyn Fn(&Path) -> Option<String>,
        texts: &BTreeMap<PathBuf, String>,
    ) -> Self {
        let fs = Fs::new(read);
        for (p, t) in texts {
            fs.set(p, t.clone());
        }
        fs
    }

    pub fn get(&self, path: &Path) -> Option<Rc<Src>> {
        if let Some(s) = self.texts.borrow().get(path) {
            return s.clone();
        }
        let src = (self.read)(path).and_then(|text| {
            let tree = parse(&text)?;
            Some(Rc::new(Src { text, tree }))
        });
        self.texts
            .borrow_mut()
            .insert(path.to_path_buf(), src.clone());
        src
    }

    pub fn set(&self, path: &Path, text: String) {
        let src = parse(&text).map(|tree| Rc::new(Src { text, tree }));
        self.texts.borrow_mut().insert(path.to_path_buf(), src);
    }

    pub fn exists(&self, path: &Path) -> bool {
        self.get(path).is_some()
    }
}

/// A module: its crate (an index into the model's crates) and its path
/// from the crate's root.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModId {
    pub krate: usize,
    pub path: Vec<String>,
}

impl ModId {
    pub fn parent(&self) -> Option<ModId> {
        let mut path = self.path.clone();
        path.pop()?;
        Some(ModId {
            krate: self.krate,
            path,
        })
    }

    /// Whether `self` is `other` or inside it.
    pub fn within(&self, other: &ModId) -> bool {
        self.krate == other.krate && self.path.starts_with(&other.path)
    }

    pub fn child(&self, name: &str) -> ModId {
        let mut path = self.path.clone();
        path.push(name.to_string());
        ModId {
            krate: self.krate,
            path,
        }
    }
}

/// Who may name an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Vis {
    Public,
    Crate(usize),
    /// Code in this module or inside it (private: the item's own module).
    In(ModId),
}

pub const TYPES: u8 = 1;
pub const VALUES: u8 = 2;
pub const MACROS: u8 = 4;

/// What a path names.
#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    /// `fn`, `struct`, `enum`, `variant`, `trait`, `const`, `static`,
    /// `type`, `union`, `macro`, `mod`, `crate`, `field`.
    pub kind: &'static str,
    pub file: PathBuf,
    /// The item's first byte (a crate root's: 0) and its name's.
    pub start: usize,
    pub name_at: usize,
    /// The module it's declared in (a module's: its parent; a crate
    /// root's: itself).
    pub module: ModId,
    pub vis: Vis,
    pub ns: u8,
    /// A module's own id.
    pub as_mod: Option<ModId>,
    /// A trait's associated item: the trait.
    pub owner_trait: Option<Box<Def>>,
}

impl PartialEq for Def {
    fn eq(&self, o: &Def) -> bool {
        match (&self.as_mod, &o.as_mod) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.file == o.file && self.name_at == o.name_at,
            _ => false,
        }
    }
}

/// A crate of the project.
#[derive(Clone, Debug)]
pub struct Crate {
    pub name: String,
    pub root: PathBuf,
    pub package: PathBuf,
    pub lib: bool,
    /// The crates it can name, by name.
    pub externs: Vec<(String, usize)>,
    /// Its package's other dependencies (crates.io's, git's): not read,
    /// their paths resolved by name only.
    pub deps: Vec<String>,
}

/// Where a module's items are: its file, and for an inline one the bytes
/// of its `{ … }`.
#[derive(Clone, Debug)]
pub struct ModInfo {
    pub file: PathBuf,
    pub body: Option<Range<usize>>,
    /// The `mod` item declaring it: its file and first byte, its name's
    /// byte, and its visibility.
    pub decl: Option<(PathBuf, usize, usize)>,
    pub vis: Vis,
}

/// One name a module has.
#[derive(Clone, Debug)]
enum Entry {
    Item(Def),
    /// `use path as name;` (vis, path, name, namespaces wanted)
    Use {
        vis: Vis,
        path: Vec<String>,
        name: String,
    },
    Glob {
        vis: Vis,
        path: Vec<String>,
    },
}

pub struct Model<'a> {
    pub fs: &'a Fs<'a>,
    pub crates: Vec<Crate>,
    mods: BTreeMap<ModId, ModInfo>,
    entries: RefCell<HashMap<ModId, Rc<Vec<Entry>>>>,
    impls: RefCell<HashMap<usize, Rc<Vec<Impl>>>>,
}

/// An `impl` block: its module, file and byte, its type's last name and
/// its trait's path.
#[derive(Clone, Debug)]
pub struct Impl {
    pub module: ModId,
    pub file: PathBuf,
    pub start: usize,
    pub ty: String,
    pub ty_path: Vec<String>,
    pub tr: Option<Vec<String>>,
}

/// The directory holding the package (`Cargo.toml`) of `file`.
pub fn package_of(file: &Path) -> Option<PathBuf> {
    let mut d = file.parent();
    while let Some(dir) = d {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        d = dir.parent();
    }
    None
}

fn manifest(pkg: &Path) -> String {
    std::fs::read_to_string(pkg.join("Cargo.toml")).unwrap_or_default()
}

/// A package's edition (D-649): its `[package]`'s `edition`, a
/// workspace's when it says `edition.workspace = true`, else 2015 (Cargo's
/// default when none is given).
pub fn package_edition(pkg: &Path) -> u16 {
    fn read(text: &str, section: &str) -> Option<String> {
        let mut inside = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                inside = t == section;
                continue;
            }
            if inside && let Some(v) = t.strip_prefix("edition") {
                let v = v.trim_start();
                if v.starts_with(".workspace") || v.starts_with("= {") && v.contains("workspace") {
                    return Some("workspace".into());
                }
                if let Some(v) = v.strip_prefix('=') {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
        None
    }
    let own = read(&manifest(pkg), "[package]");
    let value = match own.as_deref() {
        Some("workspace") => {
            // The workspace's `[workspace.package]`, above.
            let mut d = pkg.parent();
            let mut found = None;
            while let Some(dir) = d {
                let m = manifest(dir);
                if m.contains("[workspace") {
                    found = read(&m, "[workspace.package]");
                    break;
                }
                d = dir.parent();
            }
            found
        }
        _ => own,
    };
    value.and_then(|v| v.parse().ok()).unwrap_or(2015)
}

/// A package's name, as code names its library (`-` as `_`).
pub fn package_name(pkg: &Path) -> String {
    let mut in_package = false;
    for line in manifest(pkg).lines() {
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
    pkg.file_name()
        .map_or("crate".into(), |n| n.to_string_lossy().replace('-', "_"))
}

/// A package's dependencies' names as code uses them (`-` as `_`).
fn dependency_names(pkg: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in manifest(pkg).lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_deps = t.ends_with("dependencies]");
            // `[dependencies.serde]`
            if let Some(name) = t
                .trim_matches(|c| c == '[' || c == ']')
                .split_once("dependencies.")
                .map(|(_, n)| n)
            {
                out.push(name.trim().replace('-', "_"));
            }
            continue;
        }
        if in_deps && let Some((name, _)) = t.split_once('=') {
            let name = name.trim().trim_matches('"');
            if !name.is_empty() && !name.contains('.') {
                out.push(name.replace('-', "_"));
            }
        }
    }
    out
}

/// A package's dependencies on the project's other packages, by path:
/// (the name code uses, its directory).
fn path_dependencies(pkg: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in manifest(pkg).lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_deps = t.ends_with("dependencies]");
            continue;
        }
        if !in_deps {
            continue;
        }
        let Some((name, rest)) = t.split_once('=') else {
            continue;
        };
        if let Some(i) = rest.find("path")
            && let Some(q) = rest[i..].find('"')
        {
            let from = i + q + 1;
            if let Some(len) = rest[from..].find('"') {
                let dir = pkg.join(&rest[from..from + len]);
                let dir = dir.canonicalize().unwrap_or(dir);
                out.push((name.trim().replace('-', "_"), dir));
            }
        }
    }
    out
}

fn visibility_text(item: Node, text: &str) -> Option<String> {
    let mut c = item.walk();
    let v = item
        .children(&mut c)
        .find(|n| n.kind() == "visibility_modifier")?;
    Some(
        txt(text, v)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// The namespaces an item's name is in.
fn namespaces(kind: &str, item: Node) -> u8 {
    match kind {
        "fn" | "const" | "static" => VALUES,
        "macro" => MACROS,
        "struct" => {
            if item
                .child_by_field_name("body")
                .is_some_and(|b| b.kind() == "field_declaration_list")
            {
                TYPES
            } else {
                TYPES | VALUES
            }
        }
        "variant" => {
            if item
                .child_by_field_name("body")
                .is_some_and(|b| b.kind() == "field_declaration_list")
            {
                TYPES
            } else {
                TYPES | VALUES
            }
        }
        _ => TYPES,
    }
}

/// An item node's kind, as `Def::kind` names it.
pub fn item_kind(n: Node) -> Option<&'static str> {
    Some(match n.kind() {
        "function_item" | "function_signature_item" => "fn",
        "struct_item" => "struct",
        "enum_item" => "enum",
        "union_item" => "union",
        "trait_item" => "trait",
        "const_item" => "const",
        "static_item" => "static",
        "type_item" => "type",
        "mod_item" => "mod",
        "macro_definition" => "macro",
        _ => return None,
    })
}

impl<'a> Model<'a> {
    /// The crates of the packages of `files`, and those they depend on in
    /// the project.
    pub fn new(fs: &'a Fs<'a>, files: &[&Path]) -> Self {
        let mut pkgs: Vec<PathBuf> = Vec::new();
        let mut todo: Vec<PathBuf> = files.iter().filter_map(|f| package_of(f)).collect();
        while let Some(p) = todo.pop() {
            if pkgs.contains(&p) {
                continue;
            }
            for (_, d) in path_dependencies(&p) {
                todo.push(d);
            }
            pkgs.push(p);
        }
        let mut crates: Vec<Crate> = Vec::new();
        for p in &pkgs {
            let name = package_name(p);
            for (root, lib) in [(p.join("src/lib.rs"), true), (p.join("src/main.rs"), false)] {
                if fs.exists(&root) {
                    crates.push(Crate {
                        name: name.clone(),
                        root,
                        package: p.clone(),
                        lib,
                        externs: Vec::new(),
                        deps: dependency_names(p),
                    });
                }
            }
        }
        // What each crate can name: its package's library (a binary's),
        // and its path dependencies' libraries.
        for i in 0..crates.len() {
            let mut ext = Vec::new();
            let pkg = crates[i].package.clone();
            if !crates[i].lib
                && let Some(j) = crates.iter().position(|c| c.package == pkg && c.lib)
            {
                ext.push((crates[j].name.clone(), j));
            }
            for (name, dir) in path_dependencies(&pkg) {
                if let Some(j) = crates.iter().position(|c| c.package == dir && c.lib) {
                    ext.push((name, j));
                }
            }
            crates[i].externs = ext;
        }
        let mut m = Model {
            fs,
            crates,
            mods: BTreeMap::new(),
            entries: RefCell::default(),
            impls: RefCell::default(),
        };
        for k in 0..m.crates.len() {
            let root = m.crates[k].root.clone();
            let id = ModId {
                krate: k,
                path: Vec::new(),
            };
            m.mods.insert(
                id.clone(),
                ModInfo {
                    file: root.clone(),
                    body: None,
                    decl: None,
                    vis: Vis::Public,
                },
            );
            m.walk_mods(&id, &root, None, &root_dir(&root), 0);
        }
        m
    }

    /// The modules declared in `file` (within `body`), files' found under
    /// `dir`.
    fn walk_mods(
        &mut self,
        parent: &ModId,
        file: &Path,
        body: Option<Range<usize>>,
        dir: &Path,
        depth: usize,
    ) {
        if depth > 32 {
            return;
        }
        let Some(src) = self.fs.get(file) else {
            return;
        };
        let container = container_node(&src.tree, body.clone());
        let Some(container) = container else {
            return;
        };
        let mut found = Vec::new();
        let mut c = container.walk();
        for n in container.named_children(&mut c) {
            if n.kind() != "mod_item" {
                continue;
            }
            let Some(name) = n.child_by_field_name("name") else {
                continue;
            };
            let name = txt(&src.text, name).trim_start_matches("r#").to_string();
            let vis = visibility_text(n, &src.text);
            let path_attr = path_attribute(n, &src.text);
            found.push((
                name,
                n.start_byte(),
                n.child_by_field_name("name").map_or(0, |x| x.start_byte()),
                n.child_by_field_name("body").map(|b| b.byte_range()),
                vis,
                path_attr,
            ));
        }
        for (name, start, name_at, inline, vis, path_attr) in found {
            let id = parent.child(&name);
            let vis = self.vis_of(vis.as_deref(), parent);
            match inline {
                Some(b) => {
                    self.mods.insert(
                        id.clone(),
                        ModInfo {
                            file: file.to_path_buf(),
                            body: Some(b.clone()),
                            decl: Some((file.to_path_buf(), start, name_at)),
                            vis,
                        },
                    );
                    self.walk_mods(&id, file, Some(b), &dir.join(&name), depth + 1);
                }
                None => {
                    let candidates = match &path_attr {
                        Some(p) => vec![file.parent().unwrap_or(dir).join(p)],
                        None => vec![
                            dir.join(format!("{name}.rs")),
                            dir.join(&name).join("mod.rs"),
                        ],
                    };
                    let Some(child) = candidates.into_iter().find(|p| self.fs.exists(p)) else {
                        continue;
                    };
                    self.mods.insert(
                        id.clone(),
                        ModInfo {
                            file: child.clone(),
                            body: None,
                            decl: Some((file.to_path_buf(), start, name_at)),
                            vis,
                        },
                    );
                    let child_dir = root_dir(&child);
                    self.walk_mods(&id, &child, None, &child_dir, depth + 1);
                }
            }
        }
    }

    /// After the files changed (`Fs::set`): modules found again, names
    /// read again.
    pub fn refresh(&mut self) {
        self.entries.borrow_mut().clear();
        self.impls.borrow_mut().clear();
        self.mods.clear();
        for k in 0..self.crates.len() {
            let root = self.crates[k].root.clone();
            let id = ModId {
                krate: k,
                path: Vec::new(),
            };
            self.mods.insert(
                id.clone(),
                ModInfo {
                    file: root.clone(),
                    body: None,
                    decl: None,
                    vis: Vis::Public,
                },
            );
            self.walk_mods(&id, &root, None, &root_dir(&root), 0);
        }
    }

    pub fn module(&self, id: &ModId) -> Option<&ModInfo> {
        self.mods.get(id)
    }

    pub fn modules(&self) -> impl Iterator<Item = (&ModId, &ModInfo)> {
        self.mods.iter()
    }

    /// The module whose items include byte `at` of `file` (the innermost).
    pub fn module_at(&self, file: &Path, at: usize) -> Option<ModId> {
        let mut best: Option<(&ModId, usize)> = None;
        for (id, info) in &self.mods {
            if info.file != file {
                continue;
            }
            let fits = match &info.body {
                Some(b) => b.start < at && at < b.end,
                None => true,
            };
            let size = info.body.as_ref().map_or(usize::MAX, |b| b.len());
            if fits && best.is_none_or(|(_, s)| size < s) {
                best = Some((id, size));
            }
        }
        best.map(|(id, _)| id.clone())
    }

    /// The module a file is (its root module there).
    pub fn module_of_file(&self, file: &Path) -> Option<ModId> {
        self.mods
            .iter()
            .find(|(_, i)| i.file == file && i.body.is_none())
            .map(|(id, _)| id.clone())
    }

    /// The text and parse of the file a module is in.
    pub fn src(&self, id: &ModId) -> Option<Rc<Src>> {
        self.fs.get(&self.mods.get(id)?.file)
    }

    /// A visibility written in module `m` (`None`: private).
    pub fn vis_of(&self, written: Option<&str>, m: &ModId) -> Vis {
        let Some(w) = written else {
            return Vis::In(m.clone());
        };
        let inner = w.trim_start_matches("pub").trim();
        if inner.is_empty() {
            return Vis::Public;
        }
        let inner = inner.trim_start_matches('(').trim_end_matches(')').trim();
        match inner {
            "crate" => Vis::Crate(m.krate),
            "self" => Vis::In(m.clone()),
            "super" => Vis::In(m.parent().unwrap_or_else(|| m.clone())),
            _ => {
                let path = inner.trim_start_matches("in").trim();
                let segs: Vec<&str> = path.split("::").map(str::trim).collect();
                let mut cur = if segs.first() == Some(&"crate") {
                    ModId {
                        krate: m.krate,
                        path: Vec::new(),
                    }
                } else {
                    m.clone()
                };
                for s in segs
                    .iter()
                    .skip(usize::from(segs.first() == Some(&"crate")))
                {
                    cur = match *s {
                        "self" => cur,
                        "super" => cur.parent().unwrap_or(cur),
                        name => cur.child(name),
                    };
                }
                Vis::In(cur)
            }
        }
    }

    /// The names module `m` declares and imports.
    fn entries(&self, m: &ModId) -> Rc<Vec<Entry>> {
        if let Some(e) = self.entries.borrow().get(m) {
            return e.clone();
        }
        let e = Rc::new(self.read_entries(m));
        self.entries.borrow_mut().insert(m.clone(), e.clone());
        e
    }

    fn read_entries(&self, m: &ModId) -> Vec<Entry> {
        let mut out = Vec::new();
        let Some(info) = self.mods.get(m) else {
            return out;
        };
        let Some(src) = self.fs.get(&info.file) else {
            return out;
        };
        let Some(container) = container_node(&src.tree, info.body.clone()) else {
            return out;
        };
        let text = &src.text;
        let mut c = container.walk();
        for n in container.named_children(&mut c) {
            match n.kind() {
                "use_declaration" => {
                    let vis = self.vis_of(visibility_text(n, text).as_deref(), m);
                    if let Some(arg) = n.child_by_field_name("argument") {
                        for u in use_tree(arg, text, &[]) {
                            match u {
                                UseLeaf::Name { path, name, .. } => out.push(Entry::Use {
                                    vis: vis.clone(),
                                    path,
                                    name,
                                }),
                                UseLeaf::Glob { path, .. } => out.push(Entry::Glob {
                                    vis: vis.clone(),
                                    path,
                                }),
                            }
                        }
                    }
                }
                "extern_crate_declaration" => {
                    let name = n
                        .child_by_field_name("name")
                        .map(|x| txt(text, x).to_string());
                    let alias = n
                        .child_by_field_name("alias")
                        .map(|x| txt(text, x).to_string());
                    if let Some(name) = name {
                        let vis = self.vis_of(visibility_text(n, text).as_deref(), m);
                        out.push(Entry::Use {
                            vis,
                            path: vec!["::".into(), name.clone()],
                            name: alias.unwrap_or(name),
                        });
                    }
                }
                "macro_invocation" => {}
                _ => {
                    if let Some(d) = self.def_of_item(n, text, &info.file, m) {
                        out.push(Entry::Item(d));
                    }
                }
            }
        }
        out
    }

    /// The `Def` of an item node in module `m`.
    pub fn def_of_item(&self, n: Node, text: &str, file: &Path, m: &ModId) -> Option<Def> {
        let kind = item_kind(n)?;
        let name_node = n.child_by_field_name("name")?;
        let name = txt(text, name_node).trim_start_matches("r#").to_string();
        let vis = if kind == "macro" {
            // `#[macro_export]`: at the crate's root, public.
            if has_attribute(n, text, "macro_export") {
                Vis::Public
            } else {
                Vis::In(m.clone())
            }
        } else {
            self.vis_of(visibility_text(n, text).as_deref(), m)
        };
        let as_mod = (kind == "mod").then(|| m.child(&name));
        Some(Def {
            ns: namespaces(kind, n),
            name,
            kind,
            file: file.to_path_buf(),
            start: n.start_byte(),
            name_at: name_node.start_byte(),
            module: m.clone(),
            vis,
            as_mod,
            owner_trait: None,
        })
    }

    pub fn crate_root_def(&self, k: usize) -> Def {
        let c = &self.crates[k];
        let id = ModId {
            krate: k,
            path: Vec::new(),
        };
        Def {
            name: c.name.clone(),
            kind: "crate",
            file: c.root.clone(),
            start: 0,
            name_at: 0,
            module: id.clone(),
            vis: Vis::Public,
            ns: TYPES,
            as_mod: Some(id),
            owner_trait: None,
        }
    }

    pub fn mod_def(&self, id: &ModId) -> Option<Def> {
        if id.path.is_empty() {
            return Some(self.crate_root_def(id.krate));
        }
        let info = self.mods.get(id)?;
        let (file, start, name_at) = info.decl.clone()?;
        Some(Def {
            name: id.path.last()?.clone(),
            kind: "mod",
            file,
            start,
            name_at,
            module: id.parent()?,
            vis: info.vis.clone(),
            ns: TYPES,
            as_mod: Some(id.clone()),
            owner_trait: None,
        })
    }

    /// What `segs` names from module `from` (`ns`: the last segment's
    /// namespaces).
    pub fn resolve(&self, from: &ModId, segs: &[String], ns: u8) -> Option<Def> {
        self.resolve_depth(from, segs, ns, 0)
    }

    fn resolve_depth(&self, from: &ModId, segs: &[String], ns: u8, depth: usize) -> Option<Def> {
        if depth > 24 || segs.is_empty() {
            return None;
        }
        let first = segs[0].as_str();
        let last = segs.len() == 1;
        let want = |i: usize| if i + 1 == segs.len() { ns } else { TYPES };
        let (mut cur, rest) = match first {
            "crate" => (self.crate_root_def(from.krate), 1),
            "self" => (self.mod_def(from)?, 1),
            "super" => {
                let mut m = from.parent()?;
                let mut i = 1;
                while segs.get(i).map(String::as_str) == Some("super") {
                    m = m.parent()?;
                    i += 1;
                }
                (self.mod_def(&m)?, i)
            }
            "::" | "" => {
                let name = segs.get(1)?;
                match self.extern_crate(from.krate, name) {
                    Some(k) => (self.crate_root_def(k), 2),
                    None => return Some(opaque(&segs[1..])),
                }
            }
            "Self" => return None,
            name if (matches!(name, "std" | "core" | "alloc")
                || self.crates[from.krate].deps.iter().any(|d| d == name))
                && self.extern_crate(from.krate, first).is_none()
                && self.lookup(from, first, TYPES, depth).is_none() =>
            {
                return Some(opaque(segs));
            }
            name => {
                let d = self
                    .lookup(from, name, if last { ns } else { TYPES | ns }, depth)
                    .or_else(|| {
                        let k = self.extern_crate(from.krate, name)?;
                        Some(self.crate_root_def(k))
                    })?;
                (d, 1)
            }
        };
        for (i, s) in segs.iter().enumerate().skip(rest) {
            cur = self.member(&cur, s, want(i), depth + 1)?;
        }
        Some(cur)
    }

    /// What `segs` names at byte `at` of `file` (its text and parse
    /// given): the imports and items of the blocks around it first, then
    /// module `md`'s.
    pub fn resolve_at(
        &self,
        md: &ModId,
        src: (&Path, &str, &Tree),
        at: usize,
        segs: &[String],
        ns: u8,
    ) -> Option<Def> {
        let (file, text, tree) = src;
        let first = segs.first()?;
        if !matches!(first.as_str(), "crate" | "self" | "super" | "::" | "Self") {
            let mut n = tree.root_node().descendant_for_byte_range(at, at);
            while let Some(x) = n {
                if x.kind() == "declaration_list" || x.kind() == "source_file" {
                    break;
                }
                if x.kind() == "block"
                    && let Some(d) = self.in_block(
                        md,
                        file,
                        text,
                        x,
                        first,
                        if segs.len() == 1 { ns } else { TYPES },
                    )
                {
                    let mut cur = d;
                    for (i, s) in segs.iter().enumerate().skip(1) {
                        let want = if i + 1 == segs.len() { ns } else { TYPES };
                        cur = self.member(&cur, s, want, 1)?;
                    }
                    return Some(cur);
                }
                n = x.parent();
            }
        }
        self.resolve(md, segs, ns)
    }

    /// `name` among a block's own imports and items.
    fn in_block(
        &self,
        md: &ModId,
        file: &Path,
        text: &str,
        block: Node,
        name: &str,
        ns: u8,
    ) -> Option<Def> {
        let mut w = block.walk();
        let kids: Vec<Node> = block.named_children(&mut w).collect();
        for k in &kids {
            if k.kind() == "use_declaration"
                && let Some(arg) = k.child_by_field_name("argument")
            {
                for leaf in use_tree(arg, text, &[]) {
                    if let UseLeaf::Name { path, name: n, .. } = leaf
                        && n == name
                        && let Some(d) = self.resolve_use(md, &path, ns, 1)
                    {
                        return Some(d);
                    }
                }
            } else if item_kind(*k).is_some()
                && let Some(d) = self.def_of_item(*k, text, file, md)
                && d.name == name
                && d.ns & ns != 0
            {
                return Some(d);
            }
        }
        for k in &kids {
            if k.kind() == "use_declaration"
                && let Some(arg) = k.child_by_field_name("argument")
            {
                for leaf in use_tree(arg, text, &[]) {
                    if let UseLeaf::Glob { path, .. } = leaf
                        && let Some((_, d)) = self
                            .glob_names(md, &path)
                            .into_iter()
                            .find(|(n, d)| n == name && d.ns & ns != 0)
                    {
                        return Some(d);
                    }
                }
            }
        }
        None
    }

    /// The crate `name` names from crate `k`.
    pub fn extern_crate(&self, k: usize, name: &str) -> Option<usize> {
        self.crates[k]
            .externs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, j)| *j)
    }

    /// `name` in module `m`'s scope: declared, imported, glob-imported.
    fn lookup(&self, m: &ModId, name: &str, ns: u8, depth: usize) -> Option<Def> {
        self.in_module(m, name, ns, depth, None)
    }

    /// `name` as module `m` has it: its items and imports, then its globs.
    /// With `from`: only what `from` may see.
    fn in_module(
        &self,
        m: &ModId,
        name: &str,
        ns: u8,
        depth: usize,
        from: Option<&ModId>,
    ) -> Option<Def> {
        if depth > 24 {
            return None;
        }
        let entries = self.entries(m);
        let ok = |v: &Vis| from.is_none_or(|f| self.vis_allows(v, f));
        for e in entries.iter() {
            match e {
                Entry::Item(d) if d.name == name && d.ns & ns != 0 && ok(&d.vis) => {
                    return Some(d.clone());
                }
                Entry::Use { vis, path, name: n } if n == name && ok(vis) => {
                    // `use a::b::{self}` names `b`.
                    if let Some(d) = self.resolve_use(m, path, ns, depth + 1) {
                        return Some(d);
                    }
                }
                _ => {}
            }
        }
        for e in entries.iter() {
            if let Entry::Glob { vis, path } = e
                && ok(vis)
                && let Some(base) = self.resolve_use(m, path, TYPES, depth + 1)
                && let Some(d) = self.member_visible(&base, name, ns, depth + 1, m)
            {
                return Some(d);
            }
        }
        None
    }

    /// A `use` path from module `m` (`::name` an extern crate).
    fn resolve_use(&self, m: &ModId, path: &[String], ns: u8, depth: usize) -> Option<Def> {
        if path.last().is_some_and(|s| s == "self") && path.len() > 1 {
            return self.resolve_depth(m, &path[..path.len() - 1], TYPES, depth);
        }
        self.resolve_depth(m, path, ns, depth)
    }

    /// `name` in what `d` names: a module's item, an enum's variant, a
    /// type's or trait's associated item.
    fn member(&self, d: &Def, name: &str, ns: u8, depth: usize) -> Option<Def> {
        if d.kind == "extern" {
            let mut p = d.as_mod.as_ref()?.path.clone();
            p.push(name.to_string());
            return Some(opaque(&p));
        }
        if let Some(m) = &d.as_mod {
            return self.in_module(m, name, ns, depth, None);
        }
        self.assoc(d, name)
    }

    /// As `member`, only what `from` may see (a glob import's).
    fn member_visible(
        &self,
        d: &Def,
        name: &str,
        ns: u8,
        depth: usize,
        from: &ModId,
    ) -> Option<Def> {
        if d.kind == "extern" {
            return None;
        }
        if let Some(m) = &d.as_mod {
            return self.in_module(m, name, ns, depth, Some(from));
        }
        self.assoc(d, name)
    }

    /// An enum's variant, or an associated function or constant of a type
    /// (its inherent impls, then its traits') or trait.
    pub fn assoc(&self, d: &Def, name: &str) -> Option<Def> {
        let src = self.fs.get(&d.file)?;
        let text = &src.text;
        let node = node_at(&src.tree, d.start, "")?;
        match d.kind {
            "enum" => {
                let body = node.child_by_field_name("body")?;
                let mut c = body.walk();
                for v in body.named_children(&mut c) {
                    if v.kind() == "enum_variant"
                        && let Some(n) = v.child_by_field_name("name")
                        && txt(text, n) == name
                    {
                        return Some(Def {
                            name: name.into(),
                            kind: "variant",
                            file: d.file.clone(),
                            start: v.start_byte(),
                            name_at: n.start_byte(),
                            module: d.module.clone(),
                            vis: d.vis.clone(),
                            ns: namespaces("variant", v),
                            as_mod: None,
                            owner_trait: None,
                        });
                    }
                }
                self.impl_item(d, name)
            }
            "trait" => self.trait_item(d, name),
            "struct" | "union" | "type" => self.impl_item(d, name),
            _ => None,
        }
    }

    /// `name` in a trait's body.
    fn trait_item(&self, tr: &Def, name: &str) -> Option<Def> {
        let src = self.fs.get(&tr.file)?;
        let node = node_at(&src.tree, tr.start, "trait_item")?;
        let body = node.child_by_field_name("body")?;
        let mut c = body.walk();
        for it in body.named_children(&mut c) {
            if let Some(n) = it.child_by_field_name("name")
                && txt(&src.text, n) == name
                && let Some(kind) =
                    item_kind(it).or((it.kind() == "associated_type").then_some("type"))
            {
                return Some(Def {
                    name: name.into(),
                    kind,
                    file: tr.file.clone(),
                    start: it.start_byte(),
                    name_at: n.start_byte(),
                    module: tr.module.clone(),
                    vis: tr.vis.clone(),
                    ns: VALUES,
                    as_mod: None,
                    owner_trait: Some(Box::new(tr.clone())),
                });
            }
        }
        None
    }

    /// `name` in the impls of type `ty`: inherent ones first, then its
    /// traits' items (an implementation's, or the trait's default).
    fn impl_item(&self, ty: &Def, name: &str) -> Option<Def> {
        let impls = self.impls(ty.module.krate);
        let mut traits = Vec::new();
        for im in impls.iter().filter(|i| i.ty == ty.name) {
            if self.resolve(&im.module, &im.ty_path, TYPES).as_ref() != Some(ty) {
                continue;
            }
            let Some(src) = self.fs.get(&im.file) else {
                continue;
            };
            let Some(node) = node_at(&src.tree, im.start, "impl_item") else {
                continue;
            };
            match &im.tr {
                None => {
                    if let Some(body) = node.child_by_field_name("body") {
                        let mut c = body.walk();
                        for it in body.named_children(&mut c) {
                            if let Some(n) = it.child_by_field_name("name")
                                && txt(&src.text, n) == name
                                && let Some(kind) = item_kind(it)
                            {
                                let vis = self
                                    .vis_of(visibility_text(it, &src.text).as_deref(), &im.module);
                                return Some(Def {
                                    name: name.into(),
                                    kind,
                                    file: im.file.clone(),
                                    start: it.start_byte(),
                                    name_at: n.start_byte(),
                                    module: im.module.clone(),
                                    vis,
                                    ns: VALUES,
                                    as_mod: None,
                                    owner_trait: None,
                                });
                            }
                        }
                    }
                }
                Some(tr) => traits.push((im.module.clone(), tr.clone())),
            }
        }
        for (m, tr) in traits {
            if let Some(t) = self.resolve(&m, &tr, TYPES)
                && t.kind == "trait"
                && let Some(d) = self.trait_item(&t, name)
            {
                return Some(d);
            }
        }
        None
    }

    /// The impl blocks of crate `k`.
    pub fn impls(&self, k: usize) -> Rc<Vec<Impl>> {
        if let Some(v) = self.impls.borrow().get(&k) {
            return v.clone();
        }
        let mut out = Vec::new();
        for (id, info) in self.mods.iter().filter(|(id, _)| id.krate == k) {
            let Some(src) = self.fs.get(&info.file) else {
                continue;
            };
            let Some(container) = container_node(&src.tree, info.body.clone()) else {
                continue;
            };
            let mut c = container.walk();
            for n in container.named_children(&mut c) {
                if n.kind() != "impl_item" {
                    continue;
                }
                let Some(ty) = n.child_by_field_name("type") else {
                    continue;
                };
                let ty_path = type_path(ty, &src.text);
                let Some(last) = ty_path.last().cloned() else {
                    continue;
                };
                let tr = n
                    .child_by_field_name("trait")
                    .map(|t| type_path(t, &src.text));
                out.push(Impl {
                    module: id.clone(),
                    file: info.file.clone(),
                    start: n.start_byte(),
                    ty: last,
                    ty_path,
                    tr,
                });
            }
        }
        let v = Rc::new(out);
        self.impls.borrow_mut().insert(k, v.clone());
        v
    }

    /// Whether code in `from` may name what has visibility `v`.
    pub fn vis_allows(&self, v: &Vis, from: &ModId) -> bool {
        match v {
            Vis::Public => true,
            Vis::Crate(k) => *k == from.krate,
            Vis::In(m) => from.within(m),
        }
    }

    pub fn visible(&self, d: &Def, from: &ModId) -> bool {
        if d.kind == "crate" {
            return true;
        }
        self.vis_allows(&d.vis, from)
    }

    /// The path naming `d` from its crate's root, as from crate `k`
    /// (`crate::a::B`, or `name::a::B` from another crate).
    pub fn path_in_crate(&self, d: &Def, k: usize) -> Option<String> {
        if d.kind == "extern" {
            return Some(d.as_mod.as_ref()?.path.join("::"));
        }
        let mut segs: Vec<String> = Vec::new();
        let home = &d.module;
        if home.krate == k {
            segs.push("crate".into());
        } else {
            let name = self.crates[k]
                .externs
                .iter()
                .find(|(_, j)| *j == home.krate)
                .map(|(n, _)| n.clone())?;
            segs.push(name);
        }
        if d.kind == "crate" {
            return Some(segs.join("::"));
        }
        // A `#[macro_export]` macro is at the crate's root.
        if d.kind == "macro" && d.vis == Vis::Public {
            segs.push(d.name.clone());
            return Some(segs.join("::"));
        }
        let module = match &d.as_mod {
            Some(m) => m.parent()?,
            None => home.clone(),
        };
        segs.extend(module.path.iter().cloned());
        if let Some(t) = &d.owner_trait {
            segs.push(t.name.clone());
        } else if d.kind == "variant" {
            // The enum's name: found from the variant's place.
            let src = self.fs.get(&d.file)?;
            let n = node_at(&src.tree, d.start, "enum_variant")?;
            let e = n.parent()?.parent()?;
            segs.push(txt(&src.text, e.child_by_field_name("name")?).to_string());
        }
        segs.push(d.name.clone());
        Some(segs.join("::"))
    }

    /// `path_in_crate`, relative where it's inside `context`
    /// (`qualifiedNameRelativeTo`).
    pub fn path_relative_to(&self, d: &Def, context: &ModId) -> Option<String> {
        let abs = self.path_in_crate(d, context.krate)?;
        Some(self.relative_if_possible(context, &abs))
    }

    /// `crate::a::b::X` as `b::X` from module `crate::a`.
    /// A path starting with the name of a crate this one can name gets
    /// `self::` (`convertPathToRelativeIfPossible`).
    pub fn relative_if_possible(&self, context: &ModId, path: &str) -> String {
        let prefix = if context.path.is_empty() {
            "crate::".to_string()
        } else {
            format!("crate::{}::", context.path.join("::"))
        };
        let Some(rel) = path.strip_prefix(&prefix) else {
            return path.to_string();
        };
        let first = rel.split("::").next().unwrap_or("");
        let c = &self.crates[context.krate];
        let is_crate = c.externs.iter().any(|(n, _)| n.replace('-', "_") == first)
            || c.deps.iter().any(|n| n.replace('-', "_") == first);
        if is_crate {
            format!("self::{rel}")
        } else {
            rel.to_string()
        }
    }

    /// The shortest path naming `d` from module `from` whose every step
    /// `from` may see: through modules and their public re-exports
    /// (`RsImportHelper.findPath`). The canonical one when it's visible.
    pub fn find_path(&self, from: &ModId, d: &Def) -> Option<String> {
        if d.kind == "extern" {
            return self.path_in_crate(d, from.krate);
        }
        if let Some(p) = self.path_in_crate(d, from.krate)
            && self.path_ok(from, &p, d)
        {
            return Some(p);
        }
        // Breadth first from the crate's root (or the other crate's),
        // through the names each module has that `from` may see.
        let start_k = d.module.krate;
        let head = self.path_in_crate(&self.crate_root_def(start_k), from.krate)?;
        let mut queue: std::collections::VecDeque<(ModId, Vec<String>)> = Default::default();
        let mut seen: Vec<ModId> = Vec::new();
        queue.push_back((
            ModId {
                krate: start_k,
                path: Vec::new(),
            },
            vec![head],
        ));
        while let Some((m, path)) = queue.pop_front() {
            if seen.contains(&m) || path.len() > 8 {
                continue;
            }
            seen.push(m.clone());
            for (name, target) in self.visible_names(&m, from) {
                if &target == d {
                    let mut p = path.clone();
                    p.push(name);
                    return Some(p.join("::"));
                }
                if let Some(cm) = &target.as_mod {
                    let mut p = path.clone();
                    p.push(name.clone());
                    queue.push_back((cm.clone(), p));
                }
                if target.kind == "enum" && d.kind == "variant" {
                    let mut p = path.clone();
                    p.push(name);
                    if self.assoc(&target, &d.name).as_ref() == Some(d) {
                        p.push(d.name.clone());
                        return Some(p.join("::"));
                    }
                }
            }
        }
        None
    }

    /// Whether `path` from `from` names `d`, every step visible.
    pub fn path_ok(&self, from: &ModId, path: &str, d: &Def) -> bool {
        let segs: Vec<String> = split_path(path);
        self.resolve(from, &segs, d.ns | TYPES | VALUES | MACROS)
            .as_ref()
            == Some(d)
            && self.each_step_visible(from, &segs)
    }

    /// Whether every prefix of `segs` names something `from` may see.
    pub fn each_step_visible(&self, from: &ModId, segs: &[String]) -> bool {
        for i in 1..=segs.len() {
            if matches!(segs[i - 1].as_str(), "crate" | "self" | "super" | "::") {
                continue;
            }
            let Some(d) = self.resolve(
                from,
                &segs[..i],
                if i == segs.len() {
                    TYPES | VALUES | MACROS
                } else {
                    TYPES
                },
            ) else {
                return false;
            };
            if !self.visible(&d, from) {
                return false;
            }
        }
        true
    }

    /// The names module `m` has that `from` may see, with what they name.
    fn visible_names(&self, m: &ModId, from: &ModId) -> Vec<(String, Def)> {
        let mut out = Vec::new();
        for e in self.entries(m).iter() {
            match e {
                Entry::Item(d) if self.vis_allows(&d.vis, from) => {
                    out.push((d.name.clone(), d.clone()))
                }
                Entry::Use { vis, path, name } if self.vis_allows(vis, from) => {
                    if let Some(d) = self.resolve_use(m, path, TYPES | VALUES | MACROS, 0) {
                        out.push((name.clone(), d));
                    }
                }
                Entry::Glob { vis, path } if self.vis_allows(vis, from) => {
                    if let Some(base) = self.resolve_use(m, path, TYPES, 0)
                        && let Some(bm) = &base.as_mod
                        && bm != m
                    {
                        for e2 in self.entries(bm).iter() {
                            if let Entry::Item(d) = e2
                                && self.vis_allows(&d.vis, m)
                                && self.vis_allows(&d.vis, from)
                            {
                                out.push((d.name.clone(), d.clone()));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The names module `m` declares (items, not imports).
    pub fn items_of(&self, m: &ModId) -> Vec<Def> {
        self.entries(m)
            .iter()
            .filter_map(|e| match e {
                Entry::Item(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    /// The names a glob import `use path::*` in `m` brings, with what
    /// they name.
    pub fn glob_names(&self, m: &ModId, path: &[String]) -> Vec<(String, Def)> {
        let Some(base) = self.resolve_use(m, path, TYPES, 0) else {
            return Vec::new();
        };
        if let Some(bm) = &base.as_mod {
            return self.visible_names(bm, m);
        }
        Vec::new()
    }
}

/// What a path into the standard library names: not read, only its
/// path (`std::sync::Arc`), as a module-like def anything can see.
pub fn opaque(segs: &[String]) -> Def {
    let id = ModId {
        krate: usize::MAX,
        path: segs.to_vec(),
    };
    Def {
        name: segs.last().cloned().unwrap_or_default(),
        kind: "extern",
        file: PathBuf::new(),
        start: 0,
        name_at: 0,
        module: id.parent().unwrap_or_else(|| id.clone()),
        vis: Vis::Public,
        ns: TYPES | VALUES | MACROS,
        as_mod: Some(id),
        owner_trait: None,
    }
}

/// The directory a file's `mod x;` children are in.
pub fn root_dir(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if matches!(stem.as_str(), "lib" | "main" | "mod") {
        dir
    } else {
        dir.join(stem)
    }
}

pub fn path_attribute(item: Node, text: &str) -> Option<String> {
    let mut prev = item.prev_named_sibling();
    while let Some(p) = prev {
        if p.kind() != "attribute_item" {
            break;
        }
        let t = txt(text, p);
        if let Some(i) = t.find("path")
            && let Some(q) = t[i..].find('"')
        {
            let from = i + q + 1;
            if let Some(len) = t[from..].find('"') {
                return Some(t[from..from + len].to_string());
            }
        }
        prev = p.prev_named_sibling();
    }
    None
}

pub fn has_attribute(item: Node, text: &str, name: &str) -> bool {
    let mut prev = item.prev_named_sibling();
    while let Some(p) = prev {
        match p.kind() {
            "attribute_item" if txt(text, p).contains(name) => return true,
            "attribute_item" | "line_comment" | "block_comment" => {}
            _ => break,
        }
        prev = p.prev_named_sibling();
    }
    false
}

/// A module's items' container: the file, or the `{ … }` at `body`.
pub fn container_node(tree: &Tree, body: Option<Range<usize>>) -> Option<Node<'_>> {
    match body {
        None => Some(tree.root_node()),
        Some(b) => {
            let n = tree.root_node().descendant_for_byte_range(b.start, b.end)?;
            let mut n = n;
            loop {
                if n.kind() == "declaration_list" && n.byte_range() == b {
                    return Some(n);
                }
                n = n.parent()?;
            }
        }
    }
}

/// The node of kind `kind` (any named one if empty) starting at `start`.
pub fn node_at<'t>(tree: &'t Tree, start: usize, kind: &str) -> Option<Node<'t>> {
    let mut n = tree.root_node().descendant_for_byte_range(start, start)?;
    loop {
        if n.start_byte() != start {
            return None;
        }
        if (kind.is_empty() && item_kind(n).is_some()) || n.kind() == kind {
            return Some(n);
        }
        n = n.parent()?;
    }
}

/// A type's path, generics dropped (`a::B<T>` → `a`, `B`).
pub fn type_path(n: Node, text: &str) -> Vec<String> {
    match n.kind() {
        "generic_type" => n
            .child_by_field_name("type")
            .map_or_else(Vec::new, |t| type_path(t, text)),
        "reference_type" | "pointer_type" => n
            .child_by_field_name("type")
            .map_or_else(Vec::new, |t| type_path(t, text)),
        _ => split_path(txt(text, n)),
    }
}

/// `a::b::<T>::c` as its segments (generics dropped; a leading `::` as
/// `::`).
pub fn split_path(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    let p = path.trim();
    if p.starts_with("::") {
        out.push("::".to_string());
    }
    let chars: Vec<char> = p.trim_start_matches("::").chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            ':' if depth == 0 && chars.get(i + 1) == Some(&':') => {
                let s = cur.trim().to_string();
                if !s.is_empty() {
                    out.push(s);
                }
                cur.clear();
                i += 2;
                continue;
            }
            c if depth == 0 && !c.is_whitespace() => cur.push(c),
            _ => {}
        }
        i += 1;
    }
    let s = cur.trim().to_string();
    if !s.is_empty() {
        out.push(s);
    }
    out
}

/// One name a `use` tree imports.
#[derive(Clone, Debug)]
pub enum UseLeaf {
    /// The path, the name it's imported as, and the leaf's node range.
    Name {
        path: Vec<String>,
        name: String,
        node: Range<usize>,
    },
    Glob {
        path: Vec<String>,
        node: Range<usize>,
    },
}

/// The names a `use` tree imports, its groups' prefixes included.
pub fn use_tree(n: Node, text: &str, prefix: &[String]) -> Vec<UseLeaf> {
    let with = |segs: Vec<String>| {
        let mut p = prefix.to_vec();
        p.extend(segs);
        p
    };
    match n.kind() {
        "use_as_clause" => {
            let path = n
                .child_by_field_name("path")
                .map_or_else(Vec::new, |p| split_path(txt(text, p)));
            let alias = n
                .child_by_field_name("alias")
                .map(|a| txt(text, a).to_string());
            let path = with(path);
            let name = alias.unwrap_or_else(|| path.last().cloned().unwrap_or_default());
            vec![UseLeaf::Name {
                path,
                name,
                node: n.byte_range(),
            }]
        }
        "use_list" => {
            let mut out = Vec::new();
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                out.extend(use_tree(ch, text, prefix));
            }
            out
        }
        "scoped_use_list" => {
            let p = n
                .child_by_field_name("path")
                .map_or_else(Vec::new, |p| split_path(txt(text, p)));
            let p = with(p);
            n.child_by_field_name("list")
                .map_or_else(Vec::new, |l| use_tree(l, text, &p))
        }
        "use_wildcard" => {
            let t = txt(text, n);
            let path = with(split_path(t.trim_end_matches('*').trim_end_matches("::")));
            vec![UseLeaf::Glob {
                path,
                node: n.byte_range(),
            }]
        }
        "self" => {
            let name = prefix.last().cloned().unwrap_or_default();
            vec![UseLeaf::Name {
                path: with(vec!["self".into()]),
                name,
                node: n.byte_range(),
            }]
        }
        _ => {
            let path = with(split_path(txt(text, n)));
            let name = path.last().cloned().unwrap_or_default();
            vec![UseLeaf::Name {
                path,
                name,
                node: n.byte_range(),
            }]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_names_and_paths() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-model-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"my-pkg\"\n").unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "mod a;\npub mod b {\n    pub use inner::*;\n    mod inner { pub fn f() {} }\n    pub(crate) struct S;\n}\nuse b::S as T;\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/a.rs"),
            "pub enum E { X, Y(u8) }\nuse self::E::*;\nfn g() {}\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() { my_pkg::b::f(); }\n").unwrap();
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let fs = Fs::new(&read);
        let lib = dir.join("src/lib.rs");
        let m = Model::new(&fs, &[&lib]);
        assert_eq!(m.crates.len(), 2);
        let root = ModId {
            krate: 0,
            path: vec![],
        };
        let s = |p: &str| split_path(p);
        let f = m
            .resolve(&root, &s("b::f"), VALUES)
            .expect("through the glob");
        assert_eq!(f.name, "f");
        assert_eq!(m.path_in_crate(&f, 0).unwrap(), "crate::b::inner::f");
        assert_eq!(
            m.find_path(&root, &f).unwrap(),
            "crate::b::f",
            "the re-export"
        );
        let t = m.resolve(&root, &s("T"), TYPES).expect("renamed import");
        assert_eq!(t.name, "S");
        let a = root.child("a");
        assert_eq!(m.resolve(&a, &s("X"), VALUES).unwrap().kind, "variant");
        assert!(m.resolve(&a, &s("super::a::g"), VALUES).is_some());
        let g = m.resolve(&a, &s("g"), VALUES).unwrap();
        assert!(!m.visible(&g, &root), "private to a");
        assert!(m.visible(&t, &a), "pub(crate)");
        let bin = ModId {
            krate: 1,
            path: vec![],
        };
        assert_eq!(m.path_in_crate(&f, 1).unwrap(), "my_pkg::b::inner::f");
        assert_eq!(m.find_path(&bin, &f).unwrap(), "my_pkg::b::f");
        assert_eq!(
            m.module_at(&lib, lib_text_find(&fs, &lib, "pub fn f")),
            Some(root.child("b").child("inner"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn lib_text_find(fs: &Fs, p: &Path, s: &str) -> usize {
        fs.get(p).unwrap().text.find(s).unwrap()
    }
}
