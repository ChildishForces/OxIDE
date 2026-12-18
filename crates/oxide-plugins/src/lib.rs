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

pub mod host;
pub mod manage;
pub mod manifest;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

pub use manifest::Manifest;

/// An installed plugin.
#[derive(Clone, Debug)]
pub struct Plugin {
    pub dir: PathBuf,
    /// Its manifest, or why it can't be read.
    pub manifest: Result<Manifest, String>,
    /// Its component's bytes (if its manifest names one), read with the
    /// manifest: one snapshot of the plugin for every window.
    pub component: Option<host::ComponentBytes>,
    pub enabled: bool,
    /// Why it can't load though it's turned on, if it can't: made for
    /// another OxIDE (its `oxide` range), or a plugin it `depends` on is
    /// missing, off or can't load itself. Listed with the reason, never
    /// loaded.
    pub unavailable: Option<String>,
    /// Whether `unavailable` is only for a plugin it requires: turning
    /// those on may help, unlike its own failure (another OxIDE's, its
    /// component).
    pub by_dependency: bool,
    /// Which install this is (its install token, else its manifest's
    /// time), with a hash of the manifest text this row was made from:
    /// a reinstall between reading the token and the manifest gives an
    /// identity no install has (unless the two manifests are the same
    /// text), which Remove refuses.
    pub installed: Option<String>,
}

impl Plugin {
    /// Whether it loads: turned on, its manifest read, made for this
    /// OxIDE, and the plugins it depends on load.
    pub fn active(&self) -> bool {
        self.enabled && self.unavailable.is_none() && self.manifest.is_ok()
    }

    /// The ids of the plugins it depends on (required ones), and those it
    /// loads after if they're there (optional ones).
    fn depends(&self) -> (&[String], &[String]) {
        match &self.manifest {
            Ok(m) => (&m.depends, &m.optional_depends),
            Err(_) => (&[], &[]),
        }
    }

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
                // Not an install being unpacked (perhaps left by one cut
                // short): it isn't a plugin until it's moved into place.
                .filter(|p| {
                    !p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with(manage::STAGING))
                })
                .filter(|p| p.join("plugin.toml").is_file())
                .collect();
            v.sort();
            v
        };
        for d in candidates {
            let text = std::fs::read_to_string(d.join("plugin.toml"));
            let installed = manage::install_identity(&d, text.as_deref().unwrap_or_default());
            let manifest = text
                .map_err(|e| e.to_string())
                .and_then(|t| Manifest::parse(&t))
                .map_err(|e| format!("plugin.toml: {e}"));
            let mut p = Plugin {
                dir: d,
                manifest,
                component: None,
                enabled: true,
                unavailable: None,
                by_dependency: false,
                installed,
            };
            let id = p.id();
            if found.iter().any(|f| f.id() == id) {
                continue;
            }
            p.enabled = !state.disabled.contains(&id);
            p.unavailable = p
                .manifest
                .as_ref()
                .ok()
                .and_then(|m| m.incompatible_with(manifest::oxide_version()));
            found.push(p);
        }
    }
    // The code of each plugin that would load, read now with its manifest
    // (a disabled one is found again when it's turned on). One that can't
    // be read, or isn't a component, makes the plugin unavailable before
    // dependencies are settled, so the plugins that require it can't load
    // either and `plugin-active` says so.
    for p in &mut found {
        if p.active()
            && let Ok(m) = &p.manifest
            && let Some(c) = &m.component
        {
            let bytes = host::ComponentBytes::read(&p.dir.join(c));
            match bytes.error() {
                Some(e) => p.unavailable = Some(format!("its component can't load: {e}")),
                None => p.component = Some(bytes),
            }
        }
    }
    clashing_ids(&mut found);
    let mut found = with_dependencies(found);
    // Those that turned out not to load keep no code.
    for p in &mut found {
        if !p.active() {
            p.component = None;
        }
    }
    found
}

/// Plugins that would make an inspection's or action's full id
/// (`plugin.<plugin>.<id>`) another plugin made first (plugin "a.b"'s "c"
/// and plugin "a"'s "b.c"): the later one can't load, saying which, so
/// profiles, `noinspection` comments and keys keep meaning one thing.
fn clashing_ids(found: &mut [Plugin]) {
    let mut taken: HashMap<String, String> = HashMap::new();
    for p in found.iter_mut() {
        if !p.active() {
            continue;
        }
        let Ok(m) = &p.manifest else { continue };
        let ids = full_ids(m);
        if let Some((id, other)) = ids
            .iter()
            .find_map(|id| taken.get(id).map(|o| (id.clone(), o.clone())))
        {
            p.unavailable = Some(format!("its id {id} is also {other}'s"));
            continue;
        }
        for id in ids {
            taken.insert(id, m.name.clone());
        }
    }
}

/// The full ids (`plugin.<plugin>.<id>`) of a plugin's inspections and
/// actions.
fn full_ids(m: &Manifest) -> Vec<String> {
    m.inspections
        .iter()
        .map(|i| &i.id)
        .chain(m.actions.iter().map(|a| &a.id))
        .map(|id| format!("plugin.{}.{id}", m.id))
        .collect()
}

/// Whether turning on the plugins `on` would make a full id that another
/// of them, or a plugin that would load then, also makes: then one of the
/// two can't load ([`clashing_ids`]), whichever is found first, so turning
/// them on can't be what makes them all load. Those that would load are
/// discovery's candidates as projected: on (or in `on`), and stopped by
/// nothing but a plugin they require (which turning these on may fix),
/// so an enabled dependent waiting on one of `on` counts too; one still
/// waiting on another counts as well, erring towards not offering.
pub(crate) fn would_clash(plugins: &[Plugin], on: &HashSet<String>) -> bool {
    let mut taken: HashMap<String, String> = HashMap::new();
    for p in plugins {
        let Ok(m) = &p.manifest else { continue };
        let candidate =
            (p.enabled || on.contains(&m.id)) && (p.unavailable.is_none() || p.by_dependency);
        if !candidate {
            continue;
        }
        for id in full_ids(m) {
            if taken.get(&id).is_some_and(|other| *other != m.id) {
                return true;
            }
            taken.insert(id, m.id.clone());
        }
    }
    false
}

/// `found` with dependencies settled (IntelliJ's `<depends>`): a plugin
/// whose required plugin is missing, turned off or can't load can't load
/// either (through chains of them), with the reason; and plugins in an
/// order where each comes after those it depends on, required or
/// optional, so a plugin's contributions are there before its
/// dependents' (the first to give a color key or keymap owns it).
/// Otherwise the order found is kept. A cycle keeps its members' order.
fn with_dependencies(mut found: Vec<Plugin>) -> Vec<Plugin> {
    loop {
        let mut changed = false;
        for i in 0..found.len() {
            if !found[i].active() {
                continue;
            }
            let why = found[i].depends().0.iter().find_map(|dep| {
                match found.iter().find(|f| f.id() == *dep) {
                    None => Some(format!("needs the plugin {dep}, which isn't installed")),
                    Some(d) if !d.enabled => Some(format!(
                        "needs {}, which is turned off",
                        d.manifest
                            .as_ref()
                            .map_or(dep.as_str(), |m| m.name.as_str())
                    )),
                    Some(d) if !d.active() => Some(format!(
                        "needs {}, which can't load",
                        d.manifest
                            .as_ref()
                            .map_or(dep.as_str(), |m| m.name.as_str())
                    )),
                    Some(_) => None,
                }
            });
            if why.is_some() {
                found[i].unavailable = why;
                found[i].by_dependency = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Each after what it depends on: Tarjan's strongly connected
    // components, walked depth-first in the order found, come out
    // dependencies first; a cycle is one component, whose members keep
    // the order they were found in.
    let ids: Vec<String> = found.iter().map(Plugin::id).collect();
    // Every installed plugin's edges, whether it loads or not: the order
    // then depends on what's installed, not on what's on, so turning a
    // plugin off (or one failing to load) can't change which of the
    // others is first to give a key.
    let edges: Vec<Vec<usize>> = found
        .iter()
        .map(|p| {
            let (required, optional) = p.depends();
            required
                .iter()
                .chain(optional)
                .filter_map(|dep| ids.iter().position(|id| id == dep))
                .collect()
        })
        .collect();
    let order = dependency_order(&edges);
    let mut slots: Vec<Option<Plugin>> = found.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}

/// The nodes of the graph `edges` (`i` depends on each of `edges[i]`)
/// in an order where each comes after what it depends on, starting from
/// node 0, then 1, …; the members of a cycle stay in index order, after
/// whatever the cycle depends on.
fn dependency_order(edges: &[Vec<usize>]) -> Vec<usize> {
    struct Tarjan<'a> {
        edges: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        order: Vec<usize>,
    }
    impl Tarjan<'_> {
        fn visit(&mut self, v: usize) {
            self.index[v] = Some(self.next);
            self.low[v] = self.next;
            self.next += 1;
            self.stack.push(v);
            self.on_stack[v] = true;
            for &w in &self.edges[v] {
                match self.index[w] {
                    None => {
                        self.visit(w);
                        self.low[v] = self.low[v].min(self.low[w]);
                    }
                    Some(iw) if self.on_stack[w] => self.low[v] = self.low[v].min(iw),
                    Some(_) => {}
                }
            }
            if Some(self.low[v]) == self.index[v] {
                let mut component = Vec::new();
                while let Some(w) = self.stack.pop() {
                    self.on_stack[w] = false;
                    component.push(w);
                    if w == v {
                        break;
                    }
                }
                component.sort_unstable();
                self.order.extend(component);
            }
        }
    }
    let n = edges.len();
    let mut t = Tarjan {
        edges,
        index: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        next: 0,
        order: Vec::with_capacity(n),
    };
    for v in 0..n {
        if t.index[v].is_none() {
            t.visit(v);
        }
    }
    t.order
}

/// The ids of the plugins `id` requires, through chains of them, that
/// are turned off: turning `id` on turns them on too (IntelliJ offers
/// the same).
pub fn required_off(plugins: &[Plugin], id: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut todo = vec![id.to_string()];
    let mut seen = std::collections::HashSet::new();
    while let Some(next) = todo.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        let Some(p) = plugins.iter().find(|p| p.id() == next) else {
            continue;
        };
        if next != id && !p.enabled {
            out.push(next.clone());
        }
        todo.extend(p.depends().0.iter().cloned());
    }
    out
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

/// The enabled plugins' keymaps (D-902), each read from its file; one that
/// can't be read is reported and left out.
pub fn keymaps(plugins: &[Plugin]) -> Vec<oxide_workbench::keymap_page::KeymapPreset> {
    let mut out = Vec::new();
    for p in plugins.iter().filter(|p| p.active()) {
        let Ok(m) = &p.manifest else { continue };
        for file in &m.keymaps {
            let read = std::fs::read_to_string(p.dir.join(file))
                .map_err(|e| e.to_string())
                .and_then(|t| oxide_workbench::keymap_page::KeymapPreset::parse(&t));
            match read {
                Ok(k) => out.push(k),
                Err(e) => eprintln!("plugin {}: keymap {file}: {e}", m.id),
            }
        }
    }
    out
}

/// The enabled plugins' themes (S21): each file's path and text; one that
/// can't be read is reported and left out.
pub fn themes(plugins: &[Plugin]) -> Vec<(std::path::PathBuf, String)> {
    let mut out = Vec::new();
    for p in plugins.iter().filter(|p| p.active()) {
        let Ok(m) = &p.manifest else { continue };
        for file in &m.themes {
            let path = p.dir.join(file);
            match std::fs::read_to_string(&path) {
                Ok(t) => out.push((path, t)),
                Err(e) => eprintln!("plugin {}: theme {file}: {e}", m.id),
            }
        }
    }
    out
}

/// The enabled plugins' language packs (S21): each file's path and text;
/// one that can't be read is reported and left out.
pub fn translations(plugins: &[Plugin]) -> Vec<(std::path::PathBuf, String)> {
    let mut out = Vec::new();
    for p in plugins.iter().filter(|p| p.active()) {
        let Ok(m) = &p.manifest else { continue };
        for file in &m.translations {
            let path = p.dir.join(file);
            match std::fs::read_to_string(&path) {
                Ok(t) => out.push((path, t)),
                Err(e) => eprintln!("plugin {}: language pack {file}: {e}", m.id),
            }
        }
    }
    out
}

/// The enabled plugins' languages.
pub fn languages(plugins: &[Plugin]) -> Vec<PluginLanguage> {
    plugins
        .iter()
        .filter(|p| p.active())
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
    /// Its hierarchy finder, from `[language.hierarchy]` (D-501): the
    /// grammar and query are loaded on first use, so a plugin costs
    /// nothing at startup. A query that doesn't load finds nothing (and
    /// says why once).
    fn hierarchy(
        self: &Arc<Self>,
        h: &manifest::HierarchyDef,
    ) -> oxide_workbench::language::HierarchyContribution {
        use oxide_workbench::language::{DownStrategy, FindHierarchy, UpStrategy};
        let me = self.clone();
        let rel = h.query.clone();
        let cell: Arc<std::sync::OnceLock<Option<FindHierarchy>>> = Arc::default();
        let find: FindHierarchy = Arc::new(move |text: &str| {
            let f = cell.get_or_init(|| {
                let load = || -> Result<FindHierarchy, String> {
                    let wasm = std::fs::read(me.dir.join(&me.def.grammar))
                        .map_err(|e| format!("{}: {e}", me.def.grammar))?;
                    let language = oxide_syntax::load_wasm_language(me.grammar_name(), &wasm)?;
                    let query = std::fs::read_to_string(me.dir.join(&rel))
                        .map_err(|e| format!("{rel}: {e}"))?;
                    oxide_workbench::hierarchy_query::finder(language, &query)
                };
                load()
                    .map_err(|e| eprintln!("plugin {}: {e}", me.plugin))
                    .ok()
            });
            f.as_ref().map(|f| f(text)).unwrap_or_default()
        });
        oxide_workbench::language::HierarchyContribution {
            extensions: leak_all(&self.def.file_extensions()),
            find,
            has_default: None,
            up: match h.up {
                Some(manifest::HierarchyUp::Declaration) => UpStrategy::Declaration,
                Some(manifest::HierarchyUp::Implementation) => UpStrategy::Implementation,
                Some(manifest::HierarchyUp::Supers) | None => UpStrategy::SupersByName,
            },
            down: match h.down {
                Some(manifest::HierarchyDown::References) => DownStrategy::References,
                Some(manifest::HierarchyDown::Implementation) | None => {
                    DownStrategy::Implementation
                }
            },
        }
    }

    /// Its intentions, from `[language.intentions]` (D-513): the grammar
    /// and query loaded when first used.
    fn intentions(
        self: &Arc<Self>,
        d: &manifest::IntentionsDef,
    ) -> oxide_workbench::language::IntentionContribution {
        use oxide_workbench::language::{FindIntentions, IntentionSyntax, SurroundTemplate};
        let pairs = |v: &Option<Vec<[String; 2]>>,
                     dflt: &'static [(&'static str, &'static str)]| match v {
            Some(v) => &*Box::leak(
                v.iter()
                    .map(|[a, b]| (leak(a), leak(b)))
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            ),
            None => dflt,
        };
        let words = |v: &Option<Vec<String>>, dflt: &'static [&'static str]| match v {
            Some(v) => &*Box::leak(leak_all(v).into_boxed_slice()),
            None => dflt,
        };
        let s = |v: &Option<String>, dflt: &'static str| v.as_deref().map(leak).unwrap_or(dflt);
        let and = words(&d.and, &["&&"]);
        let or = words(&d.or, &["||"]);
        let syntax = IntentionSyntax {
            not: s(&d.not, "!"),
            and,
            or,
            write_and: and.first().copied().unwrap_or("&&"),
            write_or: or.first().copied().unwrap_or("||"),
            negated: pairs(&d.negated, &[("<", ">="), (">", "<="), ("==", "!=")]),
            flipped: pairs(
                &d.flipped,
                &[("<", ">"), ("<=", ">="), ("==", "=="), ("!=", "!=")],
            ),
            true_: s(&d.true_, "true"),
            false_: s(&d.false_, "false"),
            if_else: s(&d.if_else, "if ($c) {\n$i$u$t\n$i} else {\n$i$u$e\n$i}"),
            return_stmt: s(&d.return_stmt, "return $x;"),
            assign_stmt: s(&d.assign, "$v = $x;"),
            ternary: d.ternary.as_deref().map(leak),
        };
        // The grammar and query, loaded once on first use (a worker's).
        type Both = Option<(FindIntentions, FindIntentions)>;
        let cell: Arc<std::sync::OnceLock<Both>> = Arc::default();
        let load = {
            let me = self.clone();
            let rel = d.query.clone();
            let cell = cell.clone();
            move || -> Option<(FindIntentions, FindIntentions)> {
                cell.get_or_init(|| {
                    let made = || -> Result<(FindIntentions, FindIntentions), String> {
                        let wasm = std::fs::read(me.dir.join(&me.def.grammar))
                            .map_err(|e| format!("{}: {e}", me.def.grammar))?;
                        let language = oxide_syntax::load_wasm_language(me.grammar_name(), &wasm)?;
                        let query = std::fs::read_to_string(me.dir.join(&rel))
                            .map_err(|e| format!("{rel}: {e}"))?;
                        // Checked now, so a mistake is said once.
                        oxide_workbench::intentions_query::compile(&language, &query)?;
                        let find = oxide_workbench::intentions_query::finder(
                            language.clone(),
                            &query,
                            syntax,
                        )?;
                        let unwrap =
                            oxide_workbench::intentions_query::unwrapper(language, &query)?;
                        Ok((find, unwrap))
                    };
                    made()
                        .map_err(|e| eprintln!("plugin {}: {e}", me.plugin))
                        .ok()
                })
                .clone()
            }
        };
        let load2 = load.clone();
        oxide_workbench::language::IntentionContribution {
            extensions: leak_all(&self.def.file_extensions()),
            find: Arc::new(move |text: &str, at: std::ops::Range<usize>| {
                load().map(|(f, _)| f(text, at)).unwrap_or_default()
            }),
            hide_kinds: Vec::new(),
            surround: d
                .surround
                .iter()
                .map(|t| SurroundTemplate {
                    title: leak(&t.title),
                    head: leak(&t.head),
                    tail: leak(&t.tail),
                })
                .collect(),
            unwrap: Some(Arc::new(move |text: &str, at: std::ops::Range<usize>| {
                load2().map(|(_, u)| u(text, at)).unwrap_or_default()
            })),
            find_at: None,
            hide_titles: Vec::new(),
        }
    }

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
            init_for: None,
            install_hint: None,
            command: srv.command.clone(),
            args: leak_all(&srv.args),
            npx_package: None,
            init_options: json(&srv.init_options),
            on_start: None,
            runtime_download: None,
            watch_files: oxide_workbench::language::FileWatch::Own,
            download: None,
            env: Vec::new(),
            reports_status: false,
            settings: json(&srv.settings).unwrap_or(serde_json::Value::Null),
            root_for: oxide_workbench::language::repository_root,
            semantic_capture: oxide_workbench::language::standard_semantic_capture,
            consent: Some(oxide_workbench::language::Consent {
                who: format!("The {} plugin", self.plugin_name),
                key: format!("{}@{}", self.plugin, self.plugin_version),
            }),
            companion: None,
            settings_for: None,
            icon: None,
            completion_detail: None,
            library_symbols: None,
            wanted: None,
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
        let extensions = leak_all(&d.file_extensions());
        let mut names = leak_all(&d.injection_names);
        if names.is_empty() {
            names.push(leak(&d.id));
            names.extend(extensions.iter().copied().filter(|e| *e != d.id));
        }
        let me = Arc::new(PluginLanguage {
            plugin: self.plugin.clone(),
            plugin_name: self.plugin_name.clone(),
            plugin_version: self.plugin_version.clone(),
            dir: self.dir.clone(),
            def: d.clone(),
        });
        let hierarchy = d
            .hierarchy
            .as_ref()
            .map(|h| me.hierarchy(h))
            .into_iter()
            .collect();
        let intentions = d
            .intentions
            .as_ref()
            .map(|i| me.intentions(i))
            .into_iter()
            .collect();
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
            hierarchy,
            intentions,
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
            // Its names and `#!` lines (D-396): the files are its own
            // everywhere extensions are asked, not only for their icon.
            file_types: (!d.file_names.is_empty() || !d.interpreters.is_empty())
                .then(|| FileTypeContribution {
                    extension: extensions[0],
                    names: leak_all(&d.file_names),
                    interpreters: leak_all(&d.interpreters),
                })
                .into_iter()
                .collect(),
            comments: vec![CommentContribution {
                extensions,
                line: d.line_comment.as_deref().map(leak),
                block: d.block_comment.as_ref().map(|[a, b]| (leak(a), leak(b))),
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

/// The enabled plugins' inspections and actions (D-380), each calling
/// into its plugin's component on a worker thread. Actions are named
/// `plugin.<plugin id>.<action id>`.
pub fn extensions(plugins: &[Plugin]) -> oxide_workbench::extensions::Extensions {
    extensions_cached_in(
        plugins,
        oxide_workbench::state::data_dir().map(|d| d.join("plugin-cache")),
    )
}

/// [`extensions`], their compiled code cached in `cache` (none: compiled
/// each run).
pub fn extensions_cached_in(
    plugins: &[Plugin],
    cache: Option<PathBuf>,
) -> oxide_workbench::extensions::Extensions {
    use oxide_workbench::extensions::*;
    let mut out = Extensions::default();
    let active: Arc<std::collections::HashSet<String>> = Arc::new(
        plugins
            .iter()
            .filter(|p| p.active())
            .map(Plugin::id)
            .collect(),
    );
    for p in plugins.iter().filter(|p| p.active()) {
        let Ok(m) = &p.manifest else { continue };
        let Some(bytes) = &p.component else {
            continue;
        };
        let code = Arc::new(
            host::Code::new(&m.id, bytes.clone(), cache.clone()).with_active(active.clone()),
        );
        for i in &m.inspections {
            out.inspections.push(inspection(m, i, code.clone()));
        }
        for a in &m.actions {
            out.actions.push(action(p, m, a, code.clone()));
        }
        for a in &m.annotators {
            let (code, id) = (code.clone(), a.id.clone());
            out.annotators.push(AnnotatorContribution {
                name: format!("{} ({})", a.name, m.name),
                extensions: a.extensions.clone(),
                tokens: a.tokens.clone(),
                annotate: Arc::new(move |input: &AnnotateInput| {
                    let found = code.annotate(
                        &id,
                        &host::AnnotateContext {
                            path: input.path.to_string_lossy().into_owned(),
                            language: input.language.clone(),
                            text: input.text.clone(),
                            tokens: input
                                .tokens
                                .iter()
                                .map(|(r, kind)| host::Token {
                                    start: r.start as u32,
                                    end: r.end as u32,
                                    kind: kind.clone(),
                                })
                                .collect(),
                        },
                    )?;
                    Ok(found
                        .into_iter()
                        .map(|a| Annotation {
                            bytes: a.start as usize..a.end as usize,
                            style: a.style,
                        })
                        .collect())
                }),
            });
        }
    }
    out
}

/// The enabled plugins' syntax colors (D-1797046249): each one's id and
/// its dark and light defaults, as `oxide_ui::theme::set_plugin_syntax`
/// takes them.
pub fn colors(plugins: &[Plugin]) -> Vec<(String, toml::Table, toml::Table)> {
    plugins
        .iter()
        .filter(|p| p.active())
        .filter_map(|p| {
            let m = p.manifest.as_ref().ok()?;
            let c = m.colors.clone()?;
            Some((m.id.clone(), c.dark, c.light))
        })
        .collect()
}

/// A plugin's problem, if its range is inside the text.
/// A plugin's inspection as the platform's (D-710): listed in Settings ▸
/// Editor ▸ Inspections under Plugins ▸ its plugin, as
/// `plugin.<plugin id>.<id>`, and run by the local runner (every open
/// file, after typing rests; and Inspect Code) through its component.
/// The profile's severity applies to what it finds, as IntelliJ's
/// `GENERIC_ERROR_OR_WARNING` does.
fn inspection(
    m: &Manifest,
    i: &manifest::InspectionDef,
    code: Arc<host::Code>,
) -> oxide_workbench::inspections::InspectionContribution {
    use oxide_workbench::inspections::{Fix, FixAction, Found, InspectionDef, Level};
    let full = format!("plugin.{}.{}", m.id, i.id);
    let source = full.clone();
    let mut def = InspectionDef::new(full.clone(), i.name.clone(), &["Plugins", &m.name]);
    def.description = i.description.clone();
    def.level = match i.level.as_deref() {
        Some("error") => Level::Error,
        Some("weak_warning") => Level::WeakWarning,
        Some("information") => Level::Information,
        _ => Level::Warning,
    };
    def.enabled = i.enabled.unwrap_or(true);
    def.batch = i.fix_all.unwrap_or(true);
    def.cleanup = i.cleanup.unwrap_or(false);
    let id = i.id.clone();
    let pass: oxide_workbench::inspections::LocalInspect = Arc::new(move |req| {
        if !(req.enabled)(&full) {
            return Vec::new();
        }
        let text = req.text;
        // A byte range inside the text, on character boundaries.
        let range = |start: u32, end: u32| {
            let (a, b) = (start as usize, end as usize);
            (a <= b && b <= text.len() && text.is_char_boundary(a) && text.is_char_boundary(b))
                .then_some(a..b)
        };
        let context = host::InspectContext {
            path: req.path.to_string_lossy().into_owned(),
            text: text.to_string(),
        };
        match code.inspect_file(&id, &context) {
            Ok(found) => found
                .into_iter()
                .filter_map(|f| {
                    let fixes = f
                        .fixes
                        .into_iter()
                        .filter_map(|fix| {
                            // A fix with an edit outside the text is dropped
                            // whole, never applied in part.
                            // So is one whose edits overlap or share a
                            // start (`edits_apart`).
                            let mut edits = fix
                                .edits
                                .into_iter()
                                .map(|e| Some((range(e.start, e.end)?, e.text)))
                                .collect::<Option<Vec<_>>>()?;
                            edits.sort_by_key(|(r, _)| (r.start, r.end));
                            let apart = edits_apart(&edits);
                            (apart && !fix.title.is_empty() && !edits.is_empty()).then(|| Fix {
                                title: fix.title,
                                action: FixAction::Edits(edits),
                            })
                        })
                        .collect();
                    Some(Found {
                        range: range(f.start, f.end)?,
                        id: full.clone(),
                        message: f.message,
                        fixes,
                    })
                })
                .collect(),
            Err(e) => {
                eprintln!("inspection {full}: {e}");
                (req.failed)(&full, format!("{full}: {e}"));
                Vec::new()
            }
        }
    });
    oxide_workbench::inspections::InspectionContribution {
        extensions: leak_all(&i.extensions),
        defs: vec![def],
        // Its problems' source is its id, one of its own: a source's
        // problems are replaced as a whole, so two inspections of one
        // name mustn't share one.
        local: Some((leak(&source), pass)),
        ..Default::default()
    }
}

/// A plugin's action (D-380; places, update and multi-file outcomes
/// through the world `actions`, D-1797089937).
fn action(
    p: &Plugin,
    m: &Manifest,
    a: &manifest::ActionDef,
    code: Arc<host::Code>,
) -> oxide_workbench::extensions::ActionContribution {
    use oxide_workbench::extensions::*;
    let place = |p: &str| match p {
        "editor-popup" => Some(ActionPlace::EditorPopup),
        "project-view-popup" => Some(ActionPlace::ProjectViewPopup),
        "generate" => Some(ActionPlace::Generate),
        "main-toolbar" => Some(ActionPlace::MainToolbar),
        _ => None,
    };
    // Read as the Plugins page reads a plugin's icon: inside its folder
    // once links are followed, a file, and icon-sized.
    let icon = a.icon.as_ref().and_then(|rel| {
        let svg = manage::read_icon(&p.dir, rel)?;
        oxide_render::Icon::from_svg(&svg)
    });
    let update: Option<UpdateFn> = a.update.then(|| {
        let (code, id) = (code.clone(), a.id.clone());
        Arc::new(move |e: &ActionEvent| {
            let p = code.update_action(&id, &wit_event(e))?;
            Ok(Presentation {
                enabled: p.enabled,
                visible: p.visible,
                title: p.title.filter(|t| !t.trim().is_empty()),
            })
        }) as UpdateFn
    });
    let id = a.id.clone();
    ActionContribution {
        action: oxide_ui_action(&format!("plugin.{}.{}", m.id, a.id)),
        title: a.title.clone(),
        keys: a.keys.clone(),
        menu: match a.menu.as_deref() {
            Some("edit") => MenuPlace::Edit,
            Some("tools") => MenuPlace::Tools,
            Some("none") => MenuPlace::None,
            _ => MenuPlace::Code,
        },
        places: a.places.iter().filter_map(|p| place(p)).collect(),
        icon,
        extensions: a.extensions.clone(),
        update,
        run: Arc::new(move |e: &ActionEvent| {
            let r = code.perform_action(&id, &wit_event(e))?;
            let path = |p: &str| edited_path(e, p);
            let caret = |c: &host::Caret| Caret {
                offset: c.offset as usize,
                selection: c.start as usize..c.end as usize,
            };
            Ok(ActionOutcome {
                edits: r
                    .edits
                    .into_iter()
                    .map(|f| {
                        let edits = f
                            .edits
                            .into_iter()
                            .map(|e| (e.start as usize..e.end as usize, e.text))
                            .collect();
                        (path(&f.path), edits)
                    })
                    .collect(),
                created: r
                    .created
                    .into_iter()
                    .map(|f| (PathBuf::from(f.path), f.text))
                    .collect(),
                carets: r.carets.map(|v| v.iter().map(caret).collect()),
                message: r.message,
            })
        }),
    }
}

/// The file an action's edit names: a file it was given, named as it was
/// given (the interface's paths are strings, so a name that isn't UTF-8
/// reached it changed, and would come back as another file), else `p`
/// from the project's folder.
fn edited_path(e: &oxide_workbench::extensions::ActionEvent, p: &str) -> PathBuf {
    let mut given = e
        .file
        .iter()
        .chain(&e.selected)
        .filter(|g| g.path.to_string_lossy() == p);
    match (given.next(), given.next()) {
        (Some(g), None) => g.path.clone(),
        _ => {
            let p = PathBuf::from(p);
            if p.is_absolute() { p } else { e.root.join(p) }
        }
    }
}

/// An action's event as the interface has it.
fn wit_event(e: &oxide_workbench::extensions::ActionEvent) -> host::ActionEvent {
    use oxide_workbench::extensions::ActionPlace;
    let file = |f: &oxide_workbench::extensions::GivenFile| host::GivenFile {
        path: f.path.to_string_lossy().into_owned(),
        text: f.text.clone(),
    };
    host::ActionEvent {
        place: match e.place {
            ActionPlace::MainMenu => host::ActionPlace::MainMenu,
            ActionPlace::EditorPopup => host::ActionPlace::EditorPopup,
            ActionPlace::ProjectViewPopup => host::ActionPlace::ProjectViewPopup,
            ActionPlace::Generate => host::ActionPlace::Generate,
            ActionPlace::MainToolbar => host::ActionPlace::MainToolbar,
        },
        root: e.root.to_string_lossy().into_owned(),
        file: e.file.as_ref().map(file),
        language: e.language.clone(),
        carets: e
            .carets
            .iter()
            .map(|c| host::Caret {
                offset: c.offset as u32,
                start: c.selection.start as u32,
                end: c.selection.end as u32,
            })
            .collect(),
        selected: e.selected.iter().map(file).collect(),
    }
}

/// An action for a plugin's id.
fn oxide_ui_action(id: &str) -> oxide_ui::kit::Action {
    oxide_ui::kit::Action(std::borrow::Cow::Owned(id.to_string()))
}

/// Whether a fix's edits, sorted by start, can be applied together as
/// the WIT says (each in the original text's coordinates): none overlaps
/// the next, and no two start at one place, since an insertion there
/// before a replacement would be applied to the inserted text instead.
fn edits_apart(edits: &[(std::ops::Range<usize>, String)]) -> bool {
    edits
        .windows(2)
        .all(|w| w[0].0.end <= w[1].0.start && w[0].0.start < w[1].0.start)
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
