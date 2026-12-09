//! Nix (D-424): tree-sitter-nix with a curated
//! query in IntelliJ's colours; a derivation's phases and hooks, and
//! `writeShellScript`'s and `runCommand`'s strings, as Bash; attribute
//! sets, `let`s and lists fold, and multi-line bindings are sticky
//! headers; `#` and `/* */` comments; our own icon. The language server is
//! nil, else nixd (either, when installed: neither is on npm, and a
//! notification says how to get one), found on PATH or in Nix's profiles
//! (an app started from the Finder doesn't have them on its PATH).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["nix"];

/// Where Nix installs programs: the user's profile, the system's (NixOS,
/// nix-darwin) and the default profile.
fn nix_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".nix-profile/bin"));
    }
    if let Some(user) = std::env::var_os("USER") {
        dirs.push(Path::new("/etc/profiles/per-user").join(user).join("bin"));
    }
    dirs.push("/run/current-system/sw/bin".into());
    dirs.push("/nix/var/nix/profiles/default/bin".into());
    dirs
}

/// nil, else nixd: on PATH, else in Nix's profiles. `None` keeps `nil`
/// (and its install hint).
fn server(command: &str, _root: &Path) -> Option<String> {
    use oxide_workbench::agents::{find_program, find_program_in};
    let dirs = nix_dirs();
    let found = |name: &str| find_program(name).or_else(|| find_program_in(&dirs, name));
    if find_program(command).is_some() {
        return None;
    }
    found(command)
        .or_else(|| found("nixd"))
        .map(|p| p.to_string_lossy().into_owned())
}

pub struct Nix;

impl Language for Nix {
    fn id(&self) -> &'static str {
        "nix"
    }

    fn name(&self) -> &'static str {
        "Nix"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Nix File",
                extension: "nix",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["nix"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "nix",
                extensions: EXTENSIONS.to_vec(),
                command: "nil".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: Some(server),
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or nix profile install nixpkgs#nil (or nixpkgs#nixd), then reopen the file",
                ),
                init_options: None,
                settings: serde_json::Value::Null,
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: nix_root,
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
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec!["flake.lock"],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/nix.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            // Nix's bundle (D-575): Nix itself needs an administrator, so
            // it's installed by hand; nil then with Nix.
            components: vec![
                oxide_workbench::components::Component {
                    id: "nix",
                    name: "Nix",
                    description: "The Nix package manager, which installs nil",
                    language: "Nix",
                    command: "nix",
                    source: oxide_workbench::components::Source::Manual {
                        url: "https://nixos.org/download/",
                    },
                    home: "https://nixos.org/download/",
                    kind: oxide_workbench::components::Kind::Runtime,
                    search: vec!["/nix/var/nix/profiles/default/bin", "~/.nix-profile/bin"],
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "nil",
                    name: "nil",
                    description: "Nix's language server",
                    language: "Nix",
                    command: "nil",
                    source: oxide_workbench::components::Source::Command {
                        program: "nix",
                        args: vec!["profile", "install", "nixpkgs#nil"],
                        env: Vec::new(),
                    },
                    home: "https://github.com/oxalica/nil",
                    requires: vec!["nix"],
                    search: vec!["~/.nix-profile/bin"],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
}

/// A Nix file's workspace: the nearest flake, else the repository.
fn nix_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join("flake.nix").is_file())
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Nix", tree_sitter_nix::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["binding"])
        .with_folds(
            &[
                "attrset_expression",
                "rec_attrset_expression",
                "let_expression",
                "list_expression",
                "indented_string_expression",
                "formals",
            ],
            &["comment"],
        )
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Nix.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// What the curated query colours (first-match), each word's first
    /// place.
    #[test]
    fn highlights() {
        let src = r#"# A package.
{ pkgs, lib ? null, ... }:
let
  version = "1.0";
in pkgs.stdenv.mkDerivation rec {
  pname = "hello";
  src = ./src;
  doCheck = true;
  buildInputs = with pkgs; [ zlib ];
  meta.homepage = https://example.com;
  name = "${pname}-${version}";
  value = builtins.toJSON (import ./x.nix);
}
"#;
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error());
        let rows = rope.len_lines();
        let mut all = Vec::new();
        for (row, spans) in doc.highlight_lines(&rope, 0..rows).iter().enumerate() {
            let line = rope.line(row).to_string();
            for s in spans {
                all.push((
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                ));
            }
        }
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("# A package."), Some("comment"), "{all:?}");
        assert_eq!(cap("pkgs"), Some("variable.parameter"), "{all:?}");
        assert_eq!(cap("null"), Some("keyword"), "{all:?}");
        assert_eq!(cap("..."), Some("keyword"), "{all:?}");
        assert_eq!(cap("let"), Some("keyword"), "{all:?}");
        assert_eq!(cap("version"), Some("property"), "{all:?}");
        assert_eq!(cap("mkDerivation"), Some("function"), "{all:?}");
        assert_eq!(cap("true"), Some("keyword"), "{all:?}");
        assert_eq!(cap("${"), Some("punctuation.special"), "{all:?}");
        assert_eq!(cap("builtins"), Some("variable.builtin"), "{all:?}");
        assert_eq!(cap("import"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("https://example.com"), Some("string"), "{all:?}");
    }
}
