//! Ruby (D-529): tree-sitter-ruby with a curated
//! query in RubyMine's colours, classes, modules and methods as symbols and
//! sticky headers, blocks folding, `#` and `=begin`/`=end` comments, our own
//! icon, Ruby's named files (`Gemfile`, `Rakefile`, `*.gemspec`…) and
//! scripts by their `#!` line, and ruby-lsp (Shopify's) as the language
//! server where it's installed, rooted at the nearest `Gemfile`, else the
//! repository.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// Regex literals as regular expressions (D-531).
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["rb", "rake", "gemspec", "ru", "rbw", "jbuilder", "podspec"];
/// Files that are Ruby by name.
const NAMES: &[&str] = &[
    "Gemfile",
    "Rakefile",
    "Guardfile",
    "Podfile",
    "Fastfile",
    "Appfile",
    "Brewfile",
    "Vagrantfile",
    "Capfile",
    "Dangerfile",
    "Steepfile",
    ".irbrc",
    ".pryrc",
    ".simplecov",
];

/// A Ruby file's project: the nearest folder with a `Gemfile` (ruby-lsp
/// loads its bundle), else the repository's.
fn ruby_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join("Gemfile").is_file())
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

/// ruby-lsp's semantic tokens: variables and parameters keep the grammar's
/// colours (it marks `self` a variable, which RubyMine shows as a keyword);
/// the rest as usual.
fn ruby_semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    match ty {
        "variable" | "parameter" => None,
        _ => standard_semantic_capture(ty, modifiers),
    }
}

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/ruby.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Ruby;

impl Language for Ruby {
    fn id(&self) -> &'static str {
        "ruby"
    }

    fn name(&self) -> &'static str {
        "Ruby"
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
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Ruby File",
                extension: "rb",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["ruby", "rb"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "rb",
                names: NAMES.to_vec(),
                interpreters: vec!["ruby", "jruby", "truffleruby"],
            }],
            language_servers: vec![LanguageServer {
                language_id: "ruby",
                extensions: EXTENSIONS.to_vec(),
                command: "ruby-lsp".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                // Version managers' shims, where gems' programs are.
                home_dirs: vec![".rbenv/shims", ".asdf/shims", ".local/share/mise/shims"],
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or gem install ruby-lsp",
                ),
                init_options: None,
                settings: serde_json::json!({}),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: ruby_root,
                semantic_capture: ruby_semantic_capture,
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
                block: Some(("=begin", "=end")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: NAMES.to_vec(),
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            // Ruby's bundle (D-575): a current Ruby (macOS's own is 2.6,
            // too old for ruby-lsp), then the server, its gem installed
            // with that Ruby into OxIDE's folder.
            components: vec![
                oxide_workbench::components::Component {
                    id: "ruby",
                    name: "Ruby",
                    description: "Ruby 3, which ruby-lsp needs",
                    language: "Ruby",
                    command: "ruby",
                    source: oxide_workbench::components::Source::Package {
                        brew: Some("ruby"),
                        winget: Some("RubyInstallerTeam.RubyWithDevKit.3.4"),
                        apt: Some("ruby-full"),
                    },
                    home: "https://www.ruby-lang.org/en/downloads/",
                    kind: oxide_workbench::components::Kind::Runtime,
                    provides: vec!["gem", "bundle"],
                    // Homebrew's is keg-only (not on PATH).
                    search: vec![
                        "/opt/homebrew/opt/ruby/bin",
                        "/usr/local/opt/ruby/bin",
                        "C:\\Ruby34-x64\\bin",
                    ],
                    not_in: if cfg!(target_os = "macos") {
                        vec!["/usr/bin"]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "ruby-lsp",
                    name: "ruby-lsp",
                    description: "Ruby's language server",
                    language: "Ruby",
                    command: "ruby-lsp",
                    source: oxide_workbench::components::Source::Command {
                        program: "gem",
                        args: vec!["install", "ruby-lsp", "--bindir", "{bin}"],
                        env: Vec::new(),
                    },
                    home: "https://github.com/Shopify/ruby-lsp",
                    requires: vec!["ruby"],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Ruby", tree_sitter_ruby::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&[
            "class",
            "module",
            "method",
            "singleton_method",
            "singleton_class",
        ])
        .with_folds(
            &[
                "class",
                "module",
                "method",
                "singleton_method",
                "singleton_class",
                "if",
                "unless",
                "while",
                "until",
                "for",
                "case",
                "case_match",
                "begin",
                "do_block",
                "block",
                "hash",
                "array",
                "heredoc_body",
            ],
            &["comment"],
        )
        .with_symbols(&[
            ("class", ""),
            ("module", ""),
            ("method", "()"),
            ("singleton_method", "()"),
        ])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Ruby.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Classes and modules nest their methods.
    #[test]
    fn classes_modules_and_methods_are_symbols() {
        let text = "module Shop\n  class Cart < Base\n    def add(item)\n      @items << item\n    end\n\n    def self.empty\n    end\n  end\nend\n\ndef helper\nend\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error());
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top.len(), 2, "{top:?}");
        assert!(
            top[0].starts_with("module Shop") || top[0].contains("Shop"),
            "{top:?}"
        );
        assert!(
            top[1].starts_with("helper") || top[1].contains("helper"),
            "{top:?}"
        );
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
        let src = "# A cart.\nrequire \"json\"\nclass Cart < Base\n  attr_reader :items\n  MAX = 10\n  def add(item, qty: 1)\n    @items.push(item)\n    puts \"#{qty} added\"\n    return nil if item.nil?\n  end\nend\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("# A cart."), Some("comment"), "{all:?}");
        assert_eq!(cap("require"), Some("keyword"), "{all:?}");
        assert_eq!(cap("attr_reader"), Some("keyword"), "{all:?}");
        assert_eq!(cap("Cart"), Some("type"), "{all:?}");
        assert_eq!(cap("Base"), Some("type"), "{all:?}");
        assert_eq!(cap(":items"), Some("string.special.symbol"), "{all:?}");
        assert_eq!(cap("MAX"), Some("constant"), "{all:?}");
        assert_eq!(cap("add"), Some("function"), "{all:?}");
        assert_eq!(cap("item"), Some("variable.parameter"), "{all:?}");
        assert_eq!(cap("@items"), Some("property"), "{all:?}");
        assert_eq!(cap("push"), Some("function.method"), "{all:?}");
        assert_eq!(cap("puts"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("#{"), Some("punctuation.special"), "{all:?}");
        assert_eq!(cap("nil"), Some("keyword"), "{all:?}");
        assert_eq!(cap("10"), Some("number"), "{all:?}");
    }
}
