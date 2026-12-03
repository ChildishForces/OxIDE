//! The Project tool window's Xcode view (ADR 0016, D-337): the active
//! container's projects as Xcode's navigator shows them, each file with
//! the targets that build it at the right; then each project's targets
//! (their kind) and package dependencies. Synchronized folders list what's
//! on disk in them. Double-click (or Enter) opens a file; a local package
//! opens its `Package.swift`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::Icon;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::tooling::swift::icon;
use crate::tooling::swift::xcode_model::{Item, Project};

/// The view's state, shared by its widget and the sync task.
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    pub projects: RefCell<Vec<Result<Project, String>>>,
    pub dirty: Cell<bool>,
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    pub opens: RefCell<Vec<PathBuf>>,
    /// Opened fully the first time it has something.
    pub shown: Cell<bool>,
}

pub(crate) fn content(tree: &mut WidgetTree, view: Rc<View>) -> WidgetId {
    let v = view.clone();
    let mut list = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_open_node(move |_, n| {
        if let Some(Some(src)) = v.srcs.borrow().get(n as usize) {
            v.opens.borrow_mut().push(src.clone());
        }
    });
    list.set_hide_root(true);
    list.set_indent_guides(true);
    let id = tree.add(list);
    view.tree.set(Some(id));
    view.dirty.set(true);
    id
}

fn node(name: &str, parent: u32, depth: u16, is_dir: bool) -> Node {
    Node {
        name: name.into(),
        parent,
        children: Vec::new(),
        is_dir,
        depth,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }
}

pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub srcs: Vec<Option<PathBuf>>,
}

impl Rows {
    fn push(
        &mut self,
        parent: u32,
        name: &str,
        dir: bool,
        icon: Option<Icon>,
        detail: Option<String>,
        src: Option<PathBuf>,
    ) -> u32 {
        let id = self.nodes.len() as u32;
        let depth = self.nodes[parent as usize].depth + 1;
        self.nodes[parent as usize].children.push(id);
        self.nodes.push(node(name, parent, depth, dir));
        self.icons.push(icon);
        self.details.push(detail.map(|d| vec![d]));
        self.srcs.push(src);
        id
    }
}

fn file_icon(name: &str) -> Icon {
    if name.ends_with(".swift") {
        crate::file_icon()
    } else {
        oxide_ui::icons::for_file(name).clone()
    }
}

fn kind_icon(kind: &str) -> Icon {
    match kind {
        "application" | "tool" | "app-extension" => {
            icon(include_bytes!("../../../icons/targetBin.svg"))
        }
        "unit-test" | "ui-testing" => icon(include_bytes!("../../../icons/targetTest.svg")),
        "framework" | "library.static" | "library.dynamic" => {
            icon(include_bytes!("../../../icons/library.svg"))
        }
        _ => icon(include_bytes!("../../../icons/targetLib.svg")),
    }
}

/// The rows for the container's projects.
pub(crate) fn rows(projects: &[Result<Project, String>]) -> Rows {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        srcs: vec![None],
    };
    let folder = || Some(oxide_ui::icons::folder().clone());
    for p in projects {
        let p = match p {
            Ok(p) => p,
            Err(e) => {
                r.push(0, &format!("Can't read it: {e}"), false, None, None, None);
                continue;
            }
        };
        let pid = r.push(
            0,
            &p.name,
            true,
            Some(icon(include_bytes!("../../../icons/xcodeproj.svg"))),
            Some(format!(
                "{} target{}",
                p.targets.len(),
                if p.targets.len() == 1 { "" } else { "s" }
            )),
            None,
        );
        let members = |path: &Path, id: Option<&str>| {
            let m = p.membership(path, id);
            (!m.is_empty()).then(|| m.join(", "))
        };
        fn add(
            r: &mut Rows,
            parent: u32,
            item: &Item,
            members: &dyn Fn(&Path, Option<&str>) -> Option<String>,
        ) {
            match item {
                Item::Group { name, children, .. } => {
                    let g = r.push(
                        parent,
                        name,
                        true,
                        Some(oxide_ui::icons::folder().clone()),
                        None,
                        None,
                    );
                    for c in children {
                        add(r, g, c, members);
                    }
                }
                Item::File { name, path, id } => {
                    r.push(
                        parent,
                        name,
                        false,
                        Some(file_icon(name)),
                        members(path, Some(id)),
                        Some(path.clone()),
                    );
                }
                Item::Folder { name, path, .. } => {
                    let own = members(path, None);
                    let f = r.push(
                        parent,
                        name,
                        true,
                        Some(oxide_ui::icons::folder().clone()),
                        own.clone(),
                        None,
                    );
                    disk(r, f, path, members, own.as_deref(), 0);
                }
            }
        }
        /// A synchronized folder's contents, from disk; a file's targets
        /// shown only where they aren't its folder's (an exception).
        fn disk(
            r: &mut Rows,
            parent: u32,
            dir: &Path,
            members: &dyn Fn(&Path, Option<&str>) -> Option<String>,
            folder: Option<&str>,
            depth: usize,
        ) {
            let mut entries: Vec<(String, PathBuf, bool)> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    (!name.starts_with('.')).then(|| {
                        let path = e.path();
                        // Bundles (asset catalogs, …) are items.
                        let is_dir = path.is_dir() && path.extension().is_none();
                        (name, path, is_dir)
                    })
                })
                .collect();
            entries.sort_by(|a, b| {
                b.2.cmp(&a.2)
                    .then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            });
            for (name, path, is_dir) in entries {
                if is_dir {
                    let d = r.push(
                        parent,
                        &name,
                        true,
                        Some(oxide_ui::icons::folder().clone()),
                        None,
                        None,
                    );
                    if depth < 8 {
                        disk(r, d, &path, members, folder, depth + 1);
                    }
                } else {
                    let m = members(&path, None);
                    let shown = match (&m, folder) {
                        (Some(m), Some(f)) if m == f => None,
                        (None, Some(_)) => Some("no target".to_string()),
                        _ => m,
                    };
                    r.push(
                        parent,
                        &name,
                        false,
                        Some(file_icon(&name)),
                        shown,
                        Some(path),
                    );
                }
            }
        }
        for item in &p.navigator {
            add(&mut r, pid, item, &members);
        }
        let t = r.push(
            pid,
            "Targets",
            true,
            folder(),
            Some(p.targets.len().to_string()),
            None,
        );
        for target in &p.targets {
            r.push(
                t,
                &target.name,
                false,
                Some(kind_icon(&target.kind)),
                Some(target.kind.replace('-', " ")),
                None,
            );
        }
        if !p.packages.is_empty() {
            let d = r.push(
                pid,
                "Package Dependencies",
                true,
                folder(),
                Some(p.packages.len().to_string()),
                None,
            );
            for pkg in &p.packages {
                r.push(
                    d,
                    &pkg.name,
                    false,
                    Some(icon(include_bytes!("../../../icons/library.svg"))),
                    Some(if pkg.local.is_some() {
                        "local".into()
                    } else {
                        pkg.location.clone()
                    }),
                    pkg.local.as_ref().map(|l| l.join("Package.swift")),
                );
            }
        }
    }
    r
}

/// The widget brought up to date with the view, if it changed.
pub(crate) fn sync(tree: &mut WidgetTree, view: &View) {
    if !view.dirty.replace(false) {
        return;
    }
    let Some(list) = view.tree.get() else {
        return;
    };
    let r = rows(&view.projects.borrow());
    let has = r.nodes.len() > 1;
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
    v.set_tree(FileTree {
        root: PathBuf::new(),
        nodes: r.nodes,
        mounts: Vec::new(),
    });
    v.set_node_icons(r.icons);
    v.set_node_details(r.details);
    if has && !view.shown.replace(true) {
        v.expand_all();
    }
    *view.srcs.borrow_mut() = r.srcs;
    tree.set_needs_layout();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_as_xcode_shows_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/xcode-app")
            .canonicalize()
            .unwrap();
        let projects =
            crate::tooling::swift::xcode_model::projects_of(&root.join("Notes.xcworkspace"));
        let r = rows(&projects);
        let at = |name: &str| r.nodes.iter().position(|n| &*n.name == name).unwrap();
        let names: Vec<&str> = r.nodes.iter().skip(1).map(|n| &*n.name).collect();
        assert_eq!(
            names,
            [
                "Notes",
                "Notes",
                "ContentView.swift",
                "NotesApp.swift",
                "NotesKit",
                "NoteFormatter.swift",
                "NotesTests",
                "NotesTests.swift",
                "Targets",
                "Notes",
                "NotesTests",
                "NotesKit",
                "Package Dependencies",
                "Shared"
            ]
        );
        let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
        // Files in a synchronized folder: their folder's target, unsaid.
        assert_eq!(detail(at("ContentView.swift")), None);
        assert_eq!(detail(2), Some("Notes"), "the folder says it");
        // A group's file says its own.
        assert_eq!(detail(at("NoteFormatter.swift")), Some("NotesKit"));
        assert_eq!(detail(1), Some("3 targets"));
        assert_eq!(
            r.srcs[at("ContentView.swift")],
            Some(root.join("Notes/ContentView.swift"))
        );
        assert_eq!(
            r.srcs[at("Shared")],
            Some(root.join("Packages/Shared/Package.swift"))
        );
    }
}
