//! Web components (D-402, PLAN.md §2.16 group 3): Svelte, Vue and Astro.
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
//!   tree-sitter. Their servers need TypeScript's SDK path configured: a
//!   later addition.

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
            language_servers: vec![LanguageServer {
                language_id: "svelte",
                extensions: vec!["svelte"],
                command: "svelteserver".into(),
                args: vec!["--stdio"],
                npx_package: Some("svelte-language-server"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_options: None,
                settings: serde_json::json!({ "svelte": { "plugin": {} } }),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
            }],
            comments: vec![CommentContribution {
                extensions: all,
                line: None,
                block: Some(("<!--", "-->")),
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
