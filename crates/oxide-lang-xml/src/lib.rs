//! XML (ADR 0006, D-370): its tree-sitter grammar with highlighting
//! (adapted from upstream's: tags, attributes, values, entities, the
//! declaration, DTDs, CDATA, comments), elements folding and giving
//! sticky headers, elements as symbols (breadcrumbs, Structure; each
//! labelled by its start tag), and `<!-- -->` comments. Many formats are
//! XML underneath (SVG, XSLT, XSD, property lists, interface files), so
//! their extensions open as XML. OxIDE's own XML server, in process
//! (S25, `server`): well-formedness, XSD and DTD validation and
//! completion, schema resources, namespaces, Reformat Code, XSLT's
//! templates and variables; the XML actions (`actions`: XPath, the
//! generators). No tooling, so no profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

pub mod actions;
pub mod check;
/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod dom;
pub mod format;
pub mod generate;
pub mod plist;
mod plist_outline;
pub mod resources;
mod run;
pub mod schema;
pub mod server;
pub mod xslt;

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

/// The schemas mapped to local files (Schemas and DTDs).
const RESOURCES: &str = "xml.resources";

/// Extensions that open as XML.
const EXTENSIONS: &[&str] = &[
    "xml",
    "xsd",
    "xsl",
    "xslt",
    "svg",
    "plist",
    "entitlements",
    "stringsdict",
    "xcprivacy",
    "mobileconfig",
    "webloc",
    "xaml",
    "xib",
    "storyboard",
    "wsdl",
    "rss",
    "atom",
    "csproj",
    "fsproj",
    "vbproj",
    "props",
    "targets",
    "resx",
    "iml",
    // .NET's XML solutions and NuGet's package manifests (D-459).
    "slnx",
    "nuspec",
];

/// The ones that are Apple's property lists, in XML or in their binary
/// format.
const PLISTS: &[&str] = &[
    "plist",
    "entitlements",
    "stringsdict",
    "xcprivacy",
    "mobileconfig",
    "webloc",
];

pub struct Xml;

impl Language for Xml {
    fn id(&self) -> &'static str {
        "xml"
    }

    fn name(&self) -> &'static str {
        "XML"
    }

    fn contributions(&self) -> LanguageContributions {
        oxide_lsp::register_in_process(server::COMMAND, server::serve);
        oxide_text::register_binary_format(&plist::BINARY);
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            outlines: vec![plist_outline::contribution()],
            language_servers: vec![oxide_workbench::language::LanguageServer {
                language_id: "xml",
                extensions: EXTENSIONS.to_vec(),
                command: server::COMMAND.into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: vec![("xsl", "xsl"), ("xslt", "xsl")],
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: Some(serde_json::json!({ "xml": { "resources": "" } })),
                settings: serde_json::json!({ "xml": { "resources": "" } }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: oxide_workbench::language::repository_root,
                semantic_capture: oxide_workbench::language::standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            settings: vec![oxide_workbench::settings::SettingDef::list(
                RESOURCES,
                "External schemas and DTDs",
                "Languages & Frameworks/Schemas and DTDs",
                oxide_ui::kit::widgets::ListItems::Text,
            )
            .help("Addresses (a schema's or DTD's URI, as documents name it) read from a local file instead: one a row, `uri = path`.")],
            docs: vec![oxide_workbench::docs::page("lang-xml", include_str!("../docs/xml.md")).with_screenshots(crate::doc_shots::SCREENSHOTS)],
            // The XSLT run configuration (S25).
            config_types: vec![run::xslt_type()],
            // XPath and the XML actions (S25).
            commands: vec![actions::commands(EXTENSIONS.to_vec())],
            server_config: vec![oxide_workbench::language::ServerConfig {
                language: "xml",
                apply: |settings, server| {
                    let lines = settings.list(RESOURCES).join("\n");
                    let v = serde_json::json!({ "xml": { "resources": lines } });
                    server.settings = v.clone();
                    server.init_options = Some(v);
                },
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "XML File",
                extension: "xml",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["xml"],
                extensions: EXTENSIONS.to_vec(),
                make: std::sync::Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: None,
                block: Some(("<!--", "-->")),
                line_wrap: None,
            }],
            // SVG drawn beside its XML (D-532), as Markdown's preview: the
            // file as a picture, through the documents' diagram support.
            diagrams: vec![oxide_workbench::language::DiagramContribution {
                names: vec!["svg"],
                render: |source, _| svg_preview(source),
                graph: None,
            }],
            previews: vec![oxide_workbench::language::PreviewContribution {
                extensions: vec!["svg"],
                to_markup: |text| format!("```svg\n{}\n```\n", text.trim_end()),
                sync_scroll: None,
                anchor_line: None,
                // The header's info line (D-1112).
                info: Some(svg_info),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("XML", tree_sitter_xml::LANGUAGE_XML.into(), HIGHLIGHTS)?
            .with_scopes(&["element"])
            .with_folds(&["Comment", "CDSect", "doctypedecl"], &[])
            .with_symbols(&[("element", "")]),
    )
}

/// An SVG file for its preview (D-532): as it is, or, when it's small (an
/// icon), inside an outer picture that draws it larger, so a 16 px icon
/// isn't 16 px in the preview. One that doesn't parse is its error, which
/// the preview shows (D-539).
fn svg_preview(source: &str) -> Result<String, String> {
    let img = oxide_render::SvgImage::parse(source)?;
    let (w, h) = img.size();
    let big = w.max(h);
    if big <= 0.0 || big >= 128.0 {
        return Ok(source.to_string());
    }
    let k = 256.0 / big;
    // The document's own element, without its prolog or doctype.
    let start = source.find("<svg").unwrap_or(0);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {w} {h}\">{}</svg>",
        w * k,
        h * k,
        &source[start..]
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Xml.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Elements are symbols, nested as the document is, each labelled
    /// by its start tag; tags and attributes get their colours.
    #[test]
    fn elements_are_symbols_and_tags_are_coloured() {
        let text = "<?xml version=\"1.0\"?>\n<project name=\"x\">\n  <dependency>\n    <id>a</id>\n  </dependency>\n</project>\n";
        let rope = Rope::from_str(text);
        let grammar = Arc::new(grammar().unwrap());
        let doc = SyntaxDoc::new(grammar.clone(), &Languages::default(), &rope);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["<project name=\"x\">"]);
        let at = text.find(">a<").unwrap() + 1;
        let path: Vec<String> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(path, ["<project name=\"x\">", "<dependency>", "<id>a</id>"]);
        let names = grammar.capture_names();
        let spans = doc.highlight_lines(&rope, 1..2);
        let captured = |word: &str| {
            let at = text.lines().nth(1).unwrap().find(word).unwrap();
            spans[0]
                .iter()
                .find(|s| s.bytes.contains(&at))
                .map(|s| names[s.capture as usize])
        };
        assert_eq!(captured("project"), Some("tag"));
        assert_eq!(captured("name"), Some("property"));
        assert_eq!(captured("\"x\""), Some("string"));
    }
}

/// The SVG preview header's part of the info line (D-1112): "SVG" and the
/// picture's size, from the root's `width` and `height`, else its
/// `viewBox`.
fn svg_info(_: &std::path::Path, text: &str) -> String {
    let Some(start) = text.find("<svg") else {
        return "SVG".into();
    };
    let tag = &text[start..];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    let attr = |name: &str| -> Option<&str> {
        let mut rest = tag;
        while let Some(i) = rest.find(name) {
            let before = rest[..i].chars().next_back();
            let after = rest[i + name.len()..].trim_start();
            rest = &rest[i + name.len()..];
            if !before.is_some_and(char::is_whitespace) {
                continue;
            }
            let Some(v) = after.strip_prefix('=') else {
                continue;
            };
            let v = v.trim_start();
            let q = v.chars().next()?;
            if q != '"' && q != '\'' {
                continue;
            }
            let v = &v[1..];
            return v.find(q).map(|e| &v[..e]);
        }
        None
    };
    let number = |v: &str| -> Option<String> {
        let digits: String = v
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let unit = v.trim()[digits.len()..].trim();
        let n: f64 = digits.parse().ok()?;
        let n = if n.fract() == 0.0 {
            format!("{n:.0}")
        } else {
            format!("{n}")
        };
        Some(if unit.is_empty() || unit == "px" {
            n
        } else {
            format!("{n} {unit}")
        })
    };
    let size = match (
        attr("width").and_then(number),
        attr("height").and_then(number),
    ) {
        (Some(w), Some(h)) if !w.ends_with('%') && !h.ends_with('%') => Some((w, h)),
        _ => attr("viewBox").and_then(|v| {
            let n: Vec<&str> = v
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .collect();
            Some((number(n.get(2)?)?, number(n.get(3)?)?))
        }),
    };
    match size {
        Some((w, h)) => format!("SVG \u{b7} {w} \u{d7} {h}"),
        None => "SVG".into(),
    }
}

#[cfg(test)]
mod svg_info_tests {
    #[test]
    fn the_size_from_width_and_height_or_the_view_box() {
        let p = std::path::Path::new("a.svg");
        assert_eq!(
            super::svg_info(
                p,
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="16px">"#
            ),
            "SVG \u{b7} 24 \u{d7} 16"
        );
        assert_eq!(
            super::svg_info(p, r#"<svg stroke-width="2" viewBox="0 0 100.5 50">"#),
            "SVG \u{b7} 100.5 \u{d7} 50"
        );
        assert_eq!(
            super::svg_info(p, "<svg width='3cm' height='2cm'/>"),
            "SVG \u{b7} 3 cm \u{d7} 2 cm"
        );
        assert_eq!(super::svg_info(p, "<svg/>"), "SVG");
    }
}
