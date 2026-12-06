//! PlantUML (S25, IntelliJ's PlantUML support in Markdown): diagrams
//! written as text. A Markdown code block fenced `plantuml` (or `puml`)
//! shows as its picture in the preview, and `.puml` files preview as one.
//!
//! Drawing is PlantUML's own (its jar, MIT edition), run with a Java found
//! on the machine: the jar is downloaded once you agree (D-463's
//! downloads), and each diagram is drawn on a worker and kept, so the
//! preview shows it when it's done (`tooling::plantuml`).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
mod tooling;

use oxide_workbench::language::{
    CommentContribution, DiagramColors, DiagramContribution, Language, LanguageContributions,
    PreviewContribution,
};

pub struct PlantUml;

const EXTENSIONS: [&str; 4] = ["puml", "plantuml", "iuml", "pu"];

impl Language for PlantUml {
    fn id(&self) -> &'static str {
        "plantuml"
    }

    fn name(&self) -> &'static str {
        "PlantUML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            diagrams: vec![DiagramContribution {
                names: vec!["plantuml", "puml"],
                render,
                graph: None,
            }],
            previews: vec![PreviewContribution {
                extensions: EXTENSIONS.to_vec(),
                to_markup: |text| format!("```plantuml\n{}\n```\n", text.trim_end()),
                sync_scroll: None,
                anchor_line: None,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("'"),
                block: Some(("/'", "'/")),
                line_wrap: None,
            }],
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "PlantUML File",
                extension: "puml",
            }],
            docs: vec![
                oxide_workbench::docs::page("lang-plantuml", include_str!("../docs/plantuml.md"))
                    .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            ..Default::default()
        }
    }
}

/// `source` drawn as SVG: at once if it's been drawn before, else
/// started on a worker (the preview is drawn again when it's done) with
/// what's happening meanwhile.
pub fn render(source: &str, colors: &DiagramColors) -> Result<String, String> {
    tooling::plantuml::render(source, colors.dark)
}
