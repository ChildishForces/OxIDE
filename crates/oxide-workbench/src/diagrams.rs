//! Diagrams (S21, L248), as IntelliJ's **Show Diagram** (⌥⇧⌘U): a
//! picture of the project's structure that a profile draws from what it
//! knows (its packages and what they depend on, a package's modules).
//!
//! A profile describes a [`Graph`]: nodes (each with the file it stands
//! for), edges, groups. A diagram language that can write graphs
//! ([`GraphWriter`], from a `DiagramContribution`) turns it into its own
//! text, laid out as **Settings ▸ Tools ▸ Diagrams** says ([`Layout`]).
//! The platform writes that into a page in the project's data folder (the
//! picture first, then each node linked to its file) and opens it in its
//! preview, where the picture is drawn and the links go to the files.

use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;

use crate::settings::{SettingDef, Settings};

pub const SHOW_DIAGRAM: Action = Action::new("ide.showDiagram");

/// A diagram a profile offers: its id and title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramKind {
    pub id: String,
    pub title: String,
}

/// How a node stands out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeKind {
    /// One of the project's own.
    #[default]
    Own,
    /// From outside the project (a library).
    External,
    /// The one the diagram is about (the current file's).
    Focus,
    /// Only for tests or building: shown with weak edges.
    Weak,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// Unique in the graph.
    pub id: String,
    pub label: String,
    /// A second line (a version, a kind).
    pub detail: Option<String>,
    pub kind: NodeKind,
    /// The group (a box around nodes) it's in, by the group's id.
    pub group: Option<String>,
    /// The file it stands for, to go to.
    pub file: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EdgeKind {
    /// Uses or depends on.
    #[default]
    Uses,
    /// A weaker tie (only for tests or building).
    Weak,
    /// Contains.
    Contains,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub kind: EdgeKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub title: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

/// Which way the layers go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    TopDown,
    LeftRight,
    BottomUp,
    RightLeft,
}

/// How edges are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    #[default]
    Rounded,
    Straight,
    Stepped,
}

/// The layout, from Settings ▸ Tools ▸ Diagrams.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub direction: Direction,
    pub curve: Curve,
    /// Between nodes side by side, and between layers (px).
    pub node_spacing: u32,
    pub layer_spacing: u32,
    pub edge_labels: bool,
    /// Libraries shown, besides the project's own.
    pub externals: bool,
    /// Weak edges (only for tests or building) shown.
    pub weak: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            direction: Direction::TopDown,
            curve: Curve::Rounded,
            node_spacing: 50,
            layer_spacing: 50,
            edge_labels: true,
            externals: true,
            weak: false,
        }
    }
}

/// A diagram language's writer of graphs: its fenced blocks' name and
/// its text for a graph.
#[derive(Clone, Copy)]
pub struct GraphWriter {
    pub name: &'static str,
    pub write: fn(&Graph, &Layout) -> String,
}

const PAGE: &str = "Tools/Diagrams";
pub const DIRECTION: &str = "diagrams.direction";
pub const CURVE: &str = "diagrams.curve";
pub const NODE_SPACING: &str = "diagrams.node_spacing";
pub const LAYER_SPACING: &str = "diagrams.layer_spacing";
pub const EDGE_LABELS: &str = "diagrams.edge_labels";
pub const EXTERNALS: &str = "diagrams.show_libraries";
pub const WEAK: &str = "diagrams.show_dev";

const DIRECTIONS: [(&str, &str); 4] = [
    ("down", "Top to bottom"),
    ("right", "Left to right"),
    ("up", "Bottom to top"),
    ("left", "Right to left"),
];
const CURVES: [(&str, &str); 3] = [
    ("rounded", "Rounded"),
    ("straight", "Straight"),
    ("stepped", "Orthogonal"),
];
const SPACINGS: [(&str, &str); 4] = [
    ("30", "Compact"),
    ("50", "Normal"),
    ("80", "Roomy"),
    ("120", "Spacious"),
];

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(DIRECTION, "Layout direction", PAGE, &DIRECTIONS, "down")
            .section("Layout")
            .help("Which way a diagram's layers go: what depends on something is drawn before it."),
        SettingDef::choice(CURVE, "Edges", PAGE, &CURVES, "rounded").section("Layout"),
        SettingDef::choice(NODE_SPACING, "Space between nodes", PAGE, &SPACINGS, "50")
            .section("Layout"),
        SettingDef::choice(LAYER_SPACING, "Space between layers", PAGE, &SPACINGS, "50")
            .section("Layout"),
        SettingDef::bool(EDGE_LABELS, "Show edge labels", PAGE, true).section("Show"),
        SettingDef::bool(EXTERNALS, "Show libraries", PAGE, true)
            .section("Show")
            .help("Besides the project's own packages: what they depend on from elsewhere."),
        SettingDef::bool(
            WEAK,
            "Show dependencies for tests and building",
            PAGE,
            false,
        )
        .section("Show"),
    ]
}

/// The layout the settings say.
pub fn layout(s: &Settings) -> Layout {
    let spacing = |k: &str| s.text(k).parse().unwrap_or(50);
    Layout {
        direction: match s.text(DIRECTION).as_str() {
            "right" => Direction::LeftRight,
            "up" => Direction::BottomUp,
            "left" => Direction::RightLeft,
            _ => Direction::TopDown,
        },
        curve: match s.text(CURVE).as_str() {
            "straight" => Curve::Straight,
            "stepped" => Curve::Stepped,
            _ => Curve::Rounded,
        },
        node_spacing: spacing(NODE_SPACING),
        layer_spacing: spacing(LAYER_SPACING),
        edge_labels: s.bool(EDGE_LABELS),
        externals: s.bool(EXTERNALS),
        weak: s.bool(WEAK),
    }
}

/// `g` with what `layout` hides taken out: libraries, weak edges, and
/// nodes left with no edges that aren't the project's own.
pub fn filtered(g: &Graph, layout: &Layout) -> Graph {
    let mut g = g.clone();
    if !layout.weak {
        g.edges.retain(|e| e.kind != EdgeKind::Weak);
    }
    let keep = |n: &Node| match n.kind {
        NodeKind::External => {
            layout.externals && g.edges.iter().any(|e| e.to == n.id || e.from == n.id)
        }
        NodeKind::Weak => layout.weak,
        _ => true,
    };
    let kept: std::collections::HashSet<String> = g
        .nodes
        .iter()
        .filter(|n| keep(n))
        .map(|n| n.id.clone())
        .collect();
    g.nodes.retain(|n| kept.contains(&n.id));
    g.edges
        .retain(|e| kept.contains(&e.from) && kept.contains(&e.to));
    if !layout.edge_labels {
        for e in &mut g.edges {
            e.label = None;
        }
    }
    g
}

/// The page for `g`: its title, the picture as `writer` writes it, then
/// each node with a file linked to it.
pub fn page(g: &Graph, layout: &Layout, writer: &GraphWriter) -> String {
    let g = filtered(g, layout);
    let mut out = format!("# {}\n\n", g.title);
    if g.nodes.is_empty() {
        out.push_str(&oxide_ui::i18n::tr("Nothing to draw."));
        out.push('\n');
        return out;
    }
    out.push_str(&format!("```{}\n", writer.name));
    out.push_str((writer.write)(&g, layout).trim_end());
    out.push_str("\n```\n");
    let mut linked: Vec<&Node> = g.nodes.iter().filter(|n| n.file.is_some()).collect();
    linked.sort_by_key(|n| n.label.to_lowercase());
    if !linked.is_empty() {
        out.push_str(&format!("\n## {}\n\n", oxide_ui::i18n::tr("Go to")));
        for n in linked {
            let f = n
                .file
                .as_ref()
                .map(|f| f.to_string_lossy())
                .unwrap_or_default();
            // `<…>` keeps spaces in the path a link's.
            out.push_str(&format!("- [{}](<{}>)", n.label.replace(']', "\\]"), f));
            if let Some(d) = &n.detail {
                out.push_str(&format!(" {d}"));
            }
            out.push('\n');
        }
    }
    out
}

/// Where `kind`'s page for the project at `root` goes: the project's own
/// folder in the data folder.
pub fn page_path(root: &Path, kind: &DiagramKind) -> Option<PathBuf> {
    let safe: String = kind
        .id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    Some(
        crate::state::project_dir(root)?
            .join("diagrams")
            .join(format!("{safe}.md")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        let n = |id: &str, kind| Node {
            id: id.into(),
            label: id.into(),
            kind,
            file: Some(PathBuf::from(format!("/p/{id}/manifest"))),
            ..Default::default()
        };
        Graph {
            title: "Dependencies".into(),
            nodes: vec![
                n("app", NodeKind::Focus),
                n("core", NodeKind::Own),
                Node {
                    file: None,
                    ..n("serde", NodeKind::External)
                },
                Node {
                    file: None,
                    ..n("proptest", NodeKind::External)
                },
            ],
            edges: vec![
                Edge {
                    from: "app".into(),
                    to: "core".into(),
                    label: Some("path".into()),
                    kind: EdgeKind::Uses,
                },
                Edge {
                    from: "core".into(),
                    to: "serde".into(),
                    label: None,
                    kind: EdgeKind::Uses,
                },
                Edge {
                    from: "core".into(),
                    to: "proptest".into(),
                    label: Some("dev".into()),
                    kind: EdgeKind::Weak,
                },
            ],
            groups: Vec::new(),
        }
    }

    #[test]
    fn what_the_settings_hide() {
        let g = graph();
        let l = Layout::default();
        let f = filtered(&g, &l);
        assert_eq!(f.nodes.len(), 3, "proptest only for tests: hidden");
        assert_eq!(f.edges.len(), 2);
        let f = filtered(
            &g,
            &Layout {
                externals: false,
                edge_labels: false,
                ..l
            },
        );
        assert_eq!(
            f.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            ["app", "core"]
        );
        assert!(f.edges.iter().all(|e| e.label.is_none()));
        let f = filtered(&g, &Layout { weak: true, ..l });
        assert_eq!(f.nodes.len(), 4);
    }

    #[test]
    fn the_page() {
        let w = GraphWriter {
            name: "graph",
            write: |g, _| format!("{} nodes", g.nodes.len()),
        };
        let p = page(&graph(), &Layout::default(), &w);
        assert!(p.starts_with("# Dependencies\n\n```graph\n3 nodes\n```\n"));
        assert!(p.contains("- [app](</p/app/manifest>)\n- [core](</p/core/manifest>)"));
        let empty = Graph {
            title: "None".into(),
            ..Default::default()
        };
        assert!(page(&empty, &Layout::default(), &w).contains("Nothing to draw"));
    }

    #[test]
    fn the_settings_layout() {
        let mut s = Settings::new(crate::settings::platform());
        assert_eq!(layout(&s), Layout::default());
        s.set(
            DIRECTION,
            Some("right".into()),
            crate::settings::Scope::Global,
        );
        s.set(
            CURVE,
            Some("stepped".into()),
            crate::settings::Scope::Global,
        );
        let l = layout(&s);
        assert_eq!(
            (l.direction, l.curve),
            (Direction::LeftRight, Curve::Stepped)
        );
    }
}
