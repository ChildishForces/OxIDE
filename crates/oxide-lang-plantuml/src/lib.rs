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
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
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
                // The header's info line (D-1112).
                info: Some(info),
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

/// The preview header's part of the info line (D-1112): "PlantUML" and
/// how many diagrams the file holds (`@start…` blocks), when it's more
/// than one.
fn info(_: &std::path::Path, text: &str) -> String {
    let diagrams = text
        .lines()
        .filter(|l| l.trim_start().to_ascii_lowercase().starts_with("@start"))
        .count();
    if diagrams > 1 {
        format!(
            "PlantUML \u{b7} {}",
            oxide_workbench::language::counted(diagrams, "diagram", "diagrams")
        )
    } else {
        "PlantUML".into()
    }
}

#[cfg(test)]
mod info_tests {
    #[test]
    fn diagrams_counted_when_several() {
        let p = std::path::Path::new("a.puml");
        assert_eq!(super::info(p, "@startuml\nA -> B\n@enduml\n"), "PlantUML");
        assert_eq!(
            super::info(p, "@startuml\n@enduml\n@startmindmap\n@endmindmap\n"),
            "PlantUML \u{b7} 2 diagrams"
        );
    }
}
