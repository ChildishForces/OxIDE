//! Web components (D-402): Svelte, Vue and Astro.
//! Each is HTML with its own blocks and expressions, so each grammar's
//! query is its own patterns, then the markup's (`markup.scm`, HTML's
//! colours). Scripts and expressions are TypeScript (a superset of
//! JavaScript) and styles SCSS (a superset of CSS), as injections, so the
//! languages' own colours show inside them. Elements fold; `<!-- -->`
//! comments; IntelliJ's icons.
//!
//! - **Svelte:** tree-sitter-svelte-ng; its server, `svelteserver
//!   --stdio` (`svelte-language-server`, else through npx).
//! - **Vue** and **Astro:** their parsers vendored (`grammar/`, built by
//!   `build.rs`, D-400): neither has a crate that builds against our
//!   tree-sitter. Their servers (D-408), Vue's 2 in its standalone mode
//!   and Astro's, run on the **project's own TypeScript** (its
//!   `node_modules/typescript/lib`, found from the server's root up), as
//!   The maintainer chose: never another one. Without one, or with TypeScript 7
//!   (which has no `lib/typescript.js` for them to load), the server
//!   doesn't start and a notification says what's needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const MARKUP: &str = include_str!("../queries/markup.scm");
const VUE: &str = include_str!("../queries/vue.scm");
const VUE_INJECTIONS: &str = include_str!("../queries/vue_injections.scm");
const SVELTE: &str = include_str!("../queries/svelte.scm");
const SVELTE_INJECTIONS: &str = include_str!("../queries/svelte_injections.scm");
const ASTRO: &str = include_str!("../queries/astro.scm");
const ASTRO_INJECTIONS: &str = include_str!("../queries/astro_injections.scm");

unsafe extern "C" {
    fn tree_sitter_vue() -> *const ();
    fn tree_sitter_astro() -> *const ();
}

// SAFETY: the generated parsers' entry points, returning their static
// `TSLanguage`s, as every grammar crate wraps them.
const VUE_LANGUAGE: tree_sitter_language::LanguageFn =
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_vue) };
const ASTRO_LANGUAGE: tree_sitter_language::LanguageFn =
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_astro) };

/// A Vue or Astro file's server root: the nearest folder with a
/// `package.json` (a workspace's package), else the repository's.
fn package_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join("package.json").is_file())
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

/// The project's TypeScript library folder, for Volar's `tsdk` (D-408):
/// the nearest `node_modules/typescript` at or above `root` with
/// `lib/typescript.js` (TypeScript 6 and before). None, or only a
/// TypeScript 7: why the server can't start.
fn project_tsdk(root: &Path, server: &str) -> Result<PathBuf, String> {
    let found = root
        .ancestors()
        .map(|d| d.join("node_modules/typescript"))
        .find(|t| t.join("package.json").is_file());
    match found {
        Some(t) if t.join("lib/typescript.js").is_file() => Ok(t.join("lib")),
        Some(_) => Err(format!(
            "the project's TypeScript is 7, which {server} can't load yet: add TypeScript 6 or earlier to the project for it"
        )),
        None => Err(format!(
            "{server} needs the project's own TypeScript: add it to the project (a dev dependency, `typescript`)"
        )),
    }
}

fn vue_init(root: &Path) -> Result<Option<serde_json::Value>, String> {
    let tsdk = project_tsdk(root, "Vue's language server")?;
    Ok(Some(serde_json::json!({ "typescript": { "tsdk": tsdk } })))
}

fn astro_init(root: &Path) -> Result<Option<serde_json::Value>, String> {
    let tsdk = project_tsdk(root, "Astro's language server")?;
    Ok(Some(serde_json::json!({ "typescript": { "tsdk": tsdk } })))
}

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Web;

impl Language for Web {
    fn id(&self) -> &'static str {
        "web"
    }

    fn name(&self) -> &'static str {
        "Web Components"
    }

    fn contributions(&self) -> LanguageContributions {
        let all = vec!["vue", "svelte", "astro"];
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // Emmet in templates (S23), HTML's.
            abbreviations: vec![oxide_lang_html::emmet::contribution(all.clone())],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                vec!["svelte", "vue", "astro"],
                &['"', '\'', '`'],
            )],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "Vue Component",
                    extension: "vue",
                },
                oxide_workbench::language::NewFileType {
                    title: "Svelte Component",
                    extension: "svelte",
                },
            ],
            grammars: vec![
                GrammarContribution {
                    names: vec!["svelte"],
                    extensions: vec!["svelte"],
                    make: Arc::new(svelte),
                },
                GrammarContribution {
                    names: vec!["vue"],
                    extensions: vec!["vue"],
                    make: Arc::new(vue),
                },
                GrammarContribution {
                    names: vec!["astro"],
                    extensions: vec!["astro"],
                    make: Arc::new(astro),
                },
            ],
            language_servers: vec![
                LanguageServer {
                    language_id: "svelte",
                    extensions: vec!["svelte"],
                    command: "svelteserver".into(),
                    args: vec!["--stdio"],
                    npx_package: Some("svelte-language-server"),
                    document_languages: Vec::new(),
                    home_dirs: Vec::new(),
                    program_for: None,
                    launch_for: None,
                    init_for: None,
                    install_hint: None,
                    init_options: None,
                    settings: serde_json::json!({ "svelte": { "plugin": {} } }),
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
                },
                // Vue's 2, standalone (`hybridMode: false`): 3 only works
                // beside a TypeScript server running Vue's plugin, with the
                // editor relaying between them (D-408).
                LanguageServer {
                    language_id: "vue",
                    extensions: vec!["vue"],
                    command: "vue-language-server".into(),
                    args: vec!["--stdio"],
                    npx_package: Some("@vue/language-server@2"),
                    document_languages: Vec::new(),
                    home_dirs: Vec::new(),
                    program_for: None,
                    launch_for: None,
                    init_for: Some(vue_init),
                    install_hint: None,
                    init_options: Some(serde_json::json!({ "vue": { "hybridMode": false } })),
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    watch_files: oxide_workbench::language::FileWatch::Own,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: package_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    companion: None,
                    settings_for: None,
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
                LanguageServer {
                    language_id: "astro",
                    extensions: vec!["astro"],
                    command: "astro-ls".into(),
                    args: vec!["--stdio"],
                    npx_package: Some("@astrojs/language-server"),
                    document_languages: Vec::new(),
                    home_dirs: Vec::new(),
                    program_for: None,
                    launch_for: None,
                    init_for: Some(astro_init),
                    install_hint: None,
                    init_options: None,
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    watch_files: oxide_workbench::language::FileWatch::Own,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: package_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    companion: None,
                    settings_for: None,
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
            ],
            comments: vec![CommentContribution {
                extensions: all,
                line: None,
                block: Some(("<!--", "-->")),
                line_wrap: None,
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: vec!["vue"],
                    icon: icon(include_bytes!("../icons/vue.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["svelte"],
                    icon: icon(include_bytes!("../icons/svelte.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["astro"],
                    icon: icon(include_bytes!("../icons/astro.svg")),
                },
            ],
            ..Default::default()
        }
    }
}

const FOLDS: &[&str] = &["element", "script_element", "style_element", "comment"];

fn svelte() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Svelte",
        tree_sitter_svelte_ng::LANGUAGE.into(),
        &format!("{SVELTE}\n{MARKUP}"),
    )?
    .with_folds(FOLDS, &[])
    .with_scopes(&[
        "if_statement",
        "each_statement",
        "await_statement",
        "key_statement",
    ])
    .with_injections(SVELTE_INJECTIONS)
}

fn vue() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Vue", VUE_LANGUAGE.into(), &format!("{VUE}\n{MARKUP}"))?
        .with_folds(FOLDS, &[])
        .with_scopes(&["template_element"])
        .with_injections(VUE_INJECTIONS)
}

fn astro() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Astro",
        ASTRO_LANGUAGE.into(),
        &format!("{ASTRO}\n{MARKUP}"),
    )?
    .with_folds(
        &["element", "script_element", "style_element", "frontmatter"],
        &[],
    )
    .with_injections(ASTRO_INJECTIONS)
}

#[cfg(test)]
mod tests {
    use oxide_syntax::tree_sitter::Parser;

    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in Web.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    fn parses(language: oxide_syntax::tree_sitter::Language, text: &str) {
        let mut p = Parser::new();
        p.set_language(&language).unwrap();
        let t = p.parse(text, None).unwrap();
        assert!(!t.root_node().has_error(), "{}", t.root_node().to_sexp());
    }

    /// The project's TypeScript only (D-408): 6 and before by its
    /// `lib/typescript.js`; 7 or none say why.
    #[test]
    fn servers_use_the_projects_typescript() {
        let root = std::env::temp_dir().join(format!(
            "oxide-web-tsdk-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let none = project_tsdk(&app, "Vue's language server").unwrap_err();
        assert!(
            none.contains("needs the project's own TypeScript"),
            "{none}"
        );
        let ts = root.join("node_modules/typescript");
        std::fs::create_dir_all(ts.join("lib")).unwrap();
        std::fs::write(ts.join("package.json"), "{}").unwrap();
        let seven = project_tsdk(&app, "Vue's language server").unwrap_err();
        assert!(seven.contains("TypeScript is 7"), "{seven}");
        std::fs::write(ts.join("lib/typescript.js"), "").unwrap();
        assert_eq!(project_tsdk(&app, "x").unwrap(), ts.join("lib"));
        let init = vue_init(&app).unwrap().unwrap();
        assert_eq!(
            init["typescript"]["tsdk"],
            serde_json::json!(ts.join("lib"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The vendored parsers read real components.
    #[test]
    fn components_parse() {
        parses(
            VUE_LANGUAGE.into(),
            "<template>\n  <p v-if=\"ok\" :title=\"t\" @click=\"go(1)\">{{ msg }}</p>\n</template>\n<script setup lang=\"ts\">\nconst msg = 'hi'\n</script>\n<style scoped>\np { color: red; }\n</style>\n",
        );
        parses(
            ASTRO_LANGUAGE.into(),
            "---\nconst title = 'Hi';\n---\n<h1 class={title}>{title}</h1>\n<style>\nh1 { color: red; }\n</style>\n",
        );
        parses(
            tree_sitter_svelte_ng::LANGUAGE.into(),
            "<script lang=\"ts\">\n  let count = 0;\n</script>\n{#if count > 1}\n  <p>{count}</p>\n{:else}\n  <button on:click={() => count++}>+</button>\n{/if}\n",
        );
    }
}
