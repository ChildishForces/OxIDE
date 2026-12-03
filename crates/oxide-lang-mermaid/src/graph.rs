//! A profile's graph as a Mermaid flowchart (S21: Show Diagram): each node
//! a box (the project's own solid, libraries dashed, the one it's about
//! bold), groups as subgraphs, edges as arrows (dotted for weak ties,
//! plain lines for containment), laid out as Settings ▸ Tools ▸ Diagrams
//! says.

use oxide_workbench::diagrams::{Curve, Direction, EdgeKind, Graph, Layout, NodeKind};

/// Text safe inside `["…"]`.
fn quoted(s: &str) -> String {
    s.replace('"', "#quot;")
        .replace('<', "#lt;")
        .replace('>', "#gt;")
}

pub fn flowchart(g: &Graph, layout: &Layout) -> String {
    let curve = match layout.curve {
        Curve::Rounded => "basis",
        Curve::Straight => "linear",
        Curve::Stepped => "step",
    };
    let dir = match layout.direction {
        Direction::TopDown => "TD",
        Direction::LeftRight => "LR",
        Direction::BottomUp => "BT",
        Direction::RightLeft => "RL",
    };
    let mut out = format!(
        "%%{{init: {{\"flowchart\": {{\"curve\": \"{curve}\", \"nodeSpacing\": {}, \"rankSpacing\": {}}}}}}}%%\nflowchart {dir}\n",
        layout.node_spacing, layout.layer_spacing
    );
    // Ids Mermaid can't misread: by position.
    let id = |node: &str| {
        g.nodes
            .iter()
            .position(|n| n.id == node)
            .map(|i| format!("n{i}"))
    };
    let node_line = |i: usize| {
        let n = &g.nodes[i];
        let label = match &n.detail {
            Some(d) => format!("{}<br/>{}", quoted(&n.label), quoted(d)),
            None => quoted(&n.label),
        };
        format!("n{i}[\"{label}\"]")
    };
    // A group around every node says nothing, and merman lays a
    // subgraph out top to bottom whatever the direction: left out.
    let groups: Vec<&oxide_workbench::diagrams::Group> = g
        .groups
        .iter()
        .filter(|grp| {
            !g.nodes
                .iter()
                .all(|n| n.group.as_deref() == Some(grp.id.as_str()))
        })
        .collect();
    for (gi, grp) in groups.iter().enumerate() {
        out.push_str(&format!("  subgraph g{gi}[\"{}\"]\n", quoted(&grp.label)));
        for (i, _) in g
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.group.as_deref() == Some(grp.id.as_str()))
        {
            out.push_str(&format!("    {}\n", node_line(i)));
        }
        out.push_str("  end\n");
    }
    for (i, n) in g.nodes.iter().enumerate() {
        let grouped = n
            .group
            .as_ref()
            .is_some_and(|gid| groups.iter().any(|grp| grp.id == *gid));
        if !grouped {
            out.push_str(&format!("  {}\n", node_line(i)));
        }
    }
    for e in &g.edges {
        let (Some(a), Some(b)) = (id(&e.from), id(&e.to)) else {
            continue;
        };
        let arrow = match e.kind {
            EdgeKind::Uses => "-->",
            EdgeKind::Weak => "-.->",
            EdgeKind::Contains => "---",
        };
        match &e.label {
            Some(l) if !l.is_empty() => {
                out.push_str(&format!("  {a} {arrow}|\"{}\"| {b}\n", quoted(l)))
            }
            _ => out.push_str(&format!("  {a} {arrow} {b}\n")),
        }
    }
    let of = |k: NodeKind| {
        g.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == k)
            .map(|(i, _)| format!("n{i}"))
            .collect::<Vec<_>>()
    };
    let (focus, external) = (of(NodeKind::Focus), of(NodeKind::External));
    if !focus.is_empty() {
        out.push_str("  classDef focus stroke-width:3px\n");
        out.push_str(&format!("  class {} focus\n", focus.join(",")));
    }
    if !external.is_empty() {
        out.push_str("  classDef external stroke-dasharray:4 3\n");
        out.push_str(&format!("  class {} external\n", external.join(",")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::diagrams::{Edge, Group, Node};

    fn graph() -> Graph {
        let n = |id: &str, kind, group: Option<&str>| Node {
            id: id.into(),
            label: format!("{id} \"x\""),
            detail: (kind == NodeKind::External).then(|| "1.0".to_string()),
            kind,
            group: group.map(String::from),
            file: None,
        };
        Graph {
            title: "T".into(),
            nodes: vec![
                n("app", NodeKind::Focus, Some("ws")),
                n("core", NodeKind::Own, Some("ws")),
                n("serde", NodeKind::External, None),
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
                    kind: EdgeKind::Weak,
                },
            ],
            groups: vec![Group {
                id: "ws".into(),
                label: "Workspace".into(),
            }],
        }
    }

    #[test]
    fn a_graph_as_a_flowchart() {
        let text = flowchart(
            &graph(),
            &Layout {
                direction: Direction::LeftRight,
                curve: Curve::Stepped,
                ..Default::default()
            },
        );
        assert!(text.contains("\"curve\": \"step\""), "{text}");
        assert!(text.contains("flowchart LR\n"));
        assert!(text.contains("  subgraph g0[\"Workspace\"]\n    n0[\"app #quot;x#quot;\"]\n"));
        assert!(text.contains("  n2[\"serde #quot;x#quot;<br/>1.0\"]\n"));
        assert!(text.contains("  n0 -->|\"path\"| n1\n"));
        assert!(text.contains("  n1 -.-> n2\n"));
        assert!(text.contains("class n0 focus") && text.contains("class n2 external"));
    }

    #[test]
    fn a_group_of_everything_isnt_drawn() {
        let mut g = graph();
        g.nodes.truncate(2);
        g.edges.truncate(1);
        let text = flowchart(&g, &Layout::default());
        assert!(!text.contains("subgraph"), "{text}");
        assert!(text.contains("  n0[\"app #quot;x#quot;\"]\n  n1["));
    }

    /// What it writes, Mermaid draws: every label in the picture.
    #[test]
    fn mermaid_draws_it() {
        for layout in [
            Layout::default(),
            Layout {
                direction: Direction::RightLeft,
                curve: Curve::Straight,
                node_spacing: 120,
                layer_spacing: 30,
                ..Default::default()
            },
        ] {
            let text = flowchart(&graph(), &layout);
            let svg = crate::render(&text, &oxide_workbench::language::DiagramColors::current())
                .unwrap_or_else(|e| panic!("{e}\n{text}"));
            for l in ["app", "core", "serde", "Workspace", "path"] {
                assert!(svg.contains(l), "{l} not drawn:\n{text}");
            }
        }
    }
}
