//! Configuration files (D-398): the formats nearly
//! every repository has, each with a curated highlight query, comments,
//! sections folding and as symbols where they have them, and IntelliJ's
//! icons. No tooling, so no profile and no server.
//!
//! - **INI** (tree-sitter-ini): `.ini`, `.cfg`, systemd units and desktop
//!   entries, and tools' INI files by name (`.npmrc`, `.pylintrc`…); git's
//!   config (`.gitconfig`, `.gitmodules`) is INI with `#` comments.
//! - **Properties** (tree-sitter-properties): `.properties`, and `.env`
//!   files (`.env`, `.env.local`…), which are `KEY=value` lines.
//! - **EditorConfig** (tree-sitter-editorconfig): `.editorconfig`.
//! - **Ignore files** (tree-sitter-gitignore): `.gitignore` and the
//!   others written the same way (`.dockerignore`, `.npmignore`…).
//! - **`.gitattributes`** (tree-sitter-gitattributes, vendored in
//!   `grammar/` and built by `build.rs`, D-400): patterns and their
//!   attributes, git's own (text, eol, diff…) as keywords.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

const INI: &str = include_str!("../queries/ini.scm");
const PROPERTIES: &str = include_str!("../queries/properties.scm");
const EDITORCONFIG: &str = include_str!("../queries/editorconfig.scm");
const IGNORE: &str = include_str!("../queries/ignore.scm");
const GITATTRIBUTES: &str = include_str!("../queries/gitattributes.scm");

unsafe extern "C" {
    fn tree_sitter_gitattributes() -> *const ();
}

/// The vendored `.gitattributes` parser (D-400).
const GITATTRIBUTES_LANGUAGE: tree_sitter_language::LanguageFn =
    // SAFETY: the generated parser's entry point, returning its static
    // `TSLanguage`, as every grammar crate wraps it.
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_gitattributes) };

/// INI files by extension (`;` comments).
const INI_EXTENSIONS: &[&str] = &[
    "ini", "cfg", "service", "socket", "timer", "mount", "path", "desktop",
];
/// Git's config format (`#` comments): treated as `gitconfig`.
const GIT_CONFIG: &[&str] = &[".gitconfig", ".gitmodules", "gitconfig", ".git-credentials"];
/// INI files by name.
const INI_FILES: &[&str] = &[
    ".npmrc",
    ".pypirc",
    ".pylintrc",
    "pylintrc",
    ".coveragerc",
    ".flake8",
    ".hgrc",
    "hgrc",
    ".bumpversion.cfg",
];
/// `.env` files: properties, treated as `env`.
const ENV_FILES: &[&str] = &[".env", ".env.*", "*.env"];
/// Written as `.gitignore` is: treated as `gitignore`.
const IGNORE_FILES: &[&str] = &[
    ".gitignore",
    ".loreignore",
    ".dockerignore",
    ".npmignore",
    ".prettierignore",
    ".eslintignore",
    ".stylelintignore",
    ".vscodeignore",
    ".helmignore",
    ".gcloudignore",
    ".slugignore",
    ".cfignore",
    ".ignore",
    ".rgignore",
    ".fdignore",
];

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Config;

impl Language for Config {
    fn id(&self) -> &'static str {
        "config"
    }

    fn name(&self) -> &'static str {
        "Configuration Files"
    }

    fn contributions(&self) -> LanguageContributions {
        let mut ini_exts = INI_EXTENSIONS.to_vec();
        ini_exts.push("gitconfig");
        let ft = |extension, names: &[&'static str]| FileTypeContribution {
            extension,
            names: names.to_vec(),
            interpreters: Vec::new(),
        };
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // D-583: quotes in properties and `.env`; ignore files' patterns as typed.
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(
                    vec!["properties", "env"],
                    &['"', '\''],
                ),
                oxide_workbench::language::PairsContribution::none(vec![
                    "gitignore",
                    "gitattributes",
                ]),
            ],
            new_files: Vec::new(),
            grammars: vec![
                GrammarContribution {
                    names: vec!["ini", "gitconfig", "dosini"],
                    extensions: ini_exts,
                    make: Arc::new(ini),
                },
                GrammarContribution {
                    names: vec!["properties", "dotenv", "env"],
                    extensions: vec!["properties", "env"],
                    make: Arc::new(properties),
                },
                GrammarContribution {
                    names: vec!["editorconfig"],
                    extensions: vec!["editorconfig"],
                    make: Arc::new(editorconfig),
                },
                GrammarContribution {
                    names: vec!["gitignore", "ignore"],
                    extensions: vec!["gitignore"],
                    make: Arc::new(ignore),
                },
                GrammarContribution {
                    names: vec!["gitattributes"],
                    extensions: vec!["gitattributes"],
                    make: Arc::new(gitattributes),
                },
            ],
            file_types: vec![
                ft("gitconfig", GIT_CONFIG),
                ft("ini", INI_FILES),
                ft("env", ENV_FILES),
                ft("gitignore", IGNORE_FILES),
                ft("editorconfig", &[".editorconfig"]),
                ft("gitattributes", &[".gitattributes"]),
            ],
            comments: vec![
                CommentContribution {
                    extensions: INI_EXTENSIONS.to_vec(),
                    line: Some(";"),
                    block: None,
                    line_wrap: None,
                },
                CommentContribution {
                    extensions: vec![
                        "gitconfig",
                        "properties",
                        "env",
                        "editorconfig",
                        "gitignore",
                        "gitattributes",
                    ],
                    line: Some("#"),
                    block: None,
                    line_wrap: None,
                },
            ],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: {
                        let mut v = INI_EXTENSIONS.to_vec();
                        v.extend(["gitconfig", "editorconfig", "gitattributes"]);
                        v
                    },
                    icon: icon(include_bytes!("../icons/config.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["properties"],
                    icon: icon(include_bytes!("../icons/properties.svg")),
                },
                // OpenIDEA's `.env` icon (D-1128).
                FileIcon {
                    names: vec![],
                    extensions: vec!["env"],
                    icon: icon(include_bytes!("../icons/dotenv.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["gitignore"],
                    icon: icon(include_bytes!("../icons/ignored.svg")),
                },
            ],
            ..Default::default()
        }
    }
}

fn ini() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("INI", tree_sitter_ini::LANGUAGE.into(), INI)?
            .with_scopes(&["section"])
            .with_folds(&[], &["comment"])
            .with_symbols(&[("section", "")]),
    )
}

fn properties() -> Result<oxide_syntax::Grammar, String> {
    Ok(oxide_syntax::Grammar::new(
        "Properties",
        tree_sitter_properties::LANGUAGE.into(),
        PROPERTIES,
    )?
    .with_folds(&[], &["comment"]))
}

fn editorconfig() -> Result<oxide_syntax::Grammar, String> {
    Ok(oxide_syntax::Grammar::new(
        "EditorConfig",
        konomanoasa_tree_sitter_editorconfig::LANGUAGE.into(),
        EDITORCONFIG,
    )?
    .with_scopes(&["section"])
    .with_symbols(&[("section", "")]))
}

fn ignore() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Ignore",
        konomanoasa_tree_sitter_gitignore::LANGUAGE.into(),
        IGNORE,
    )
}

fn gitattributes() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Git Attributes",
        GITATTRIBUTES_LANGUAGE.into(),
        GITATTRIBUTES,
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in Config.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Files by name: an ignore file, `.env.local`, git's config.
    #[test]
    fn files_by_name() {
        oxide_workbench::language::register_file_types(Config.contributions().file_types);
        let ext = |p: &str| oxide_workbench::language::file_ext(Path::new(p));
        assert_eq!(ext("/p/.dockerignore").as_deref(), Some("gitignore"));
        assert_eq!(ext("/p/.env.local").as_deref(), Some("env"));
        assert_eq!(ext("/p/.gitmodules").as_deref(), Some("gitconfig"));
        assert_eq!(ext("/p/setup.cfg").as_deref(), Some("cfg"));
        assert_eq!(ext("/p/.gitattributes").as_deref(), Some("gitattributes"));
    }

    /// The vendored `.gitattributes` parser reads git's own file.
    #[test]
    fn gitattributes_parse() {
        let text = "# Line endings\n* text=auto eol=lf\n*.png binary\n*.rs diff=rust -merge\n[attr]lfs filter=lfs diff=lfs\n";
        let mut p = oxide_syntax::tree_sitter::Parser::new();
        p.set_language(&GITATTRIBUTES_LANGUAGE.into()).unwrap();
        let t = p.parse(text, None).unwrap();
        assert!(!t.root_node().has_error(), "{}", t.root_node().to_sexp());
    }
}
