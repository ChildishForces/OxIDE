//! Plugins (ADR 0018): folders in the data folder's `plugins/`, each with
//! a `plugin.toml`. A plugin's languages become [`PluginLanguage`]s, which
//! give the workbench the same `LanguageContributions` a built-in
//! language does: one language API, loaded natively or from a plugin.
//!
//! - [`discover`] finds the plugins and reads their manifests (a broken
//!   one is listed with its error, not dropped);
//! - [`State`] remembers which are turned off (`plugins.json`);
//! - [`languages`] makes the enabled plugins' languages.
//!
//! Strings a plugin names live for the whole run (the language API takes
//! `&'static str`): plugins load once at startup in v1.

pub mod manifest;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
};

pub use manifest::Manifest;

/// An installed plugin.
#[derive(Clone, Debug)]
pub struct Plugin {
    pub dir: PathBuf,
    /// Its manifest, or why it can't be read.
    pub manifest: Result<Manifest, String>,
    pub enabled: bool,
}

impl Plugin {
    /// Its id: the manifest's, else its folder's name.
    pub fn id(&self) -> String {
        match &self.manifest {
            Ok(m) => m.id.clone(),
            Err(_) => self
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}

/// Where plugins are installed: the data folder's `plugins/`.
pub fn plugins_dir() -> Option<PathBuf> {
    oxide_workbench::state::data_dir().map(|d| d.join("plugins"))
}

/// Folders to look in: the installed plugins', then any in
/// `OXIDE_PLUGIN_PATH` (folders of plugins, or plugins themselves, for
/// developing one without installing it).
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = plugins_dir().into_iter().collect();
    if let Some(extra) = std::env::var_os("OXIDE_PLUGIN_PATH") {
        dirs.extend(std::env::split_paths(&extra));
    }
    dirs
}

/// The plugins in `dirs`: each folder with a `plugin.toml` (a folder may
/// itself be one), by id; the first of an id wins.
pub fn discover(dirs: &[PathBuf], state: &State) -> Vec<Plugin> {
    let mut found: Vec<Plugin> = Vec::new();
    for dir in dirs {
        let candidates: Vec<PathBuf> = if dir.join("plugin.toml").is_file() {
            vec![dir.clone()]
        } else {
            let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join("plugin.toml").is_file())
                .collect();
            v.sort();
            v
        };
        for d in candidates {
            let manifest = std::fs::read_to_string(d.join("plugin.toml"))
                .map_err(|e| e.to_string())
                .and_then(|t| Manifest::parse(&t))
                .map_err(|e| format!("plugin.toml: {e}"));
            let mut p = Plugin {
                dir: d,
                manifest,
                enabled: true,
            };
            let id = p.id();
            if found.iter().any(|f| f.id() == id) {
                continue;
            }
            p.enabled = !state.disabled.contains(&id);
            found.push(p);
        }
    }
    found
}

/// Which plugins are turned off (`plugins.json` in the data folder).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub disabled: HashSet<String>,
}

impl State {
    fn file() -> Option<PathBuf> {
        oxide_workbench::state::data_dir().map(|d| d.join("plugins.json"))
    }

    pub fn load() -> Self {
        let disabled = Self::file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| {
                v["disabled"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
            })
            .unwrap_or_default();
        Self { disabled }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(f) = Self::file() else {
            return Ok(());
        };
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut ids: Vec<&String> = self.disabled.iter().collect();
        ids.sort();
        std::fs::write(
            f,
            serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "disabled": ids }))
                .unwrap_or_default(),
        )
    }
}

/// `s` for the rest of the run (each text kept once).
pub fn leak(s: &str) -> &'static str {
    static KEPT: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut kept = KEPT
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    kept.insert(k);
    k
}

fn leak_all(v: &[String]) -> Vec<&'static str> {
    v.iter().map(|s| leak(s)).collect()
}

/// A plugin's language, as the workbench sees any language.
pub struct PluginLanguage {
    pub plugin: String,
    /// The plugin's name and version (asking before its server runs).
    pub plugin_name: String,
    pub plugin_version: String,
    pub dir: PathBuf,
    pub def: manifest::LanguageDef,
}

/// The enabled plugins' languages.
pub fn languages(plugins: &[Plugin]) -> Vec<PluginLanguage> {
    plugins
        .iter()
        .filter(|p| p.enabled)
        .filter_map(|p| p.manifest.as_ref().ok().map(|m| (p, m)))
        .flat_map(|(p, m)| {
            m.languages.iter().map(|l| PluginLanguage {
                plugin: m.id.clone(),
                plugin_name: m.name.clone(),
                plugin_version: m.version.clone(),
                dir: p.dir.clone(),
                def: l.clone(),
            })
        })
        .collect()
}

impl PluginLanguage {
    fn grammar_name(&self) -> &'static str {
        leak(self.def.grammar_name.as_deref().unwrap_or(&self.def.id))
    }

    /// Load its grammar and queries from the plugin's files.
    pub fn grammar(&self) -> Result<oxide_syntax::Grammar, String> {
        let d = &self.def;
        let read = |rel: &str| {
            std::fs::read_to_string(self.dir.join(rel)).map_err(|e| format!("{rel}: {e}"))
        };
        let wasm =
            std::fs::read(self.dir.join(&d.grammar)).map_err(|e| format!("{}: {e}", d.grammar))?;
        let name = self.grammar_name();
        let language = oxide_syntax::load_wasm_language(name, &wasm)?;
        // Neovim's queries: `#lua-match?` translated, the last pattern
        // winning (D-378).
        let neovim = d.query_style.as_deref() == Some("neovim");
        let query = |rel: &str| {
            read(rel).map(|q| {
                if neovim {
                    oxide_syntax::neovim::translate(&q)
                } else {
                    q
                }
            })
        };
        let mut g = oxide_syntax::Grammar::new(name, language, &query(&d.highlights)?)?;
        if neovim {
            g = g.with_last_pattern_wins();
        }
        if let Some(inj) = &d.injections {
            g = g.with_injections(&query(inj)?)?;
        }
        let symbols: Vec<(&'static str, &'static str)> = d
            .symbols
            .iter()
            .map(|s| (leak(&s.kind), leak(&s.suffix)))
            .collect();
        Ok(g.with_scopes(&leak_all(&d.scopes))
            .with_folds(&leak_all(&d.folds), &leak_all(&d.fold_runs))
            .with_symbols(&symbols)
            .with_doc_comments(&leak_all(&d.doc_comments)))
    }
}

impl PluginLanguage {
    /// Its language server, which runs only once the user allows it
    /// (ADR 0018 §6): the consent is keyed by the plugin's id and version.
    fn server(
        &self,
        srv: &manifest::ServerDef,
        extensions: Vec<&'static str>,
    ) -> oxide_workbench::language::LanguageServer {
        let json = |t: &Option<toml::Table>| t.as_ref().and_then(|t| serde_json::to_value(t).ok());
        oxide_workbench::language::LanguageServer {
            language_id: leak(&self.def.id),
            extensions,
            document_languages: Vec::new(),
            home_dirs: Vec::new(),
            program_for: None,
            launch_for: None,
            command: srv.command.clone(),
            args: leak_all(&srv.args),
            npx_package: None,
            init_options: json(&srv.init_options),
            reports_status: false,
            settings: json(&srv.settings).unwrap_or(serde_json::Value::Null),
            root_for: oxide_workbench::language::repository_root,
            semantic_capture: oxide_workbench::language::standard_semantic_capture,
            consent: Some(oxide_workbench::language::Consent {
                who: format!("The {} plugin", self.plugin_name),
                key: format!("{}@{}", self.plugin, self.plugin_version),
            }),
        }
    }
}

impl Language for PluginLanguage {
    fn id(&self) -> &'static str {
        leak(&self.def.id)
    }

    fn name(&self) -> &'static str {
        leak(&self.def.name)
    }

    fn contributions(&self) -> LanguageContributions {
        let d = &self.def;
        let extensions = leak_all(&d.extensions);
        let mut names = leak_all(&d.injection_names);
        if names.is_empty() {
            names.push(leak(&d.id));
            names.extend(extensions.iter().copied());
        }
        let me = Arc::new(PluginLanguage {
            plugin: self.plugin.clone(),
            plugin_name: self.plugin_name.clone(),
            plugin_version: self.plugin_version.clone(),
            dir: self.dir.clone(),
            def: d.clone(),
        });
        let grammar = GrammarContribution {
            names,
            extensions: extensions.clone(),
            make: Arc::new(move || {
                me.grammar()
                    .map_err(|e| format!("plugin {}: {e}", me.plugin))
            }),
        };
        let icon = d.icon.as_ref().and_then(|rel| {
            let svg = std::fs::read(self.dir.join(rel)).ok()?;
            oxide_render::Icon::from_svg(&svg)
        });
        LanguageContributions {
            grammars: vec![grammar],
            language_servers: d
                .server
                .as_ref()
                .map(|srv| self.server(srv, extensions.clone()))
                .into_iter()
                .collect(),
            file_icons: icon
                .map(|icon| FileIcon {
                    names: leak_all(&d.file_names),
                    extensions: extensions.clone(),
                    icon,
                })
                .into_iter()
                .collect(),
            comments: vec![CommentContribution {
                extensions,
                line: d.line_comment.as_deref().map(leak),
                block: d.block_comment.as_ref().map(|[a, b]| (leak(a), leak(b))),
            }],
            ..Default::default()
        }
    }
}

/// The plugins' languages as the app's language list takes them.
pub fn boxed(languages: Vec<PluginLanguage>) -> Vec<Box<dyn Language>> {
    languages
        .into_iter()
        .map(|l| Box::new(l) as Box<dyn Language>)
        .collect()
}

#[cfg(test)]
mod tests;
