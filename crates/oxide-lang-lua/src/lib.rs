//! Lua (D-424): tree-sitter-lua with a curated
//! query in IntelliJ's colours (LuaLS's `---` annotations as doc
//! comments; `ffi.cdef` strings as C), functions folding and as symbols
//! (`M.name`, `obj:name`), `--` and `--[[ ]]` comments, our own icon,
//! scripts by their `#!` line (`lua`, `luajit`), `.rockspec` and
//! `.luacheckrc` as Lua, and LuaLS (`lua-language-server`) as the language
//! server when installed (it isn't on npm: a notification says how to get
//! it), rooted at the nearest `.luarc.json`, else the repository.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["lua", "rockspec"];

/// A Lua file's workspace: the folder of the nearest LuaLS configuration
/// (`.luarc.json`, `.luarc.jsonc`), else the repository's.
fn lua_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join(".luarc.json").is_file() || d.join(".luarc.jsonc").is_file())
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

pub struct Lua;

impl Language for Lua {
    fn id(&self) -> &'static str {
        "lua"
    }

    fn name(&self) -> &'static str {
        "Lua"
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
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Lua File",
                extension: "lua",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["lua", "luajit"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "lua",
                names: vec![".luacheckrc"],
                interpreters: vec!["lua", "luajit", "lua5.1", "lua5.4"],
            }],
            language_servers: vec![LanguageServer {
                language_id: "lua",
                extensions: EXTENSIONS.to_vec(),
                command: "lua-language-server".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or brew install lua-language-server (or download it from github.com/LuaLS/lua-language-server/releases and put it on your PATH)",
                ),
                init_options: None,
                settings: serde_json::json!({ "Lua": { "telemetry": { "enable": false } } }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: lua_root,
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
                line: Some("--"),
                block: Some(("--[[", "]]")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![".luacheckrc"],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/lua.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            components: vec![oxide_workbench::components::Component {
                id: "lua-language-server",
                name: "lua-language-server",
                description: "Lua's language server",
                language: "Lua",
                command: "lua-language-server",
                source: oxide_workbench::components::Source::GitHub {
                    repo: "LuaLS/lua-language-server",
                    assets: vec![
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "aarch64",
                            name: "lua-language-server-{version}-darwin-arm64.tar.gz",
                            bin: "bin/lua-language-server",
                        },
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "x86_64",
                            name: "lua-language-server-{version}-darwin-x64.tar.gz",
                            bin: "bin/lua-language-server",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "x86_64",
                            name: "lua-language-server-{version}-linux-x64.tar.gz",
                            bin: "bin/lua-language-server",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "aarch64",
                            name: "lua-language-server-{version}-linux-arm64.tar.gz",
                            bin: "bin/lua-language-server",
                        },
                        oxide_workbench::components::Asset {
                            os: "windows",
                            arch: "x86_64",
                            name: "lua-language-server-{version}-win32-x64.zip",
                            bin: "bin/lua-language-server.exe",
                        },
                    ],
                },
                home: "https://github.com/LuaLS/lua-language-server",
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Lua", tree_sitter_lua::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["function_declaration", "function_definition"])
        .with_folds(
            &[
                "if_statement",
                "for_statement",
                "while_statement",
                "repeat_statement",
                "do_statement",
                "table_constructor",
            ],
            &["comment"],
        )
        .with_symbols(&[("function_declaration", "()")])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Lua.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Functions, module functions and methods are symbols.
    #[test]
    fn functions_are_symbols() {
        let text = "local M = {}\n\nfunction M.greet(name)\n  return name\nend\n\nfunction M:hello()\nend\n\nlocal function helper()\nend\n\nreturn M\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error());
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top.len(), 3, "{top:?}");
        assert!(top[2].starts_with("helper"), "{top:?}");
    }

    fn spans(src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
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

    /// What the curated query colours (first-match).
    #[test]
    fn highlights() {
        let src = "--- Greets.\n-- plain\nlocal MAX <const> = 3\nfunction M:greet(name)\n  print(self.name, nil)\n  return obj:say(name)\nend\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("--- Greets."), Some("comment.documentation"), "{all:?}");
        assert_eq!(cap("-- plain"), Some("comment"), "{all:?}");
        assert_eq!(cap("local"), Some("keyword"), "{all:?}");
        assert_eq!(cap("const"), Some("annotation"), "{all:?}");
        assert_eq!(cap("MAX"), Some("constant"), "{all:?}");
        assert_eq!(cap("greet"), Some("function"), "{all:?}");
        assert_eq!(cap("print"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("self"), Some("keyword"), "{all:?}");
        assert_eq!(cap("nil"), Some("keyword"), "{all:?}");
        assert_eq!(cap("say"), Some("function.method"), "{all:?}");
        assert_eq!(cap("name"), Some("variable.parameter"), "{all:?}");
    }
}
