//! Dockerfiles and Containerfiles (D-398):
//! tree-sitter-containerfile with a curated query, `RUN` bodies and
//! heredocs as Bash (and JSON, YAML, TOML or XML in `COPY` heredocs),
//! `FROM` stages as symbols, `#` comments, IntelliJ's icon, and the
//! Docker language server (`docker-langserver --stdio`, from
//! `dockerfile-language-server-nodejs`, else through npx): completion,
//! hover and diagnostics for instructions. Its tooling (`tooling::docker`)
//! puts Docker in the Services window.

use std::sync::Arc;

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod run;
pub mod tooling;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["dockerfile", "containerfile"];

pub struct Docker;

impl Language for Docker {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::docker::DockerProfile)]
    }

    fn id(&self) -> &'static str {
        "dockerfile"
    }

    fn name(&self) -> &'static str {
        "Dockerfile"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            new_files: Vec::new(),
            grammars: vec![GrammarContribution {
                names: vec!["dockerfile", "docker", "containerfile"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "dockerfile",
                names: vec![
                    "Dockerfile",
                    "Containerfile",
                    "Dockerfile.*",
                    "Containerfile.*",
                    "dockerfile",
                ],
                interpreters: Vec::new(),
            }],
            language_servers: vec![LanguageServer {
                language_id: "dockerfile",
                extensions: EXTENSIONS.to_vec(),
                command: "docker-langserver".into(),
                args: vec!["--stdio"],
                npx_package: Some("dockerfile-language-server-nodejs"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: serde_json::json!({ "docker": { "languageserver": {} } }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            // Run configurations (D-898): Docker Compose, Dockerfile and
            // Docker Image, with ▶s in Compose files and Dockerfiles.
            config_types: vec![
                run::compose_type(),
                run::dockerfile_type(),
                run::image_type(),
            ],
            runnables: vec![
                oxide_workbench::language::RunnablesContribution {
                    language: "dockerfile",
                    extensions: EXTENSIONS.to_vec(),
                    find: Arc::new(run::dockerfile_runnables),
                },
                oxide_workbench::language::RunnablesContribution {
                    language: "compose",
                    extensions: vec!["yaml", "yml"],
                    find: Arc::new(run::compose_runnables),
                },
            ],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/docker.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Dockerfile",
        tree_sitter_containerfile::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_folds(&[], &["comment"])
    .with_symbols(&[("from_instruction", "")])
    .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Docker.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
