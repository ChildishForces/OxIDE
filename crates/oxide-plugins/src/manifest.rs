//! `plugin.toml` (ADR 0018): what a plugin is and what it contributes.
//!
//! ```toml
//! id = "zig"
//! name = "Zig"
//! version = "0.1.0"
//! oxide = ">=0.3"
//! description = "Highlighting, structure and zls for Zig."
//! authors = ["Someone"]
//! vendor = "Someone"
//! homepage = "https://example.com/zig-plugin"
//! license = "Apache-2.0"
//! icon = "icon.svg"
//! depends = ["lsp-tools"]
//!
//! [[language]]
//! id = "zig"
//! name = "Zig"
//! extensions = ["zig", "zon"]
//! grammar = "grammar/zig.wasm"
//! highlights = "queries/highlights.scm"
//! line_comment = "//"
//! scopes = ["function_declaration"]
//! symbols = [{ kind = "function_declaration", suffix = "()" }]
//!
//! [language.server]
//! command = "zls"
//! ```
//!
//! Paths are relative to the plugin's folder. Unknown keys are errors, so
//! a misspelling says so rather than doing nothing.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Unique, stable: `[a-z0-9-.]`, e.g. `zig` or `acme.lint`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// The OxIDE versions it works with, as a semver requirement
    /// (`">=0.3"`, `">=0.3, <0.5"`; IntelliJ's `since-build` and
    /// `until-build`, ADR 0025). None: any.
    #[serde(default)]
    pub oxide: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// Who publishes it (a person or a company), shown with it.
    #[serde(default)]
    pub vendor: Option<String>,
    /// Its web page (`https://…`), linked from Settings ▸ Plugins.
    #[serde(default)]
    pub homepage: Option<String>,
    /// Its license, as an SPDX expression (`MIT OR Apache-2.0`).
    #[serde(default)]
    pub license: Option<String>,
    /// An SVG in its folder, shown beside its name (IntelliJ's
    /// `pluginIcon.svg`; drawn at 32 px).
    #[serde(default)]
    pub icon: Option<String>,
    /// Plugins it needs (their ids): it doesn't load unless they do
    /// (IntelliJ's `<depends>`), and loads after them.
    #[serde(default)]
    pub depends: Vec<String>,
    /// Plugins it loads after if they're there, and can ask about from
    /// its code (`host.plugin-active`); it loads without them.
    #[serde(default)]
    pub optional_depends: Vec<String>,
    /// Its WebAssembly component (inspections and actions), if it has code.
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default, rename = "language")]
    pub languages: Vec<LanguageDef>,
    #[serde(default, rename = "inspection")]
    pub inspections: Vec<InspectionDef>,
    #[serde(default, rename = "action")]
    pub actions: Vec<ActionDef>,
    /// Annotators (D-1797046249): styles over its files' colors, from
    /// code.
    #[serde(default, rename = "annotator")]
    pub annotators: Vec<AnnotatorDef>,
    /// Its syntax color keys' defaults (D-1797046249), in dark and light
    /// themes, written as a theme's `[syntax]` values. Each key starts
    /// with the plugin's id and a dot (`rainbow-brackets.1`).
    #[serde(default)]
    pub colors: Option<ColorsDef>,
    /// Keymaps it offers (D-902): files in its folder, each a predefined
    /// keymap's TOML (`id`, `name`, `[keys]`).
    #[serde(default)]
    pub keymaps: Vec<String>,
    /// Themes it offers (S21): files in its folder, each a theme's TOML,
    /// as a user's themes are (it may extend a built-in).
    #[serde(default)]
    pub themes: Vec<String>,
    /// Language packs it offers (S21): files in its folder, each a
    /// catalogue of the UI's text in a language (`oxide_ui::i18n`).
    #[serde(default)]
    pub translations: Vec<String>,
}

impl LanguageDef {
    /// The extensions its files go by: its own, or, with none (a language
    /// of names or `#!` lines only), its id, which its file types give the
    /// files they own (D-396), as Docker's `dockerfile` does.
    pub fn file_extensions(&self) -> Vec<String> {
        if self.extensions.is_empty() {
            vec![self.id.clone()]
        } else {
            self.extensions.clone()
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LanguageDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    /// File names it owns, besides extensions (`build.zig.zon`); one `*`
    /// matches any run of characters (`Zigfile.*`). Each is a file of the
    /// language everywhere, as if it had its first extension (D-396).
    #[serde(default)]
    pub file_names: Vec<String>,
    /// For a file with no extension: the programs whose `#!` line makes it
    /// one of the language's (`zig` for `#!/usr/bin/env zig`).
    #[serde(default)]
    pub interpreters: Vec<String>,
    /// The grammar's WASM module, from `tree-sitter build --wasm`.
    pub grammar: String,
    /// Its tree-sitter name (`tree_sitter_<name>` in the module); default:
    /// the language's id.
    #[serde(default)]
    pub grammar_name: Option<String>,
    /// Names it answers to in injections and Markdown code blocks;
    /// default: its id and extensions.
    #[serde(default)]
    pub injection_names: Vec<String>,
    pub highlights: String,
    #[serde(default)]
    pub injections: Option<String>,
    /// How its queries are written: `tree-sitter` (default: the first
    /// pattern that captures a node wins) or `neovim` (the last wins, and
    /// `#lua-match?` is understood), as most published queries are.
    #[serde(default)]
    pub query_style: Option<String>,
    /// Node kinds that open a block: sticky headers and folding.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Node kinds that fold on their own (a block comment), and kinds
    /// whose runs on consecutive lines fold together (line comments,
    /// imports).
    #[serde(default)]
    pub folds: Vec<String>,
    #[serde(default)]
    pub fold_runs: Vec<String>,
    /// Node kinds that are symbols (breadcrumbs, Structure).
    #[serde(default)]
    pub symbols: Vec<SymbolDef>,
    #[serde(default)]
    pub line_comment: Option<String>,
    #[serde(default)]
    pub block_comment: Option<[String; 2]>,
    /// Line prefixes of doc comments (`///`), rendered in place.
    #[serde(default)]
    pub doc_comments: Vec<String>,
    /// An SVG for its files in the Project view and tabs.
    #[serde(default)]
    pub icon: Option<String>,
    /// What implements and overrides what, for the gutter's markers
    /// (D-501): a `hierarchy.scm` query and how its server is asked.
    #[serde(default)]
    pub hierarchy: Option<HierarchyDef>,
    /// OxIDE's own ⌥Enter intentions, Surround With and Unwrap (D-513).
    #[serde(default)]
    pub intentions: Option<IntentionsDef>,
    #[serde(default)]
    pub server: Option<ServerDef>,
}

/// `[language.hierarchy]` (D-501): the query (captures as
/// `oxide_workbench::hierarchy_query` documents) and, optionally, how the
/// other ends are found.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HierarchyDef {
    pub query: String,
    /// `supers` (default: the supertypes' definitions, then a member by
    /// name), `declaration` or `implementation`.
    #[serde(default)]
    pub up: Option<HierarchyUp>,
    /// `implementation` (default) or `references`.
    #[serde(default)]
    pub down: Option<HierarchyDown>,
}

/// `[language.intentions]` (D-513): the query (captures as
/// `oxide_workbench::intentions_query` documents) and how the language
/// writes code, by default as C does.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IntentionsDef {
    pub query: String,
    /// Logical not as written before an operand (default `!`).
    #[serde(default)]
    pub not: Option<String>,
    /// The operators that are logical and / or (default `&&` / `||`); the
    /// first of each is written.
    #[serde(default)]
    pub and: Option<Vec<String>>,
    #[serde(default)]
    pub or: Option<Vec<String>>,
    /// Comparisons and their negations, and their operands-swapped forms
    /// (default C's).
    #[serde(default)]
    pub negated: Option<Vec<[String; 2]>>,
    #[serde(default)]
    pub flipped: Option<Vec<[String; 2]>>,
    #[serde(default, rename = "true")]
    pub true_: Option<String>,
    #[serde(default, rename = "false")]
    pub false_: Option<String>,
    /// Templates: `$c` condition, `$t`/`$e` statements, `$i` indent, `$u`
    /// indent unit, `$x` value, `$v` target, `$a`/`$b` branches.
    #[serde(default)]
    pub if_else: Option<String>,
    #[serde(default, rename = "return")]
    pub return_stmt: Option<String>,
    #[serde(default)]
    pub assign: Option<String>,
    /// A conditional expression; none if the language has none.
    #[serde(default)]
    pub ternary: Option<String>,
    /// Surround With's templates (`$0` for the caret).
    #[serde(default)]
    pub surround: Vec<SurroundDef>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SurroundDef {
    pub title: String,
    pub head: String,
    #[serde(default)]
    pub tail: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HierarchyUp {
    Supers,
    Declaration,
    Implementation,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HierarchyDown {
    Implementation,
    References,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SymbolDef {
    pub kind: String,
    /// After its name in labels (`()` for a function).
    #[serde(default)]
    pub suffix: String,
}

/// A language server: a program the user is asked about before it first
/// runs (ADR 0018 §6).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ServerDef {
    /// The program: a name looked up on `PATH` (and the usual install
    /// folders), or an absolute path.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Its settings (`workspace/configuration` and
    /// `didChangeConfiguration`).
    #[serde(default)]
    pub settings: Option<toml::Table>,
    /// `initializationOptions`, if other than its settings.
    #[serde(default)]
    pub init_options: Option<toml::Table>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InspectionDef {
    /// Passed to the component's `inspect`; its id in inspection
    /// profiles and `noinspection` comments is `plugin.<plugin id>.<id>`.
    pub id: String,
    /// Shown with its problems, and in Settings ▸ Editor ▸ Inspections.
    pub name: String,
    /// What it finds, for Settings' description pane.
    #[serde(default)]
    pub description: String,
    /// Its severity to start with: `error`, `warning` (default),
    /// `weak_warning` or `information` (no highlighting, fixes only). The
    /// user's profile changes it, as for any inspection.
    #[serde(default)]
    pub level: Option<String>,
    /// On to start with (default true).
    #[serde(default)]
    pub enabled: Option<bool>,
    /// ⌥⏎ offers "Fix all '…' problems in file", applying each problem's
    /// first fix (default true). Turn it off when a fix needs a choice.
    #[serde(default)]
    pub fix_all: Option<bool>,
    /// Code Cleanup applies its problems' first fixes (default false).
    /// Applying them without a choice is what `fix_all` allows, so this
    /// needs it on.
    #[serde(default)]
    pub cleanup: Option<bool>,
    /// The files it looks at (all, if empty).
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActionDef {
    /// Passed to the component's `run-action`; the action's id is
    /// `plugin.<plugin id>.<id>`.
    pub id: String,
    pub title: String,
    /// Keys, as the keymap writes them (`cmd+alt+s`).
    #[serde(default)]
    pub keys: Option<String>,
    /// Which menu shows it: `code` (default), `edit`, `tools` or `none`.
    #[serde(default)]
    pub menu: Option<String>,
    /// Where else it shows (1.4): `editor-popup`, `project-view-popup`,
    /// `generate`, `main-toolbar` (which needs an `icon`).
    #[serde(default)]
    pub places: Vec<String>,
    /// Its icon: an SVG in the plugin's folder, 16 px.
    #[serde(default)]
    pub icon: Option<String>,
    /// Call the component's `update-action` to decide whether it's
    /// enabled and shown (default false: wherever it applies).
    #[serde(default)]
    pub update: bool,
    /// The files it applies to (all, if empty).
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// The places an action can show in besides its menu.
pub const ACTION_PLACES: [&str; 4] = [
    "editor-popup",
    "project-view-popup",
    "generate",
    "main-toolbar",
];

/// Whether `path` names an SVG file inside the plugin's folder.
fn svg_inside(path: &str) -> bool {
    // Checked as text, the same on every platform: no `\\` or `:`, which
    // Windows would read as a root, a drive or a network share.
    !(path.is_empty()
        || path.contains("..")
        || path.starts_with('/')
        || path.contains([':', '\\'])
        || !path.ends_with(".svg"))
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnnotatorDef {
    /// Passed to the component's `annotate`.
    pub id: String,
    /// Shown in its errors.
    pub name: String,
    /// The files it applies to (all, if empty).
    #[serde(default)]
    pub extensions: Vec<String>,
    /// The syntax tree's leaf kinds it's given as tokens (`(`, `{`).
    #[serde(default)]
    pub tokens: Vec<String>,
}

/// `[colors]`: `[colors.dark]` and `[colors.light]`, each key → a theme's
/// syntax value.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ColorsDef {
    #[serde(default)]
    pub dark: toml::Table,
    #[serde(default)]
    pub light: toml::Table,
}

static OXIDE_VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Set this OxIDE's version (the app's, which a release's tag sets),
/// before plugins are found. Once; later calls are ignored.
pub fn set_oxide_version(version: &str) {
    let _ = OXIDE_VERSION.set(version.to_string());
}

/// This OxIDE's version; none before [`set_oxide_version`] (no plugin
/// is refused then).
pub fn oxide_version() -> Option<&'static str> {
    OXIDE_VERSION.get().map(String::as_str)
}

impl Manifest {
    /// Why this plugin doesn't work with OxIDE `version`, if it doesn't
    /// (its `oxide` requirement). A pre-release (`0.3.0-rc.1`) counts as
    /// its release, so `>=0.3` takes the release candidates too.
    pub fn incompatible_with(&self, version: Option<&str>) -> Option<String> {
        let version = version?;
        let r = self.oxide.as_ref()?;
        let req = semver::VersionReq::parse(r).ok()?;
        let mut v = semver::Version::parse(version).ok()?;
        v.pre = semver::Prerelease::EMPTY;
        (!req.matches(&v)).then(|| format!("needs OxIDE {r}; this is {version}"))
    }

    /// Read and check a manifest's text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| e.to_string())?;
        m.check()?;
        Ok(m)
    }

    fn check(&self) -> Result<(), String> {
        let ok_id = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-._".contains(c))
        };
        if !ok_id(&self.id) {
            return Err(format!(
                "id {:?}: use lower-case letters, digits, '-', '.' and '_'",
                self.id
            ));
        }
        // Install's own folders' names, which discovery skips.
        if self.id.starts_with(crate::manage::STAGING) {
            return Err(format!(
                "id {:?}: {:?} is kept for installs",
                self.id,
                crate::manage::STAGING
            ));
        }
        if self.name.trim().is_empty() {
            return Err("name is empty".into());
        }
        if let Some(r) = &self.oxide {
            semver::VersionReq::parse(r)
                .map_err(|e| format!("oxide {r:?} isn't a version requirement: {e}"))?;
        }
        if let Some(d) = self
            .depends
            .iter()
            .chain(&self.optional_depends)
            .find(|d| !ok_id(d) || **d == self.id)
        {
            return Err(format!("depends on {d:?}: another plugin's id"));
        }
        if let Some(h) = &self.homepage
            && !(h.starts_with("https://") || h.starts_with("http://"))
        {
            return Err(format!("homepage {h:?}: an http(s) address"));
        }
        if let Some(i) = &self.icon
            && !svg_inside(i)
        {
            return Err(format!("icon {i:?}: an SVG file in the plugin's folder"));
        }
        if let Some(l) = &self.license
            && l.trim().is_empty()
        {
            return Err("license is empty".into());
        }
        if let Some(k) = self
            .keymaps
            .iter()
            .find(|k| k.is_empty() || k.contains("..") || k.starts_with('/'))
        {
            return Err(format!("keymap {k:?}: a file in the plugin's folder"));
        }
        for l in &self.languages {
            if !ok_id(&l.id) {
                return Err(format!("language id {:?} isn't valid", l.id));
            }
            if let Some(q) = &l.query_style
                && !["tree-sitter", "neovim"].contains(&q.as_str())
            {
                return Err(format!(
                    "language {}: query_style {q:?} isn't tree-sitter or neovim",
                    l.id
                ));
            }
            if l.extensions.is_empty() && l.file_names.is_empty() && l.interpreters.is_empty() {
                return Err(format!(
                    "language {}: no extensions, file names or interpreters",
                    l.id
                ));
            }
            if let Some(n) = l.file_names.iter().find(|n| {
                n.is_empty() || n.contains('/') || n.contains('\\') || n.matches('*').count() > 1
            }) {
                return Err(format!(
                    "language {}: file name {n:?} isn't a name with at most one *",
                    l.id
                ));
            }
        }
        if (!self.inspections.is_empty() || !self.actions.is_empty() || !self.annotators.is_empty())
            && self.component.is_none()
        {
            return Err("inspections, actions and annotators need a component".into());
        }
        // An inspection's and an action's id follow the plugin's as
        // `plugin.<plugin id>.<id>`. Both may have dots (as before 1.3),
        // so two plugins can make one full id: discovery refuses the
        // later one (`lib.rs`, `clashing_ids`).
        let own_id = ok_id;
        for (n, i) in self.inspections.iter().enumerate() {
            if !own_id(&i.id) {
                return Err(format!(
                    "inspection id {:?} isn't valid (lower case, digits, '-', '.' and '_')",
                    i.id
                ));
            }
            if self.inspections[..n].iter().any(|j| j.id == i.id) {
                return Err(format!("inspection id {:?} is given twice", i.id));
            }
            if i.cleanup == Some(true) && i.fix_all == Some(false) {
                return Err(format!(
                    "inspection {}: cleanup = true applies its fixes without a choice, which fix_all = false says they need",
                    i.id
                ));
            }
            if let Some(l) = &i.level
                && !["error", "warning", "weak_warning", "information"].contains(&l.as_str())
            {
                return Err(format!(
                    "inspection {}: level {l:?} isn't error, warning, weak_warning or information",
                    i.id
                ));
            }
        }
        for a in &self.annotators {
            if !ok_id(&a.id) {
                return Err(format!("annotator id {:?} isn't valid", a.id));
            }
        }
        if let Some(c) = &self.colors {
            let own = format!("{}.", self.id);
            if let Some(k) = c
                .dark
                .keys()
                .chain(c.light.keys())
                .find(|k| !k.starts_with(&own) || k.len() == own.len())
            {
                return Err(format!("color {k:?}: its name starts with \"{own}\""));
            }
        }
        for (n, a) in self.actions.iter().enumerate() {
            if !own_id(&a.id) {
                return Err(format!(
                    "action id {:?} isn't valid (lower case, digits, '-', '.' and '_')",
                    a.id
                ));
            }
            if self.actions[..n].iter().any(|b| b.id == a.id) {
                return Err(format!("action id {:?} is given twice", a.id));
            }
            if let Some(m) = &a.menu
                && !["code", "edit", "tools", "none"].contains(&m.as_str())
            {
                return Err(format!(
                    "action {}: menu {m:?} isn't code, edit, tools or none",
                    a.id
                ));
            }
            if let Some(p) = a
                .places
                .iter()
                .find(|p| !ACTION_PLACES.contains(&p.as_str()))
            {
                return Err(format!(
                    "action {}: place {p:?} isn't one of {}",
                    a.id,
                    ACTION_PLACES.join(", ")
                ));
            }
            if let Some(i) = &a.icon
                && !svg_inside(i)
            {
                return Err(format!(
                    "action {}: icon {i:?}: an SVG file in the plugin's folder",
                    a.id
                ));
            }
            if a.places.iter().any(|p| p == "main-toolbar") && a.icon.is_none() {
                return Err(format!("action {}: a toolbar button needs an icon", a.id));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_reads() {
        let m = Manifest::parse(
            r#"
id = "zig"
name = "Zig"
version = "0.1.0"

[[language]]
id = "zig"
name = "Zig"
extensions = ["zig"]
grammar = "grammar/zig.wasm"
highlights = "queries/highlights.scm"
block_comment = ["/*", "*/"]
symbols = [{ kind = "function_declaration", suffix = "()" }]

[language.server]
command = "zls"
settings = { enable_snippets = true }
"#,
        )
        .unwrap();
        let l = &m.languages[0];
        assert_eq!(l.symbols[0].suffix, "()");
        assert_eq!(l.server.as_ref().unwrap().command, "zls");
        assert_eq!(l.block_comment.as_ref().unwrap()[1], "*/");
    }

    #[test]
    fn a_hierarchy_reads_and_its_strategies_are_checked() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\n[[language]]\nid = \"x\"\nname = \"X\"\nextensions = [\"x\"]\ngrammar = \"g.wasm\"\nhighlights = \"h.scm\"\n";
        let m = Manifest::parse(&format!(
            "{base}[language.hierarchy]\nquery = \"queries/hierarchy.scm\"\nup = \"implementation\"\ndown = \"references\"\n"
        ))
        .unwrap();
        assert_eq!(
            m.languages[0].hierarchy,
            Some(HierarchyDef {
                query: "queries/hierarchy.scm".into(),
                up: Some(HierarchyUp::Implementation),
                down: Some(HierarchyDown::References),
            })
        );
        assert!(
            Manifest::parse(&format!(
                "{base}[language.hierarchy]\nquery = \"q.scm\"\nup = \"super\"\n"
            ))
            .is_err(),
            "a misspelled strategy"
        );
    }

    #[test]
    fn mistakes_are_errors() {
        let base = "name = \"X\"\nversion = \"1\"\n";
        assert!(Manifest::parse(&format!("id = \"Bad Id\"\n{base}")).is_err());
        assert!(
            Manifest::parse(&format!("id = \"x\"\n{base}colour = 1\n"))
                .unwrap_err()
                .contains("colour")
        );
        assert!(
            Manifest::parse(&format!(
                "id = \"x\"\n{base}[[action]]\nid = \"a\"\ntitle = \"A\"\n"
            ))
            .unwrap_err()
            .contains("component")
        );
        // Colors named for the plugin only.
        assert!(
            Manifest::parse(&format!(
                "id = \"x\"\n{base}[colors.dark]\n\"keyword\" = \"#ffffff\"\n"
            ))
            .unwrap_err()
            .contains("keyword")
        );
        // An inspection's or action's id may have dots (as before 1.3),
        // not be given twice.
        let code = "component = \"c.wasm\"\n";
        for kind in ["inspection", "action"] {
            let field = if kind == "action" { "title" } else { "name" };
            let one = |id: &str| format!("[[{kind}]]\nid = \"{id}\"\n{field} = \"N\"\n");
            let err = |body: String| Manifest::parse(&format!("id = \"a\"\n{base}{code}{body}"));
            assert!(err(one("b.c")).is_ok(), "{kind}");
            assert!(err(one("B")).unwrap_err().contains("isn't valid"), "{kind}");
            assert!(
                err(format!("{}{}", one("c"), one("c")))
                    .unwrap_err()
                    .contains("given twice"),
                "{kind}"
            );
        }
    }

    #[test]
    fn dependencies_read_and_are_checked() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\n";
        let m = Manifest::parse(&format!(
            "{base}depends = [\"a\"]\noptional_depends = [\"b.c\"]\n"
        ))
        .unwrap();
        assert_eq!(
            (m.depends, m.optional_depends),
            (vec!["a".to_string()], vec!["b.c".to_string()])
        );
        assert!(
            Manifest::parse(&format!("{base}depends = [\"x\"]\n"))
                .unwrap_err()
                .contains("depends")
        );
        assert!(Manifest::parse(&format!("{base}optional_depends = [\"Bad\"]\n")).is_err());
    }

    #[test]
    fn metadata_reads_and_is_checked() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\n";
        let m = Manifest::parse(&format!(
            "{base}vendor = \"Acme\"\nhomepage = \"https://acme.dev/x\"\nlicense = \"MIT OR Apache-2.0\"\nicon = \"icon.svg\"\n"
        ))
        .unwrap();
        assert_eq!(m.vendor.as_deref(), Some("Acme"));
        assert_eq!(m.license.as_deref(), Some("MIT OR Apache-2.0"));
        let bad = |extra: &str| Manifest::parse(&format!("{base}{extra}\n")).unwrap_err();
        assert!(bad("homepage = \"javascript:alert(1)\"").contains("homepage"));
        assert!(bad("icon = \"../icon.svg\"").contains("icon"));
        // Windows would read these outside the folder (or over the network).
        assert!(bad("icon = \"/icon.svg\"").contains("icon"));
        assert!(bad("icon = '\\\\\\\\host\\\\share\\\\icon.svg'").contains("icon"));
        assert!(bad("icon = 'C:\\\\x\\\\icon.svg'").contains("icon"));
        assert!(bad("icon = 'C:icon.svg'").contains("icon"));
        assert!(bad("icon = 'art\\\\icon.svg'").contains("icon"));
        assert!(bad("icon = \"icon.png\"").contains("icon"));
        assert!(bad("license = \" \"").contains("license"));
    }

    #[test]
    fn the_oxide_range_is_checked() {
        let m = |r: &str| {
            Manifest::parse(&format!(
                "id = \"x\"\nname = \"X\"\nversion = \"1\"\noxide = \"{r}\"\n"
            ))
        };
        assert!(m("not a range").unwrap_err().contains("oxide"));
        let at_least = m(">=0.3").unwrap();
        assert_eq!(
            at_least.incompatible_with(Some("0.2.5")).as_deref(),
            Some("needs OxIDE >=0.3; this is 0.2.5")
        );
        assert_eq!(at_least.incompatible_with(Some("0.3.0")), None);
        // A release candidate counts as its release.
        assert_eq!(at_least.incompatible_with(Some("0.3.0-rc.1")), None);
        let between = m(">=0.2, <0.3").unwrap();
        assert_eq!(between.incompatible_with(Some("0.2.5")), None);
        assert!(between.incompatible_with(Some("0.3.1")).is_some());
        // No range: any version.
        let any = Manifest::parse("id = \"x\"\nname = \"X\"\nversion = \"1\"\n").unwrap();
        assert_eq!(any.incompatible_with(Some("9.9.9")), None);
        // OxIDE's version not given (tools, tests): nothing refused.
        assert_eq!(at_least.incompatible_with(None), None);
    }

    #[test]
    fn an_action_names_its_places_and_icon() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\ncomponent = \"x.wasm\"\n[[action]]\nid = \"a\"\ntitle = \"A\"\n";
        let m = Manifest::parse(&format!(
            "{base}menu = \"tools\"\nplaces = [\"editor-popup\", \"main-toolbar\"]\nicon = \"i.svg\"\nupdate = true\n"
        ))
        .unwrap();
        let a = &m.actions[0];
        assert_eq!(a.places, ["editor-popup", "main-toolbar"]);
        assert!(a.update);
        let bad = |extra: &str| Manifest::parse(&format!("{base}{extra}")).unwrap_err();
        assert!(bad("places = [\"sidebar\"]\n").contains("place"));
        assert!(bad("places = [\"main-toolbar\"]\n").contains("needs an icon"));
        assert!(bad("icon = \"../i.svg\"\n").contains("icon"));
        assert!(bad("menu = \"view\"\n").contains("tools"));
    }

    #[test]
    fn an_inspection_says_how_its_fixes_apply() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\ncomponent = \"x.wasm\"\n[[inspection]]\nid = \"i\"\nname = \"I\"\n";
        let m = Manifest::parse(base).unwrap();
        assert_eq!(
            (m.inspections[0].fix_all, m.inspections[0].cleanup),
            (None, None)
        );
        let m = Manifest::parse(&format!("{base}fix_all = false\n")).unwrap();
        assert_eq!(
            (m.inspections[0].fix_all, m.inspections[0].cleanup),
            (Some(false), None)
        );
        let m = Manifest::parse(&format!("{base}cleanup = true\n")).unwrap();
        assert_eq!(m.inspections[0].cleanup, Some(true));
        // Cleanup applies fixes without a choice, which `fix_all = false`
        // says they need.
        assert!(
            Manifest::parse(&format!("{base}fix_all = false\ncleanup = true\n"))
                .unwrap_err()
                .contains("cleanup")
        );
        assert!(Manifest::parse(&format!("{base}fix_all = \"no\"\n")).is_err());
    }

    #[test]
    fn annotators_and_colors_read() {
        let m = Manifest::parse(
            "id = \"rb\"\nname = \"RB\"\nversion = \"1\"\ncomponent = \"rb.wasm\"\n[[annotator]]\nid = \"brackets\"\nname = \"Brackets\"\ntokens = [\"(\", \")\"]\n[colors.dark]\n\"rb.1\" = \"#ffd700\"\n[colors.light]\n\"rb.1\" = { color = \"#806000\", bold = true }\n",
        )
        .unwrap();
        assert_eq!(m.annotators[0].tokens, ["(", ")"]);
        let c = m.colors.unwrap();
        assert!(c.dark.contains_key("rb.1") && c.light.contains_key("rb.1"));
    }
}
