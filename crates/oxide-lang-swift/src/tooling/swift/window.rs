//! The Swift Package tool window (D-332), as the Cargo window (D-290): a
//! filter field over a tree of the package: its products (kind on the
//! right), its targets (an icon for their kind) and its dependencies (the
//! pinned version, else the requirement). Typing in the filter keeps the
//! rows whose name contains it, matches highlighted and everything open.
//! Double-clicking a target (or Enter) opens its first source file; the
//! package opens `Package.swift`; a local dependency its `Package.swift`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::swift::{Package, icon};

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`CargoSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches (hidden
    /// otherwise).
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's package, or why it failed; `None` before one ends.
    pub package: RefCell<Option<Result<Package, String>>>,
    /// The workspace's folder name (the tree's root).
    pub root_name: RefCell<String>,
    pub dirty: Cell<bool>,
    /// Each node's file: a target's source, a package's manifest.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Targets double-clicked, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// The packages open when a filter began, to open again when it's
    /// cleared (filtering opens everything).
    pub open_before: RefCell<Option<Vec<String>>>,
    /// The tree has been shown (it opens fully the first time: one
    /// package, a few rows).
    pub shown: Cell<bool>,
    /// The folder's Xcode containers (D-336).
    pub xcode: RefCell<Vec<XcodeRow>>,
    /// The folder has a `Package.swift` (else only its Xcode containers).
    pub has_package: Cell<bool>,
}

/// The window's widgets: the filter, the note line and the tree.
pub(crate) fn content(tree: &mut WidgetTree, view: Rc<View>) -> WidgetId {
    let host = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    let pad = |v: f32| LengthPercentage::length(v);
    let row = tree.add_child(
        host,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(2.0),
                bottom: pad(6.0),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    tree.add_child(
        row,
        SearchField::new("Filter products, targets and dependencies").on_change(move |_, text| {
            *v.query.borrow_mut() = text.trim().to_string();
            v.dirty.set(true);
        }),
    );
    let note = tree.add_child(
        host,
        Label::new("Syncing…")
            .color(theme::TEXT_MUTED)
            .with_style(Style {
                flex_shrink: 0.0,
                margin: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentageAuto::length(12.0),
                    right: oxide_ui::kit::taffy::LengthPercentageAuto::length(8.0),
                    top: oxide_ui::kit::taffy::LengthPercentageAuto::length(2.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(4.0),
                },
                ..Default::default()
            }),
    );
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
    let list = tree.add_child(host, list);
    tree.set_hidden(list, true);
    view.tree.set(Some(list));
    view.note.set(Some(note));
    host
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

/// The tree for `packages` filtered by `query` (case-insensitive, a part
/// of a name): its nodes, icons, right-hand details, highlighted matches,
/// and each node's source file.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
}

/// Where `query` is in `name` (bytes), ignoring case.
fn found(name: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let (n, q) = (name.to_lowercase(), query.to_lowercase());
    // Lowercasing ASCII keeps byte offsets; other text: no highlight.
    let at = n.find(&q)?;
    Some(if n.len() == name.len() {
        at..at + q.len()
    } else {
        0..0
    })
}

/// An Xcode container's row (D-336): its name, path, whether it's
/// active.
pub(crate) type XcodeRow = (String, PathBuf, bool);

pub(crate) fn rows(
    package: Option<&Package>,
    xcode: &[XcodeRow],
    query: &str,
    root_name: &str,
) -> Rows {
    let mut r = Rows {
        nodes: vec![node(root_name, 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
    };
    let hit = |name: &str| {
        found(name, query).map(|range| {
            let style = SpanStyle {
                color: MATCH.get(),
                bold: true,
                ..Default::default()
            };
            vec![(range, style)]
        })
    };
    // The folder's Xcode containers first, the active one marked.
    let shown: Vec<&XcodeRow> = xcode
        .iter()
        .filter(|(n, _, _)| query.is_empty() || found(n, query).is_some())
        .collect();
    if !shown.is_empty() {
        let fid = r.nodes.len() as u32;
        r.nodes[0].children.push(fid);
        r.nodes.push(node("Xcode", 0, 1, true));
        r.icons.push(Some(oxide_ui::icons::folder().clone()));
        r.details.push(None);
        r.spans.push(None);
        r.srcs.push(None);
        for (name, path, active) in shown {
            let id = r.nodes.len() as u32;
            r.nodes[fid as usize].children.push(id);
            r.nodes.push(node(name, fid, 2, false));
            r.icons.push(Some(if name.ends_with(".xcworkspace") {
                icon(include_bytes!("../../../icons/xcworkspace.svg"))
            } else {
                icon(include_bytes!("../../../icons/xcodeproj.svg"))
            }));
            r.details.push(Some(vec![if *active {
                "active".into()
            } else {
                String::new()
            }]));
            r.spans.push(hit(name));
            r.srcs.push(Some(path.clone()));
        }
    }
    let Some(p) = package else {
        return r;
    };
    let package_hit = hit(&p.name);
    let keep =
        |name: &str| query.is_empty() || package_hit.is_some() || found(name, query).is_some();
    let products: Vec<_> = p.products.iter().filter(|x| keep(&x.name)).collect();
    let targets: Vec<_> = p.targets.iter().filter(|x| keep(&x.name)).collect();
    let deps: Vec<_> = p.deps.iter().filter(|x| keep(&x.identity)).collect();
    if !query.is_empty()
        && package_hit.is_none()
        && products.is_empty()
        && targets.is_empty()
        && deps.is_empty()
    {
        return r;
    }
    let id = r.nodes.len() as u32;
    r.nodes[0].children.push(id);
    r.nodes.push(node(&p.name, 0, 1, true));
    r.icons.push(Some(icon(include_bytes!(
        "../../../icons/swiftPackage.svg"
    ))));
    // Its tools version; its platforms are in Package.swift.
    r.details
        .push(Some(vec![format!("tools {}", p.tools_version)]));
    r.spans.push(package_hit.clone());
    r.srcs
        .push((!p.manifest.as_os_str().is_empty()).then(|| p.manifest.clone()));
    // A folder of rows under the package.
    let folder = |r: &mut Rows, name: &str, count: usize| -> u32 {
        let fid = r.nodes.len() as u32;
        r.nodes[id as usize].children.push(fid);
        r.nodes.push(node(name, id, 2, true));
        r.icons.push(Some(oxide_ui::icons::folder().clone()));
        r.details.push(Some(vec![count.to_string()]));
        r.spans.push(None);
        r.srcs.push(None);
        fid
    };
    let row = |r: &mut Rows,
               parent: u32,
               name: &str,
               icon: Icon,
               detail: String,
               src: Option<PathBuf>| {
        let rid = r.nodes.len() as u32;
        r.nodes[parent as usize].children.push(rid);
        r.nodes.push(node(name, parent, 3, false));
        r.icons.push(Some(icon));
        r.details.push(Some(vec![detail]));
        r.spans.push(hit(name));
        r.srcs.push(src);
    };
    if !products.is_empty() {
        let f = folder(&mut r, "Products", products.len());
        for x in products {
            // A product opens its (first) target's first file.
            let src = p
                .targets
                .iter()
                .find(|t| x.targets.first() == Some(&t.name))
                .and_then(|t| t.first_source.clone());
            row(&mut r, f, &x.name, kind_icon(&x.kind), x.kind.clone(), src);
        }
    }
    if !targets.is_empty() {
        let f = folder(&mut r, "Targets", targets.len());
        for t in targets {
            row(
                &mut r,
                f,
                &t.name,
                kind_icon(&t.kind),
                t.kind.clone(),
                t.first_source.clone(),
            );
        }
    }
    if !deps.is_empty() {
        let f = folder(&mut r, "Dependencies", deps.len());
        for d in deps {
            let detail = d.pinned.clone().unwrap_or_else(|| d.requirement.clone());
            row(
                &mut r,
                f,
                &d.identity,
                icon(include_bytes!("../../../icons/library.svg")),
                detail,
                d.path.as_ref().map(|p| p.join("Package.swift")),
            );
        }
    }
    r
}

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

/// A product's or target's kind's icon.
fn kind_icon(kind: &str) -> Icon {
    match kind {
        "executable" | "snippet" => icon(include_bytes!("../../../icons/targetBin.svg")),
        "test" => icon(include_bytes!("../../../icons/targetTest.svg")),
        "plugin" | "macro" => icon(include_bytes!("../../../icons/plugin.svg")),
        "library" => icon(include_bytes!("../../../icons/library.svg")),
        _ => icon(include_bytes!("../../../icons/targetLib.svg")),
    }
}

/// Bring the widgets up to date with the view, if it changed: the tree
/// rebuilt (filtered), folders left open as they were (everything open
/// while filtering), or the note.
pub(crate) fn sync(tree: &mut WidgetTree, view: &View) {
    if !view.dirty.replace(false) {
        return;
    }
    let (Some(list), Some(note)) = (view.tree.get(), view.note.get()) else {
        return;
    };
    let query = view.query.borrow().clone();
    let package = view.package.borrow();
    let xcode = view.xcode.borrow();
    let shown = match package.as_ref() {
        _ if !view.has_package.get() => Ok(None),
        None if xcode.is_empty() => Err("Syncing…".to_string()),
        None => Ok(None),
        Some(Err(e)) => Err(format!("Swift package sync failed: {e}")),
        Some(Ok(p)) => Ok(Some(p)),
    };
    let package = match shown {
        Ok(p) => p,
        Err(text) => {
            set_note(tree, note, Some(&text));
            tree.set_hidden(list, true);
            return;
        }
    };
    let r = rows(package, &xcode, &query, &view.root_name.borrow());
    let empty = r.nodes.len() == 1;
    set_note(
        tree,
        note,
        match (empty, query.is_empty()) {
            (true, true) => Some("An empty package"),
            (true, false) => Some("Nothing matches"),
            _ => None,
        },
    );
    tree.set_hidden(list, empty);
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
    // Folders stay open across syncs (`set_tree` keeps them by path).
    // A filter opens everything; clearing it opens again what was open
    // before it began.
    let mut before = view.open_before.borrow_mut();
    if !query.is_empty() && before.is_none() {
        *before = Some(
            (0..v.row_count())
                .filter(|&row| v.is_expanded(row))
                .filter_map(|row| v.node_name(v.node_at(row)).map(str::to_string))
                .collect(),
        );
    }
    v.set_tree(FileTree {
        root: PathBuf::new(),
        nodes: r.nodes,
        mounts: Vec::new(),
    });
    v.set_node_icons(r.icons);
    v.set_node_details(r.details);
    v.set_node_spans(r.spans);
    if !query.is_empty() || !view.shown.replace(true) {
        v.expand_all();
    } else if let Some(open) = before.take() {
        v.collapse_all();
        for row in (0..v.row_count()).rev() {
            let n = v.node_at(row);
            if v.node_name(n)
                .is_some_and(|name| open.iter().any(|o| o == name))
            {
                v.set_expanded(row, true);
            }
        }
    }
    *view.srcs.borrow_mut() = r.srcs;
    tree.set_needs_layout();
}

fn set_note(tree: &mut WidgetTree, note: WidgetId, text: Option<&str>) {
    tree.set_hidden(note, text.is_none());
    if let (Some(t), Some(l)) = (text, tree.get_mut::<Label>(note))
        && l.text() != t
    {
        l.set_text(t);
    }
    tree.set_needs_layout();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> Package {
        crate::tooling::swift::parse_describe(
            r#"{ "name": "Greeter", "path": "/w", "tools_version": "6.0",
              "platforms": [ { "name": "macos", "version": "14.0" } ],
              "products": [ { "name": "greet", "targets": ["greet"], "type": { "executable": null } } ],
              "targets": [ { "name": "greet", "path": "Sources/greet", "sources": ["main.swift"], "type": "executable" },
                           { "name": "GreeterTests", "path": "Tests/GreeterTests", "sources": ["T.swift"], "type": "test" } ],
              "dependencies": [ { "identity": "yams", "requirement": { "range": [ { "lower_bound": "5.0.0", "upper_bound": "6.0.0" } ] }, "url": "u" } ] }"#,
        )
        .unwrap()
    }

    fn names(r: &Rows) -> Vec<String> {
        r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
    }

    #[test]
    fn products_targets_and_dependencies() {
        let r = rows(Some(&package()), &[], "", "w");
        assert_eq!(
            names(&r),
            [
                "Greeter",
                "Products",
                "greet",
                "Targets",
                "greet",
                "GreeterTests",
                "Dependencies",
                "yams"
            ]
        );
        let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].clone());
        assert_eq!(detail(1).as_deref(), Some("tools 6.0"));
        assert_eq!(detail(8).as_deref(), Some("5.0.0..<6.0.0"));
        assert_eq!(
            r.srcs[5],
            Some(PathBuf::from("/w/Sources/greet/main.swift"))
        );
        assert_eq!(r.srcs[1], Some(PathBuf::from("/w/Package.swift")));
    }

    #[test]
    fn xcode_containers_come_first() {
        let xcode = vec![
            (
                "Notes.xcworkspace".to_string(),
                PathBuf::from("/w/Notes.xcworkspace"),
                true,
            ),
            (
                "Notes.xcodeproj".to_string(),
                PathBuf::from("/w/Notes.xcodeproj"),
                false,
            ),
        ];
        let r = rows(None, &xcode, "", "w");
        assert_eq!(names(&r), ["Xcode", "Notes.xcworkspace", "Notes.xcodeproj"]);
        assert_eq!(r.details[2].as_ref().unwrap()[0], "active");
        let r = rows(Some(&package()), &xcode, "", "w");
        assert_eq!(
            names(&r)[..4],
            ["Xcode", "Notes.xcworkspace", "Notes.xcodeproj", "Greeter"]
        );
    }

    #[test]
    fn filtering_keeps_matches() {
        let r = rows(Some(&package()), &[], "test", "w");
        assert_eq!(names(&r), ["Greeter", "Targets", "GreeterTests"]);
        assert!(r.spans[3].is_some());
        assert_eq!(
            names(&rows(Some(&package()), &[], "zzz", "w")),
            Vec::<String>::new()
        );
    }
}
