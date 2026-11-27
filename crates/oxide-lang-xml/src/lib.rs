//! XML (ADR 0006, D-370): its tree-sitter grammar with highlighting
//! (adapted from upstream's: tags, attributes, values, entities, the
//! declaration, DTDs, CDATA, comments), elements folding and giving
//! sticky headers, elements as symbols (breadcrumbs, Structure; each
//! labelled by its start tag), and `<!-- -->` comments. Many formats are
//! XML underneath (SVG, XSLT, XSD, property lists, interface files), so
//! their extensions open as XML. No language server and no tooling, so no
//! profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

/// Extensions that open as XML.
const EXTENSIONS: &[&str] = &[
    "xml",
    "xsd",
    "xsl",
    "xslt",
    "svg",
    "plist",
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

pub struct Xml;

impl Language for Xml {
    fn id(&self) -> &'static str {
        "xml"
    }

    fn name(&self) -> &'static str {
        "XML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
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
