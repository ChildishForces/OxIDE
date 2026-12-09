//! Starlark and Bazel (D-530): tree-sitter-starlark
//! with a query from OxIDE's Python one (Bazel's built-ins and `load`),
//! functions folding and as symbols, `#` comments, our own icon, Bazel's
//! files by name (`BUILD`, `WORKSPACE`, `MODULE.bazel`…), `.bzl`, `.star`
//! and Tilt's `Tiltfile`, and starpls as the language server where it's
//! installed, rooted at the Bazel workspace.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["bzl", "bazel", "star", "sky"];
/// Files that are Starlark by name.
const NAMES: &[&str] = &["BUILD", "WORKSPACE", "BUCK", "Tiltfile"];

/// A Bazel file's workspace: the nearest folder with `MODULE.bazel`,
/// `WORKSPACE`, `WORKSPACE.bazel` or `REPO.bazel`, else the repository.
fn bazel_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| {
            ["MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel", "REPO.bazel"]
                .iter()
                .any(|m| d.join(m).is_file())
        })
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/starlark.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Starlark;

impl Language for Starlark {
    fn id(&self) -> &'static str {
        "starlark"
    }

    fn name(&self) -> &'static str {
        "Starlark"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            grammars: vec![GrammarContribution {
                names: vec!["starlark", "bzl", "bazel", "python-starlark"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "bzl",
                names: NAMES.to_vec(),
                interpreters: vec![],
            }],
            language_servers: vec![LanguageServer {
                language_id: "starlark",
                extensions: EXTENSIONS.to_vec(),
                command: "starpls".into(),
                args: vec!["server"],
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: vec![".local/bin", ".cargo/bin", "go/bin"],
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or download starpls from github.com/withered-magic/starpls/releases and put it on your PATH",
                ),
                init_options: None,
                settings: serde_json::json!({}),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: bazel_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: NAMES.to_vec(),
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            components: vec![oxide_workbench::components::Component {
                id: "starpls",
                name: "starpls",
                description: "Starlark's and Bazel's language server",
                language: "Starlark",
                command: "starpls",
                source: oxide_workbench::components::Source::GitHub {
                    repo: "withered-magic/starpls",
                    assets: vec![
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "aarch64",
                            name: "starpls-darwin-arm64",
                            bin: "starpls",
                        },
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "x86_64",
                            name: "starpls-darwin-amd64",
                            bin: "starpls",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "x86_64",
                            name: "starpls-linux-amd64",
                            bin: "starpls",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "aarch64",
                            name: "starpls-linux-aarch64",
                            bin: "starpls",
                        },
                        oxide_workbench::components::Asset {
                            os: "windows",
                            arch: "x86_64",
                            name: "starpls-windows-amd64.exe",
                            bin: "starpls.exe",
                        },
                    ],
                },
                home: "https://github.com/withered-magic/starpls",
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(oxide_syntax::Grammar::new(
        "Starlark",
        tree_sitter_starlark::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_scopes(&["function_definition"])
    .with_folds(
        &[
            "function_definition",
            "for_statement",
            "if_statement",
            "while_statement",
            "with_statement",
            "argument_list",
            "list",
            "dictionary",
            "list_comprehension",
            "dictionary_comprehension",
        ],
        &["comment"],
    )
    .with_symbols(&[("function_definition", "()")]))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Starlark.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    pub(crate) fn spans(src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(
            !doc.tree().unwrap().root_node().has_error(),
            "parses: {src}"
        );
        let rows = rope.len_lines();
        let lines = doc.highlight_lines(&rope, 0..rows);
        lines
            .iter()
            .enumerate()
            .flat_map(|(row, spans)| {
                let line = rope.line(row).to_string();
                spans
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            doc.grammar().capture_names()[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(crate) fn symbols(src: &str) -> Vec<String> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        doc.symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect()
    }

    #[test]
    fn highlights_and_symbols() {
        let src = "load(\"@rules_cc//cc:defs.bzl\", \"cc_library\")\n\nDEPS = [\":base\"]\n\ndef shared(name, srcs = []):\n    \"\"\"A macro.\"\"\"\n    native.cc_library(name = name, srcs = glob([\"*.cc\"]) + srcs, deps = DEPS)\n\ncc_library(\n    name = \"lib\",\n    visibility = [\"//visibility:public\"],\n)\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("load"), Some("keyword"), "{all:?}");
        assert_eq!(cap("DEPS"), Some("constant"), "{all:?}");
        assert_eq!(cap("shared"), Some("function"), "{all:?}");
        assert_eq!(cap("glob"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("native"), Some("keyword"), "{all:?}");
        assert_eq!(
            cap("cc_library"),
            Some("function.method"),
            "native.cc_library"
        );
        assert_eq!(
            all.iter()
                .rfind(|(x, _)| x == "cc_library")
                .map(|(_, c)| c.as_str()),
            Some("function"),
            "a rule"
        );
        assert_eq!(cap("visibility"), Some("variable.parameter"), "{all:?}");
        assert_eq!(
            cap("\"\"\"A macro.\"\"\""),
            Some("comment.documentation"),
            "{all:?}"
        );
        let s = symbols(src);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].starts_with("shared"), "{s:?}");
    }
}
