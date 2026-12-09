//! Mermaid (D-384): diagrams written as text, drawn in documents. A
//! Markdown code block fenced `mermaid` shows as its picture in the
//! preview; `.mmd` and `.mermaid` files preview as one.
//!
//! Drawing is merman's (pure Rust, following mermaid.js 12's layouts) with
//! Mermaid's `base` theme coloured from OxIDE's theme: flat shapes on the
//! document's background, as pele draws them. The SVG is made for resvg
//! (merman's `resvg_safe` pipeline) and rasterized by the doc renderer.

// serde_json's `json!` recurses per key: the theme's are many.
#![recursion_limit = "256"]

mod graph;

use std::cell::RefCell;

use merman::{
    MermaidEngine, OperationControl, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgRequest,
};
use oxide_workbench::language::{
    CommentContribution, DiagramColors, DiagramContribution, Language, LanguageContributions,
    PreviewContribution,
};
use serde_json::json;

pub struct Mermaid;

impl Language for Mermaid {
    fn id(&self) -> &'static str {
        "mermaid"
    }

    fn name(&self) -> &'static str {
        "Mermaid"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            new_files: Vec::new(),
            diagrams: vec![DiagramContribution {
                names: vec!["mermaid", "mmd"],
                render,
                graph: Some(graph::flowchart),
            }],
            previews: vec![PreviewContribution {
                extensions: vec!["mmd", "mermaid"],
                to_markup: |text| format!("```mermaid\n{}\n```\n", text.trim_end()),
                sync_scroll: None,
                anchor_line: None,
                // The header's info line (D-1112).
                info: Some(info),
            }],
            comments: vec![CommentContribution {
                extensions: vec!["mmd", "mermaid"],
                line: Some("%%"),
                block: None,
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

/// Mermaid's `base` theme in OxIDE's colours: flat shapes, thin outlines,
/// the document's own background.
fn site_config(c: &DiagramColors) -> SourcePresentationConfig {
    SourcePresentationConfig::from_value(json!({
        "theme": "base",
        "darkMode": c.dark,
        "fontFamily": c.font,
        "themeVariables": {
            "darkMode": c.dark,
            "background": c.background,
            "fontFamily": c.font,
            "fontSize": "14px",
            "primaryColor": c.node,
            "primaryBorderColor": c.node_border,
            "primaryTextColor": c.text,
            "secondaryColor": c.accent,
            "secondaryBorderColor": c.node_border,
            "secondaryTextColor": c.text,
            "tertiaryColor": c.group,
            "tertiaryBorderColor": c.node_border,
            "tertiaryTextColor": c.text,
            "mainBkg": c.node,
            "nodeBorder": c.node_border,
            "nodeTextColor": c.text,
            "textColor": c.text,
            "titleColor": c.text,
            "lineColor": c.line,
            "clusterBkg": c.group,
            "clusterBorder": c.node_border,
            "edgeLabelBackground": c.background,
            "actorBkg": c.node,
            "actorBorder": c.node_border,
            "actorTextColor": c.text,
            "actorLineColor": c.line,
            "signalColor": c.line,
            "signalTextColor": c.text,
            "labelBoxBkgColor": c.node,
            "labelBoxBorderColor": c.node_border,
            "labelTextColor": c.text,
            "loopTextColor": c.text,
            "activationBkgColor": c.accent,
            "activationBorderColor": c.node_border,
            "noteBkgColor": c.note,
            "noteTextColor": c.text,
            "noteBorderColor": c.note_border,
            "sequenceNumberColor": c.background,
        }
    }))
}

thread_local! {
    /// The renderer for the colours last drawn with (themes change rarely).
    static RENDERER: RefCell<Option<(DiagramColors, Renderer)>> = const { RefCell::new(None) };
}

/// Draw `source` as SVG in `colors`.
pub fn render(source: &str, colors: &DiagramColors) -> Result<String, String> {
    RENDERER.with(|r| {
        let mut r = r.borrow_mut();
        if r.as_ref().is_none_or(|(c, _)| c != colors) {
            let renderer = Renderer::new().with_presentation_engine(
                MermaidEngine::new().with_site_config(site_config(colors)),
            );
            *r = Some((colors.clone(), renderer));
        }
        let (_, renderer) = r.as_ref().expect("made above");
        let request = SvgRequest {
            pipeline: Some(merman::svg::SvgPipeline::resvg_safe()),
            ..Default::default()
        };
        match renderer.render(RenderRequest::svg(source, OperationControl::new(), request)) {
            Ok(RenderOutput::Svg(Some(svg))) => Ok(svg.svg().to_string()),
            Ok(_) => Err("not a Mermaid diagram".into()),
            Err(e) => Err(first_line(&e.to_string())),
        }
    })
}

/// An error's first line (parsers' run on with context).
fn first_line(s: &str) -> String {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(s)
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> DiagramColors {
        DiagramColors {
            dark: true,
            background: "#191a1c".into(),
            node: "#2b2d30".into(),
            node_border: "#5a5d63".into(),
            text: "#dfe1e5".into(),
            line: "#8c8f94".into(),
            group: "#232427".into(),
            note: "#3d3324".into(),
            note_border: "#806a3c".into(),
            accent: "#25324d".into(),
            font: "Inter".into(),
        }
    }

    /// Diagrams draw in the theme's colours; a mistake says what's wrong;
    /// several kinds of diagram are known.
    #[test]
    fn diagrams_draw_in_the_themes_colours() {
        let svg = render("flowchart LR\n  A[Start] --> B{Ready?}\n", &colors()).unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("Start") && svg.contains("Ready?"));
        assert!(svg.to_lowercase().contains("#2b2d30"), "the node colour");
        for kind in [
            "sequenceDiagram\n  A->>B: hi\n",
            "classDiagram\n  class Animal\n",
            "stateDiagram-v2\n  [*] --> Still\n",
            "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n",
            "pie title Pets\n  \"Dogs\" : 3\n  \"Cats\" : 2\n",
            "gantt\n  title Plan\n  section A\n  Task :a1, 2026-01-01, 3d\n",
        ] {
            assert!(render(kind, &colors()).is_ok(), "{kind}");
        }
        assert!(render("flowchart LR\n  A --> \n  [[[", &colors()).is_err());
        assert!(render("hello there", &colors()).is_err());
    }
}

/// The preview header's part of the info line (D-1112): "Mermaid" and the
/// diagram's kind, from its first statement (after front matter and
/// `%%` comments and directives).
fn info(_: &std::path::Path, text: &str) -> String {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .peekable();
    if lines.peek() == Some(&"---") {
        lines.next();
        for l in lines.by_ref() {
            if l == "---" {
                break;
            }
        }
    }
    let first = lines
        .find(|l| !l.starts_with("%%"))
        .and_then(|l| l.split_whitespace().next())
        .unwrap_or("");
    let kind = match first {
        "graph" | "flowchart" | "flowchart-elk" => "flowchart",
        "sequenceDiagram" => "sequence diagram",
        "classDiagram" | "classDiagram-v2" => "class diagram",
        "stateDiagram" | "stateDiagram-v2" => "state diagram",
        "erDiagram" => "entity relationship diagram",
        "journey" => "user journey",
        "gantt" => "Gantt chart",
        "pie" => "pie chart",
        "quadrantChart" => "quadrant chart",
        "requirementDiagram" => "requirement diagram",
        "gitGraph" => "Git graph",
        "C4Context" | "C4Container" | "C4Component" | "C4Dynamic" | "C4Deployment" => "C4 diagram",
        "mindmap" => "mind map",
        "timeline" => "timeline",
        "sankey-beta" | "sankey" => "Sankey diagram",
        "xychart-beta" | "xychart" => "XY chart",
        "block-beta" | "block" => "block diagram",
        "packet-beta" | "packet" => "packet diagram",
        "kanban" => "Kanban board",
        "architecture-beta" | "architecture" => "architecture diagram",
        "radar-beta" | "radar" => "radar chart",
        _ => return "Mermaid".into(),
    };
    format!("Mermaid \u{b7} {kind}")
}

#[cfg(test)]
mod info_tests {
    #[test]
    fn the_diagram_kind_from_its_first_statement() {
        let p = std::path::Path::new("a.mmd");
        assert_eq!(
            super::info(
                p,
                "---\ntitle: T\n---\n%% c\nsequenceDiagram\n  A->>B: hi\n"
            ),
            "Mermaid \u{b7} sequence diagram"
        );
        assert_eq!(
            super::info(p, "graph TD\nA-->B\n"),
            "Mermaid \u{b7} flowchart"
        );
        assert_eq!(super::info(p, ""), "Mermaid");
    }
}
