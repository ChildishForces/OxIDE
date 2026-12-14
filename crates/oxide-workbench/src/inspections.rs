//! Inspections (D-710), IntelliJ's model over what OxIDE's problems come
//! from:
//!
//! - **What an inspection is:** an id a problem is known by. A language
//!   server's problems map to one through their language's
//!   [`InspectionContribution::id_of`] (Rust: a lint's name, a compiler
//!   error, rust-analyzer's own codes); an inspection OxIDE runs itself
//!   (spelling, a manifest's checks) gives its id with what it finds.
//! - **The catalogue:** every inspection a language, profile or the
//!   platform declares ([`InspectionDef`]), grouped as Settings ▸ Editor
//!   ▸ Inspections lists them.
//! - **Profiles:** [`Profile`]s hold what's changed from the catalogue:
//!   an inspection on or off, its severity; and, as IntelliJ's, its
//!   setting in named scopes (D-735), in order, the first scope holding a
//!   file deciding for it, "everywhere else" the inspection's own (D-724).
//!   The IDE's (Default, and any
//!   made) are kept in the global settings; the project's (Project
//!   Default) in `.oxide/inspections.toml`, shared through version
//!   control, as IntelliJ's `.idea/inspectionProfiles`.
//! - **Severities:** IntelliJ's ([`Level`]): Error, Warning, Weak
//!   Warning, Server Problem, Grammar Error, Typo, No highlighting (fix
//!   available), and the user's own, each with how it's drawn.
//! - **Resolving** ([`Resolver`]): a problem is shown at its profile's
//!   severity, or not at all (its inspection off, or suppressed by a
//!   `noinspection` comment before its statement, function or file).

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use oxide_lsp::{Diagnostic, Severity};
use serde_json::{Value, json};

/// IntelliJ's severities, by the ids its profiles store them under, and
/// the user's own (by name).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    Error,
    Warning,
    WeakWarning,
    ServerProblem,
    GrammarError,
    Typo,
    /// "No highlighting (fix available)": not shown, but ⌥⏎ fixes it.
    Information,
    Custom(String),
}

impl Level {
    pub const STANDARD: [Level; 7] = [
        Level::Error,
        Level::Warning,
        Level::WeakWarning,
        Level::ServerProblem,
        Level::GrammarError,
        Level::Typo,
        Level::Information,
    ];

    /// As profiles store it (IntelliJ's names).
    pub fn id(&self) -> &str {
        match self {
            Level::Error => "ERROR",
            Level::Warning => "WARNING",
            Level::WeakWarning => "WEAK WARNING",
            Level::ServerProblem => "SERVER PROBLEM",
            Level::GrammarError => "GRAMMAR_ERROR",
            Level::Typo => "TYPO",
            Level::Information => "INFORMATION",
            Level::Custom(n) => n,
        }
    }

    pub fn from_id(id: &str) -> Level {
        Level::STANDARD
            .iter()
            .find(|l| l.id() == id)
            .cloned()
            .unwrap_or_else(|| Level::Custom(id.to_string()))
    }

    /// As Settings and ⌥⏎ name it.
    pub fn title(&self) -> &str {
        match self {
            Level::Error => "Error",
            Level::Warning => "Warning",
            Level::WeakWarning => "Weak Warning",
            Level::ServerProblem => "Server Problem",
            Level::GrammarError => "Grammar Error",
            Level::Typo => "Typo",
            Level::Information => "No highlighting (fix available)",
            Level::Custom(n) => n,
        }
    }

    /// A language server's severity as a level.
    pub fn of_lsp(s: Severity) -> Level {
        match s {
            Severity::Error => Level::Error,
            Severity::Warning => Level::Warning,
            Severity::Information => Level::WeakWarning,
            Severity::Hint => Level::Information,
        }
    }

    /// The closest language server severity (what the Problems window
    /// and the commit's Analyze code count by).
    pub fn lsp(&self) -> Severity {
        match self {
            Level::Error => Severity::Error,
            Level::Warning | Level::ServerProblem | Level::Custom(_) => Severity::Warning,
            Level::WeakWarning | Level::GrammarError | Level::Typo => Severity::Information,
            Level::Information => Severity::Hint,
        }
    }

    /// Whether the level is drawn and listed.
    pub fn shown(&self) -> bool {
        *self != Level::Information
    }
}

/// How a user's severity is drawn (IntelliJ's effects).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Wave,
    Underline,
    BoldUnderline,
    Dotted,
    BoldDotted,
    None,
}

impl Effect {
    pub const ALL: [(Effect, &'static str, &'static str); 6] = [
        (Effect::Wave, "wave", "Underwaved"),
        (Effect::Underline, "underline", "Underscored"),
        (Effect::BoldUnderline, "bold_underline", "Bold underscored"),
        (Effect::Dotted, "dotted", "Dotted line"),
        (Effect::BoldDotted, "bold_dotted", "Bold dotted line"),
        (Effect::None, "none", "None"),
    ];

    pub fn id(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|e| e.0 == self)
            .map_or("wave", |e| e.1)
    }

    pub fn from_id(id: &str) -> Effect {
        Self::ALL
            .iter()
            .find(|e| e.1 == id)
            .map_or(Effect::Wave, |e| e.0)
    }

    pub fn editor(self) -> oxide_editor::Effect {
        match self {
            Effect::Wave => oxide_editor::Effect::Wave,
            Effect::Underline => oxide_editor::Effect::Underline,
            Effect::BoldUnderline => oxide_editor::Effect::BoldUnderline,
            Effect::Dotted => oxide_editor::Effect::Dotted,
            Effect::BoldDotted => oxide_editor::Effect::BoldDotted,
            Effect::None => oxide_editor::Effect::None,
        }
    }
}

/// A severity of the user's (IntelliJ's Severities Editor): its name,
/// how it's drawn, and whether it marks the scrollbar.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomSeverity {
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
    pub effect: Effect,
    pub stripe: bool,
}

impl CustomSeverity {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "color": self.color,
            "effect": self.effect.id(),
            "stripe": self.stripe,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            name: v.get("name")?.as_str()?.to_string(),
            color: v
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("#808080")
                .to_string(),
            effect: Effect::from_id(v.get("effect").and_then(Value::as_str).unwrap_or("wave")),
            stripe: v.get("stripe").and_then(Value::as_bool).unwrap_or(true),
        })
    }
}

/// An inspection, as Settings lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectionDef {
    pub id: String,
    pub title: String,
    /// Where it's listed: `["Rust", "Clippy", "Style"]`.
    pub group: Vec<String>,
    /// What it finds (Settings' description pane; Markdown-free text).
    pub description: String,
    /// Its severity to start with.
    pub level: Level,
    /// The server's own severity wins until the profile sets one (a
    /// compiler's lints, whose level the project's attributes choose).
    pub as_reported: bool,
    pub enabled: bool,
    /// Code Cleanup applies its fixes (IntelliJ's cleanup tools).
    pub cleanup: bool,
    /// ⌥⏎ offers "Fix all '…' problems in file": its fixes can be applied
    /// without asking (IntelliJ offers it only for such fixes; a typo's
    /// asks which word, D-717).
    pub batch: bool,
}

impl InspectionDef {
    pub fn new(id: impl Into<String>, title: impl Into<String>, group: &[&str]) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            group: group.iter().map(|s| s.to_string()).collect(),
            description: String::new(),
            level: Level::Warning,
            as_reported: false,
            enabled: true,
            cleanup: false,
            batch: true,
        }
    }
}

/// A way to suppress a problem (⌥⏎'s Suppress for statement, function,
/// module…): its title and the edits (bytes in the file's text).
#[derive(Clone, Debug, PartialEq)]
pub struct Suppression {
    pub title: String,
    pub edits: Vec<(Range<usize>, String)>,
}

/// Where a problem may be suppressed with a comment: a statement, a
/// function, a module (the language's), from the innermost out. `line` is
/// the first line of it (0-based), where a comment above suppresses it;
/// `lines` the lines it covers.
#[derive(Clone, Debug, PartialEq)]
pub struct SuppressScope {
    /// "statement", "function", "module"…
    pub what: &'static str,
    pub line: usize,
    pub lines: Range<usize>,
}

/// What a local inspection run is given.
pub struct LocalRequest<'a> {
    pub path: &'a Path,
    pub text: &'a str,
    /// The project's folder.
    pub root: &'a Path,
    /// Whether an inspection is on in the current profile.
    pub enabled: &'a (dyn Fn(&str) -> bool + Sync),
    /// Look again later: what it was waiting for (a download) came.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// A check couldn't be done (the inspection's id, and why: a plugin's
    /// call failed), so the file isn't counted as clean by a run that
    /// has that inspection on.
    pub failed: &'a (dyn Fn(&str, String) + Sync),
}

/// What a local inspection found: where (bytes), which inspection, what,
/// and its fixes.
#[derive(Clone)]
pub struct Found {
    pub range: Range<usize>,
    pub id: String,
    pub message: String,
    pub fixes: Vec<Fix>,
}

/// A local problem's fix.
#[derive(Clone)]
pub struct Fix {
    pub title: String,
    pub action: FixAction,
}

/// What a fix does.
#[derive(Clone)]
pub enum FixAction {
    /// Edit the file (bytes, in the text inspected).
    Edits(Vec<(Range<usize>, String)>),
    /// Something of the contributor's (save a word to a dictionary); the
    /// file is inspected again after.
    Run(Arc<dyn Fn() + Send + Sync>),
    /// Rename the symbol at the range to this (the language server's
    /// rename: an identifier's typo).
    Rename(Range<usize>, String),
}

/// A language's ways to suppress an inspection (`id`, the text, a byte
/// offset).
pub type SuppressFn = fn(&str, &str, usize) -> Vec<Suppression>;

/// The suppression scopes around each of a text's byte offsets
/// ([`InspectionContribution::scopes`]).
pub type ScopesFn = fn(&str, &[usize]) -> Vec<Vec<SuppressScope>>;

/// Inlay hints a pass gives a file's text: (byte, label), each shown
/// after the text before it (off the UI thread).
pub type LocalHints = Arc<dyn Fn(&LocalRequest) -> Vec<(usize, String)> + Send + Sync>;

/// Inspections OxIDE runs itself on a file's text (off the UI thread).
pub type LocalInspect = Arc<dyn Fn(&LocalRequest) -> Vec<Found> + Send + Sync>;

/// A language's, profile's or the platform's inspections.
#[derive(Clone, Default)]
pub struct InspectionContribution {
    /// The files it's about, by extension and by name (both empty: any).
    pub extensions: Vec<&'static str>,
    pub names: Vec<&'static str>,
    /// Its inspections.
    pub catalogue: Option<fn() -> Vec<InspectionDef>>,
    /// More of them, as data (a plugin's, read from its manifest).
    pub defs: Vec<InspectionDef>,
    /// A language server's problem's inspection, if it's one of these.
    pub id_of: Option<fn(&Diagnostic) -> Option<String>>,
    /// The language's ways to suppress `id` at a byte offset (an
    /// attribute), before the comment ones.
    pub suppress: Option<SuppressFn>,
    /// The statements, functions and modules around each byte offset,
    /// for `noinspection` comments: one parse of the text for them all
    /// (D-715).
    pub scopes: Option<ScopesFn>,
    /// A local pass, and the name its problems go by (their source).
    pub local: Option<(&'static str, LocalInspect)>,
    /// The inspections a pass with no catalogue of its own reports, when
    /// another contribution of its source declares them (Anchor's `.rs`
    /// pass: one of `Anchor.toml`'s). Empty: any of its source's.
    pub reports: Vec<&'static str>,
    /// Hints the files get from the same kind of pass (D-720: a
    /// manifest's versions), run as `local` is.
    pub hints: Option<LocalHints>,
}

impl InspectionContribution {
    pub fn applies(&self, path: &Path) -> bool {
        if self.extensions.is_empty() && self.names.is_empty() {
            return true;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.names.contains(&name) || self.extensions.contains(&ext)
    }
}

/// An inspection's settings in a profile (what differs from the
/// catalogue): everywhere, and in scopes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub enabled: Option<bool>,
    pub level: Option<Level>,
    /// Its settings in named scopes, in order (IntelliJ's per-scope
    /// tool states, D-724): the first scope holding a file decides.
    pub scopes: Vec<ScopedEntry>,
}

/// An inspection's setting in one scope (by the scope's name).
#[derive(Clone, Debug, PartialEq)]
pub struct ScopedEntry {
    pub scope: String,
    pub enabled: bool,
    pub level: Level,
}

impl ScopedEntry {
    fn to_json(&self) -> Value {
        json!({ "scope": self.scope, "enabled": self.enabled, "level": self.level.id() })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            scope: v.get("scope")?.as_str()?.to_string(),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            level: Level::from_id(v.get("level").and_then(Value::as_str).unwrap_or("WARNING")),
        })
    }
}

impl Entry {
    fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.level.is_none() && self.scopes.is_empty()
    }
}

/// An inspection profile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub entries: BTreeMap<String, Entry>,
}

/// The project's profile's name (IntelliJ's).
pub const PROJECT_DEFAULT: &str = "Project Default";
/// The IDE's first profile.
pub const DEFAULT: &str = "Default";
/// The project file holding Project Default.
pub const PROJECT_FILE: &str = ".oxide/inspections.toml";
/// Settings: the IDE's profiles and severities (a table in the global
/// file), the project's choice and its profile (per project).
pub const IDE_KEY: &str = "inspections.ide";
pub const CURRENT_KEY: &str = "inspections.profile";
pub const PROJECT_KEY: &str = "inspections.project";
/// Settings' page.
pub const PAGE: &str = "Editor/Inspections";

impl Profile {
    pub fn named(name: &str) -> Self {
        Self {
            name: name.into(),
            entries: BTreeMap::new(),
        }
    }

    pub fn to_json(&self) -> Value {
        let entries: serde_json::Map<String, Value> = self
            .entries
            .iter()
            .filter(|(_, e)| !e.is_empty())
            .map(|(id, e)| {
                let mut o = serde_json::Map::new();
                if let Some(on) = e.enabled {
                    o.insert("enabled".into(), Value::Bool(on));
                }
                if let Some(l) = &e.level {
                    o.insert("level".into(), Value::from(l.id()));
                }
                if !e.scopes.is_empty() {
                    o.insert(
                        "scopes".into(),
                        Value::Array(e.scopes.iter().map(ScopedEntry::to_json).collect()),
                    );
                }
                (id.clone(), Value::Object(o))
            })
            .collect();
        json!({ "name": self.name, "inspections": entries })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let name = v.get("name")?.as_str()?.to_string();
        let entries = v
            .get("inspections")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(id, e)| {
                        (
                            id.clone(),
                            Entry {
                                enabled: e.get("enabled").and_then(Value::as_bool),
                                level: e.get("level").and_then(Value::as_str).map(Level::from_id),
                                scopes: e
                                    .get("scopes")
                                    .and_then(Value::as_array)
                                    .map(|a| a.iter().filter_map(ScopedEntry::from_json).collect())
                                    .unwrap_or_default(),
                            },
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self { name, entries })
    }

    /// As the project file holds it (TOML).
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# OxIDE's inspection profile for this project (Settings ▸ Editor ▸ Inspections).\n",
        );
        for (id, e) in &self.entries {
            if e.is_empty() {
                continue;
            }
            out.push_str(&format!("\n[inspections.{}]\n", toml_key(id)));
            if let Some(on) = e.enabled {
                out.push_str(&format!("enabled = {on}\n"));
            }
            if let Some(l) = &e.level {
                out.push_str(&format!("level = {:?}\n", l.id()));
            }
            if !e.scopes.is_empty() {
                out.push_str("scopes = [\n");
                for sc in &e.scopes {
                    out.push_str(&format!(
                        "    {{ scope = {:?}, enabled = {}, level = {:?} }},\n",
                        sc.scope,
                        sc.enabled,
                        sc.level.id()
                    ));
                }
                out.push_str("]\n");
            }
        }
        out
    }

    pub fn from_toml(text: &str) -> Option<Self> {
        let table: toml::Table = toml::from_str(text).ok()?;
        let mut v = serde_json::to_value(table).ok()?;
        v["name"] = Value::from(PROJECT_DEFAULT);
        Self::from_json(&v)
    }

    pub fn set_enabled(&mut self, id: &str, on: Option<bool>) {
        self.entries.entry(id.to_string()).or_default().enabled = on;
        self.tidy(id);
    }

    pub fn set_level(&mut self, id: &str, level: Option<Level>) {
        self.entries.entry(id.to_string()).or_default().level = level;
        self.tidy(id);
    }

    fn tidy(&mut self, id: &str) {
        if self.entries.get(id).is_some_and(Entry::is_empty) {
            self.entries.remove(id);
        }
    }

    /// An inspection's settings in scopes, in order.
    pub fn scoped(&self, id: &str) -> &[ScopedEntry] {
        self.entries.get(id).map_or(&[], |e| e.scopes.as_slice())
    }

    /// Change an inspection's settings in scopes (add, remove, reorder,
    /// set), tidied after.
    pub fn edit_scopes(&mut self, id: &str, f: impl FnOnce(&mut Vec<ScopedEntry>)) {
        f(&mut self.entries.entry(id.to_string()).or_default().scopes);
        self.tidy(id);
    }

    /// Whether any inspection has settings in scopes.
    pub fn has_scopes(&self) -> bool {
        self.entries.values().any(|e| !e.scopes.is_empty())
    }
}

fn toml_key(id: &str) -> String {
    if !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        id.to_string()
    } else {
        format!("{id:?}")
    }
}

/// Every profile and severity: the IDE's, the project's, and which is
/// used.
#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    /// The IDE's profiles (Default first).
    pub ide: Vec<Profile>,
    pub project: Profile,
    pub severities: Vec<CustomSeverity>,
    /// The profile used: `Project Default` or an IDE profile's name.
    pub current: String,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            ide: vec![Profile::named(DEFAULT)],
            project: Profile::named(PROJECT_DEFAULT),
            severities: Vec::new(),
            current: PROJECT_DEFAULT.into(),
        }
    }
}

impl Store {
    /// From the settings (the IDE's and the project's values).
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        let mut store = Store::default();
        let ide = s.global_value(IDE_KEY);
        if let Some(list) = ide.get("profiles").and_then(Value::as_array) {
            let profiles: Vec<Profile> = list.iter().filter_map(Profile::from_json).collect();
            if !profiles.is_empty() {
                store.ide = profiles;
            }
        }
        if !store.ide.iter().any(|p| p.name == DEFAULT) {
            store.ide.insert(0, Profile::named(DEFAULT));
        }
        if let Some(list) = ide.get("severities").and_then(Value::as_array) {
            store.severities = list.iter().filter_map(CustomSeverity::from_json).collect();
        }
        let project = s.text(PROJECT_KEY);
        if let Ok(v) = serde_json::from_str::<Value>(&project)
            && let Some(p) = Profile::from_json(&v)
        {
            store.project = p;
            store.project.name = PROJECT_DEFAULT.into();
        }
        let current = s.text(CURRENT_KEY);
        if store.ide.iter().any(|p| p.name == current) {
            store.current = current;
        }
        store
    }

    /// Into the settings (a draft's, or the live ones).
    pub fn write(&self, s: &mut crate::settings::Settings) {
        let ide = json!({
            "profiles": self.ide.iter().map(Profile::to_json).collect::<Vec<_>>(),
            "severities": self.severities.iter().map(CustomSeverity::to_json).collect::<Vec<_>>(),
        });
        let empty =
            self.ide.len() == 1 && self.ide[0].entries.is_empty() && self.severities.is_empty();
        s.set_global_value(IDE_KEY, (!empty).then_some(ide));
        let scope = crate::settings::Scope::Project;
        let project = (!self.project.entries.is_empty()).then(|| {
            Value::from(serde_json::to_string(&self.project.to_json()).unwrap_or_default())
        });
        s.set(PROJECT_KEY, project, scope);
        let current = (self.current != PROJECT_DEFAULT).then(|| Value::from(self.current.clone()));
        s.set(CURRENT_KEY, current, scope);
    }

    /// The profile in use.
    pub fn profile(&self) -> &Profile {
        self.profile_named(&self.current).unwrap_or(&self.project)
    }

    pub fn profile_mut(&mut self) -> &mut Profile {
        let current = self.current.clone();
        if current == PROJECT_DEFAULT {
            return &mut self.project;
        }
        match self.ide.iter().position(|p| p.name == current) {
            Some(i) => &mut self.ide[i],
            None => &mut self.project,
        }
    }

    pub fn profile_named(&self, name: &str) -> Option<&Profile> {
        if name == PROJECT_DEFAULT {
            return Some(&self.project);
        }
        self.ide.iter().find(|p| p.name == name)
    }

    pub fn profile_named_mut(&mut self, name: &str) -> Option<&mut Profile> {
        if name == PROJECT_DEFAULT {
            return Some(&mut self.project);
        }
        self.ide.iter_mut().find(|p| p.name == name)
    }

    /// Every profile's name: the project's first, as IntelliJ lists them.
    pub fn names(&self) -> Vec<String> {
        std::iter::once(PROJECT_DEFAULT.to_string())
            .chain(self.ide.iter().map(|p| p.name.clone()))
            .collect()
    }

    /// Every level: the standard ones, then the user's.
    pub fn levels(&self) -> Vec<Level> {
        Level::STANDARD
            .iter()
            .cloned()
            .chain(
                self.severities
                    .iter()
                    .map(|c| Level::Custom(c.name.clone())),
            )
            .collect()
    }
}

/// Texts longer than this (lines) have their suppression comments' scopes
/// found on a worker (as the syntax thread parses them, D-209).
pub const BIG_TEXT: usize = 5000;

/// A text's suppressor kept: its path, the text's hash, and it.
type KeptSuppressor = (std::path::PathBuf, u64, Arc<Suppressor>);

/// A snapshot of what's needed to resolve problems: the contributions,
/// the catalogue, and the profile in use with its severities. Cheap to
/// share (`Rc`); made again when any of them changes.
#[derive(Clone, Default)]
pub struct Resolver {
    pub contributions: Vec<InspectionContribution>,
    pub defs: HashMap<String, InspectionDef>,
    /// The catalogue in its order.
    pub order: Vec<String>,
    pub profile: Profile,
    pub severities: Vec<CustomSeverity>,
    /// The project's folder and its scopes, matched as the project is
    /// now (D-724: per-scope settings), by name.
    pub root: std::path::PathBuf,
    pub scopes: Vec<crate::scopes::Matcher>,
    /// The last texts' suppressors, by path and the text's hash (D-715):
    /// a text is parsed for its comments once, not each time its problems
    /// are shown.
    suppressors: Arc<std::sync::Mutex<Vec<KeptSuppressor>>>,
    /// Big texts' suppressors being found on a worker (path, hash).
    finding: Arc<std::sync::Mutex<Vec<(std::path::PathBuf, u64)>>>,
}

impl Resolver {
    pub fn new(contributions: Vec<InspectionContribution>, store: &Store) -> Self {
        let mut defs = HashMap::new();
        let mut order = Vec::new();
        for c in &contributions {
            let listed = c.catalogue.map(|f| f()).unwrap_or_default();
            for d in listed.into_iter().chain(c.defs.iter().cloned()) {
                if !defs.contains_key(&d.id) {
                    order.push(d.id.clone());
                    defs.insert(d.id.clone(), d);
                }
            }
        }
        Self {
            contributions,
            defs,
            order,
            profile: store.profile().clone(),
            severities: store.severities.clone(),
            root: std::path::PathBuf::new(),
            scopes: Vec::new(),
            suppressors: Arc::default(),
            finding: Arc::default(),
        }
    }

    /// With the project's scopes (every predefined and named one), for
    /// the profile's settings in scopes (D-724).
    pub fn with_scopes(mut self, root: &Path, facts: Arc<crate::scopes::Facts>) -> Self {
        self.root = root.to_path_buf();
        self.scopes = crate::scopes::PREDEFINED
            .iter()
            .map(|n| n.to_string())
            .chain(facts.named.names().iter().cloned())
            .filter_map(|n| crate::scopes::Matcher::named(&n, facts.clone()))
            .collect();
        self
    }

    /// An inspection's setting in the first of its scopes holding `path`.
    pub fn scoped(&self, id: &str, path: &Path) -> Option<&ScopedEntry> {
        let list = self.profile.scoped(id);
        if list.is_empty() {
            return None;
        }
        let rel = path.strip_prefix(&self.root).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        list.iter().find(|s| {
            self.scopes
                .iter()
                .find(|m| m.name == s.scope)
                .is_some_and(|m| m.matches(&rel))
        })
    }

    /// Which of the profile's scope settings decide for `path`, per
    /// inspection that has any (to tell whether a change of the
    /// project's facts changes anything for a file).
    pub fn scoped_for(&self, path: &Path) -> Vec<(String, Option<usize>)> {
        self.profile
            .entries
            .iter()
            .filter(|(_, e)| !e.scopes.is_empty())
            .map(|(id, e)| {
                let at = self
                    .scoped(id, path)
                    .and_then(|s| e.scopes.iter().position(|x| x == s));
                (id.clone(), at)
            })
            .collect()
    }

    /// Whether an inspection is on for `path` (its scope's setting, else
    /// its own).
    pub fn enabled_in(&self, id: &str, path: &Path) -> bool {
        match self.scoped(id, path) {
            Some(s) => s.enabled,
            None => self.enabled(id),
        }
    }

    /// An inspection's level for `path`, as [`Self::level_of`].
    pub fn level_of_in(&self, id: &str, path: &Path) -> (Level, bool) {
        match self.scoped(id, path) {
            Some(s) => (self.known(s.level.clone()), false),
            None => self.level_of(id),
        }
    }

    /// The catalogue, in order.
    pub fn catalogue(&self) -> Vec<&InspectionDef> {
        self.order
            .iter()
            .filter_map(|id| self.defs.get(id))
            .collect()
    }

    /// A problem's inspection: a local one's own (its code), else the
    /// file's language's mapping, else its code.
    pub fn id_of(&self, path: &Path, d: &Diagnostic) -> Option<String> {
        if let Some(code) = &d.code
            && self.contributions.iter().any(|c| {
                c.local
                    .as_ref()
                    .is_some_and(|(s, _)| d.source.as_deref() == Some(s))
            })
        {
            return Some(code.clone());
        }
        for c in self.contributions.iter().filter(|c| c.applies(path)) {
            if let Some(f) = c.id_of
                && let Some(id) = f(d)
            {
                return Some(id);
            }
        }
        d.code.clone()
    }

    /// Whether an inspection is on.
    pub fn enabled(&self, id: &str) -> bool {
        self.profile
            .entries
            .get(id)
            .and_then(|e| e.enabled)
            .or_else(|| self.defs.get(id).map(|d| d.enabled))
            .unwrap_or(true)
    }

    /// An inspection's level as the profile has it (its catalogue's
    /// otherwise), and whether that's the server's own.
    pub fn level_of(&self, id: &str) -> (Level, bool) {
        if let Some(l) = self.profile.entries.get(id).and_then(|e| e.level.clone()) {
            return (self.known(l), false);
        }
        match self.defs.get(id) {
            Some(d) => (d.level.clone(), d.as_reported),
            None => (Level::Warning, true),
        }
    }

    /// A level the user deleted shows as a warning.
    fn known(&self, l: Level) -> Level {
        match &l {
            Level::Custom(n) if !self.severities.iter().any(|c| &c.name == n) => Level::Warning,
            _ => l,
        }
    }

    /// How a problem shows: its level, or `None` when its inspection is
    /// off.
    pub fn level(&self, path: &Path, d: &Diagnostic) -> Option<Level> {
        let Some(id) = self.id_of(path, d) else {
            return Some(Level::of_lsp(d.severity));
        };
        if !self.enabled_in(&id, path) {
            return None;
        }
        let (level, as_reported) = self.level_of_in(&id, path);
        Some(if as_reported {
            Level::of_lsp(d.severity)
        } else {
            level
        })
    }

    /// How a level is drawn in the editor.
    pub fn look(&self, level: &Level) -> oxide_editor::Look {
        match level {
            Level::Error => oxide_editor::Look::Error,
            Level::Warning | Level::ServerProblem => oxide_editor::Look::Warning,
            Level::WeakWarning | Level::Information => oxide_editor::Look::Weak,
            Level::Typo => oxide_editor::Look::Typo,
            Level::GrammarError => oxide_editor::Look::Grammar,
            Level::Custom(n) => match self.severities.iter().find(|c| &c.name == n) {
                Some(c) => oxide_editor::Look::Custom {
                    color: parse_color(&c.color),
                    effect: c.effect.editor(),
                    stripe: c.stripe,
                },
                None => oxide_editor::Look::Warning,
            },
        }
    }

    /// Ways to suppress a problem of `id` at `offset`: the language's
    /// (attributes), then a `noinspection` comment before each scope
    /// around it, and before the file's first line.
    pub fn suppressions(
        &self,
        path: &Path,
        text: &str,
        offset: usize,
        id: &str,
        comment: Option<&str>,
    ) -> Vec<Suppression> {
        let mut out = Vec::new();
        for c in self.contributions.iter().filter(|c| c.applies(path)) {
            if let Some(f) = c.suppress {
                out.extend(f(id, text, offset));
            }
        }
        let Some(prefix) = comment else {
            return out;
        };
        let mut scopes: Vec<SuppressScope> = self
            .contributions
            .iter()
            .filter(|c| c.applies(path))
            .filter_map(|c| c.scopes)
            .flat_map(|f| f(text, &[offset]).into_iter().flatten())
            .collect();
        scopes.push(SuppressScope {
            what: "file",
            line: 0,
            lines: 0..usize::MAX,
        });
        for s in scopes {
            let at = line_start(text, s.line);
            let indent: String = text[at..]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let title = format!("Suppress for {} with comment", s.what);
            if out.iter().any(|o: &Suppression| o.title == title) {
                continue;
            }
            out.push(Suppression {
                title,
                edits: vec![(at..at, format!("{indent}{prefix} noinspection {id}\n"))],
            });
        }
        out
    }

    /// Whether a `noinspection` comment suppresses `id` at `offset`: on
    /// the line before a scope around it, or the file's first line. One
    /// question; [`Self::suppressor`] answers many with one parse.
    pub fn suppressed(&self, path: &Path, text: &str, offset: usize, id: &str) -> bool {
        let line = text[..offset.min(text.len())].matches('\n').count();
        self.suppressor(path, text, |_| true).suppressed(line, id)
    }

    /// What a text's `noinspection` comments suppress (D-715): the lines
    /// each one's scope covers. Only comments naming an id `wanted` takes
    /// (or `ALL`) are looked at, and the language's scopes for all of
    /// them come from one parse; no comment, no parse.
    pub fn suppressor(&self, path: &Path, text: &str, wanted: impl Fn(&str) -> bool) -> Suppressor {
        let mut out = Suppressor::default();
        if !text.contains("noinspection") {
            return out;
        }
        let comments: Vec<(usize, Vec<String>)> = text
            .lines()
            .enumerate()
            .filter_map(|(i, l)| {
                let names = noinspection_names(l)?;
                names
                    .iter()
                    .any(|n| n == "ALL" || wanted(n))
                    .then_some((i, names))
            })
            .collect();
        if comments.is_empty() {
            return out;
        }
        if let Some((0, names)) = comments.first() {
            out.top = names.clone();
        }
        // The scopes starting on the line after each comment.
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let offsets: Vec<usize> = comments
            .iter()
            .map(|(l, _)| starts.get(l + 1).copied().unwrap_or(text.len()))
            .collect();
        for f in self
            .contributions
            .iter()
            .filter(|c| c.applies(path))
            .filter_map(|c| c.scopes)
        {
            let found = f(text, &offsets);
            for ((line, names), scopes) in comments.iter().zip(found) {
                for s in scopes.into_iter().filter(|s| s.line == line + 1) {
                    out.ranges.push((s.lines, names.clone()));
                }
            }
        }
        out
    }
}

impl Resolver {
    /// [`Self::suppressor`] for a document's text, kept for the next time
    /// the same text's problems are shown. `wanted`: the problems' ids;
    /// when no comment names one (or `ALL`), nothing is parsed. A text of
    /// more than [`BIG_TEXT`] lines is parsed on a worker when `later` is
    /// given, as the syntax thread parses big files (D-715): meanwhile the
    /// path's last suppressor is used, and `later` is called when it's in.
    pub fn suppressor_cached(
        &self,
        path: &Path,
        rope: &ropey::Rope,
        wanted: impl Fn(&str) -> bool,
        later: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Arc<Suppressor> {
        let text = rope.to_string();
        let relevant = text.lines().any(|l| {
            noinspection_names(l).is_some_and(|n| n.iter().any(|w| w == "ALL" || wanted(w)))
        });
        if !relevant {
            return Arc::default();
        }
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            h.finish()
        };
        {
            let cache = self.suppressors.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, _, s)) = cache.iter().find(|(p, h, _)| p == path && *h == hash) {
                return s.clone();
            }
        }
        if let Some(later) = later
            && rope.len_lines() > BIG_TEXT
        {
            let key = (path.to_path_buf(), hash);
            let mut finding = self.finding.lock().unwrap_or_else(|e| e.into_inner());
            if !finding.contains(&key) {
                finding.push(key.clone());
                let me = self.clone();
                let k = key.clone();
                let started = std::thread::Builder::new()
                    .name("suppressions".into())
                    .spawn(move || {
                        let s = Arc::new(me.suppressor(&k.0, &text, |_| true));
                        me.keep_suppressor(&k.0, k.1, s);
                        me.finding
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .retain(|x| *x != k);
                        later();
                    });
                // No worker: nothing is finding them, so a later ask can
                // start one (or find them itself).
                if started.is_err() {
                    finding.retain(|x| *x != key);
                }
            }
            // The last one for the file, its lines maybe moved a little.
            let cache = self.suppressors.lock().unwrap_or_else(|e| e.into_inner());
            return cache
                .iter()
                .find(|(p, ..)| p == path)
                .map(|(.., s)| s.clone())
                .unwrap_or_default();
        }
        let s = Arc::new(self.suppressor(path, &text, |_| true));
        self.keep_suppressor(path, hash, s.clone());
        s
    }

    /// [`Self::suppressor_cached`], but only one found for this very text:
    /// for what changes the text (Fix All, Code Cleanup), which mustn't go
    /// by an older text's. A big text's are found on a worker, started
    /// here with `later`: `None` until they're in.
    pub fn suppressor_exact(
        &self,
        path: &Path,
        rope: &ropey::Rope,
        wanted: impl Fn(&str) -> bool + Copy,
        later: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Option<Arc<Suppressor>> {
        if rope.len_lines() <= BIG_TEXT || later.is_none() {
            return Some(self.suppressor_cached(path, rope, wanted, None));
        }
        let text = rope.to_string();
        let relevant = text.lines().any(|l| {
            noinspection_names(l).is_some_and(|n| n.iter().any(|w| w == "ALL" || wanted(w)))
        });
        if !relevant {
            return Some(Arc::default());
        }
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            h.finish()
        };
        let cache = self.suppressors.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, s)) = cache.iter().find(|(p, h, _)| p == path && *h == hash) {
            return Some(s.clone());
        }
        drop(cache);
        // Starts the worker (once for this text).
        self.suppressor_cached(path, rope, wanted, later);
        if self.finding_suppressions_of(path, hash) {
            return None;
        }
        // It couldn't start (or already finished): found here, so what
        // asked doesn't wait for a worker that isn't there.
        let cache = self.suppressors.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, s)) = cache.iter().find(|(p, h, _)| p == path && *h == hash) {
            return Some(s.clone());
        }
        drop(cache);
        let s = Arc::new(self.suppressor(path, &text, |_| true));
        self.keep_suppressor(path, hash, s.clone());
        Some(s)
    }

    /// Whether a worker is finding the suppressions of `path` with this
    /// text (its hash).
    fn finding_suppressions_of(&self, path: &Path, hash: u64) -> bool {
        self.finding
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(p, h)| p == path && *h == hash)
    }

    /// Whether a worker is finding `path`'s suppressions.
    pub fn finding_suppressions(&self, path: &Path) -> bool {
        self.finding
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(p, _)| p == path)
    }

    fn keep_suppressor(&self, path: &Path, hash: u64, s: Arc<Suppressor>) {
        let mut cache = self.suppressors.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|(p, ..)| p != path);
        if cache.len() >= 16 {
            cache.remove(0);
        }
        cache.push((path.to_path_buf(), hash, s));
    }
}

/// Whether `rope` has `needle` (ASCII) anywhere, across its chunks' seams
/// too: a chunk ends where the storage does, not where words do. No copy
/// of the text is made.
pub fn rope_contains(rope: &ropey::Rope, needle: &str) -> bool {
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    let keep = n.len() - 1;
    let mut tail: Vec<u8> = Vec::with_capacity(keep * 2);
    for c in rope.chunks() {
        if c.contains(needle) {
            return true;
        }
        let b = c.as_bytes();
        let mut seam = tail.clone();
        seam.extend_from_slice(&b[..b.len().min(keep)]);
        if seam.windows(n.len()).any(|w| w == n) {
            return true;
        }
        tail.extend_from_slice(&b[b.len().saturating_sub(keep)..]);
        let drop = tail.len().saturating_sub(keep);
        tail.drain(..drop);
    }
    false
}

/// The ids a `noinspection` comment on a line names, if it has one.
fn noinspection_names(line: &str) -> Option<Vec<String>> {
    let (_, rest) = line.split_once("noinspection")?;
    Some(
        rest.split(|c: char| c == ',' || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// What a text's `noinspection` comments suppress (D-715): the ids the
/// file's first line names, and the lines (0-based) of each scope a
/// comment is before, with the ids it names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suppressor {
    pub top: Vec<String>,
    pub ranges: Vec<(Range<usize>, Vec<String>)>,
}

impl Suppressor {
    /// Whether a problem of `id` on `line` is suppressed.
    pub fn suppressed(&self, line: usize, id: &str) -> bool {
        let names = |n: &[String]| n.iter().any(|w| w == id || w == "ALL");
        names(&self.top)
            || self
                .ranges
                .iter()
                .any(|(r, n)| r.contains(&line) && names(n))
    }

    pub fn is_empty(&self) -> bool {
        self.top.is_empty() && self.ranges.is_empty()
    }
}

/// `#RRGGBB` as a colour (grey if it isn't one).
pub fn parse_color(hex: &str) -> oxide_render::Color {
    let v = u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).unwrap_or(0x808080);
    oxide_render::Color::hex(v)
}

/// The platform's own inspections (spelling joins them).
pub fn builtin() -> Vec<InspectionContribution> {
    // AI agents' instruction files (S23).
    vec![crate::agent_files::contribution()]
}

/// The byte where a line starts (the text's end past the last).
pub fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line - 1)
        .map_or(text.len(), |(i, _)| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A marker is found wherever the rope's chunks split it, and only
    /// where it is (the review's probe: 970 spaces put the seam inside).
    #[test]
    fn rope_contains_finds_a_marker_across_chunks() {
        for spaces in [0, 969, 970, 971, 1500, 3000] {
            let text = format!(
                "// {}noinspection ALL{}\n// TODO\n",
                " ".repeat(spaces),
                " ".repeat(4096)
            );
            let rope = ropey::Rope::from_str(&text);
            assert!(rope_contains(&rope, "noinspection"), "{spaces}");
            assert!(!rope_contains(&rope, "noinspections"), "{spaces}");
        }
        let split = (0..4000)
            .map(|k| {
                format!(
                    "// {}noinspection ALL\n{}",
                    " ".repeat(k),
                    "x\n".repeat(2000)
                )
            })
            .find(|t| {
                !ropey::Rope::from_str(t)
                    .chunks()
                    .any(|c| c.contains("noinspection"))
            })
            .expect("a split marker");
        assert!(rope_contains(
            &ropey::Rope::from_str(&split),
            "noinspection"
        ));
        assert!(!rope_contains(
            &ropey::Rope::from_str("noinspectio"),
            "noinspection"
        ));
    }

    fn diag(code: &str, severity: Severity) -> Diagnostic {
        Diagnostic {
            range: oxide_lsp::Range {
                start: oxide_lsp::Position {
                    line: 0,
                    character: 0,
                },
                end: oxide_lsp::Position {
                    line: 0,
                    character: 1,
                },
            },
            severity,
            message: "m".into(),
            code: Some(code.into()),
            source: Some("rustc".into()),
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        }
    }

    fn catalogue() -> Vec<InspectionDef> {
        vec![
            InspectionDef {
                as_reported: true,
                ..InspectionDef::new("unused_variables", "Unused variables", &["Rust", "Lints"])
            },
            InspectionDef {
                level: Level::Typo,
                ..InspectionDef::new("typo", "Typo", &["Proofreading"])
            },
        ]
    }

    fn scopes(_: &str, offsets: &[usize]) -> Vec<Vec<SuppressScope>> {
        offsets
            .iter()
            .map(|_| {
                vec![SuppressScope {
                    what: "statement",
                    line: 2,
                    lines: 2..3,
                }]
            })
            .collect()
    }

    #[test]
    fn profiles_turn_off_and_change_levels() {
        let c = InspectionContribution {
            catalogue: Some(catalogue),
            ..Default::default()
        };
        let mut store = Store::default();
        let r = Resolver::new(vec![c.clone()], &store);
        let p = Path::new("a.rs");
        // As reported until the profile says.
        assert_eq!(
            r.level(p, &diag("unused_variables", Severity::Error)),
            Some(Level::Error)
        );
        store
            .profile_mut()
            .set_level("unused_variables", Some(Level::WeakWarning));
        let r = Resolver::new(vec![c.clone()], &store);
        assert_eq!(
            r.level(p, &diag("unused_variables", Severity::Error)),
            Some(Level::WeakWarning)
        );
        store
            .profile_mut()
            .set_enabled("unused_variables", Some(false));
        let r = Resolver::new(vec![c], &store);
        assert_eq!(r.level(p, &diag("unused_variables", Severity::Error)), None);
        // Unknown codes keep their own.
        assert_eq!(
            r.level(p, &diag("E0308", Severity::Error)),
            Some(Level::Error)
        );
    }

    #[test]
    fn stores_round_trip_through_settings_and_toml() {
        let mut store = Store::default();
        store.project.set_enabled("clippy::len_zero", Some(false));
        store.project.set_level("typo", Some(Level::WeakWarning));
        store.severities.push(CustomSeverity {
            name: "Style".into(),
            color: "#55AAFF".into(),
            effect: Effect::Dotted,
            stripe: false,
        });
        store.ide.push(Profile::named("Strict"));
        store.ide[1].set_level("x", Some(Level::Custom("Style".into())));
        store.current = "Strict".into();
        let mut s = crate::settings::Settings::new(vec![
            crate::settings::SettingDef::text(CURRENT_KEY, "Profile", PAGE, "").per_project(),
            crate::settings::SettingDef::text(PROJECT_KEY, "Project", PAGE, "").per_project(),
        ]);
        store.write(&mut s);
        assert_eq!(Store::from_settings(&s), store);
        let toml = store.project.to_toml();
        assert!(
            toml.contains("[inspections.\"clippy::len_zero\"]"),
            "{toml}"
        );
        assert_eq!(Profile::from_toml(&toml), Some(store.project.clone()));
    }

    /// D-724: an inspection's settings in scopes, in order; the first
    /// holding the file decides, else its own; kept through settings and
    /// the project's file.
    #[test]
    fn settings_in_scopes_decide_for_their_files() {
        let c = InspectionContribution {
            catalogue: Some(catalogue),
            ..Default::default()
        };
        let mut store = Store::default();
        store.project.edit_scopes("typo", |s| {
            s.push(ScopedEntry {
                scope: "Docs".into(),
                enabled: false,
                level: Level::Typo,
            });
            s.push(ScopedEntry {
                scope: crate::scopes::TESTS.into(),
                enabled: true,
                level: Level::Error,
            });
        });
        let facts = Arc::new(crate::scopes::Facts {
            roots: vec![("tests".into(), oxide_ui::tree::FolderKind::TestSources)],
            named: crate::scopes::parse_all(&[crate::scopes::ScopeDef {
                name: "Docs".into(),
                pattern: "file:docs//*".into(),
                shared: true,
            }]),
            ..Default::default()
        });
        let root = Path::new("/p");
        let r = Resolver::new(vec![c], &store).with_scopes(root, facts);
        let d = |code: &str| diag(code, Severity::Information);
        assert_eq!(r.level(Path::new("/p/docs/a.md"), &d("typo")), None);
        assert_eq!(
            r.level(Path::new("/p/tests/t.rs"), &d("typo")),
            Some(Level::Error)
        );
        assert_eq!(
            r.level(Path::new("/p/src/a.rs"), &d("typo")),
            Some(Level::Typo)
        );
        assert!(!r.enabled_in("typo", Path::new("/p/docs/a.md")));
        assert!(r.enabled_in("typo", Path::new("/p/src/a.rs")));
        // Round trips.
        let mut s = crate::settings::Settings::new(vec![
            crate::settings::SettingDef::text(CURRENT_KEY, "Profile", PAGE, "").per_project(),
            crate::settings::SettingDef::text(PROJECT_KEY, "Project", PAGE, "").per_project(),
        ]);
        store.write(&mut s);
        assert_eq!(Store::from_settings(&s), store);
        let toml = store.project.to_toml();
        assert_eq!(
            Profile::from_toml(&toml),
            Some(store.project.clone()),
            "{toml}"
        );
        // Emptied: gone.
        store.project.edit_scopes("typo", Vec::clear);
        assert!(store.project.entries.is_empty());
    }

    /// Inspections given as data (a plugin's) join the catalogue as
    /// those listed by a function do: their level applies, the profile
    /// turns them off, and `noinspection` suppresses them.
    #[test]
    fn inspections_given_as_data_join_the_catalogue() {
        let mut def = InspectionDef::new("plugin.p.todo", "TODO comment", &["Plugins", "P"]);
        def.level = Level::WeakWarning;
        let c = InspectionContribution {
            extensions: vec!["rs"],
            defs: vec![def],
            local: Some(("TODO comment", Arc::new(|_: &LocalRequest| Vec::new()))),
            ..Default::default()
        };
        let p = Path::new("a.rs");
        let d = Diagnostic {
            range: oxide_lsp::Range {
                start: oxide_lsp::Position {
                    line: 1,
                    character: 0,
                },
                end: oxide_lsp::Position {
                    line: 1,
                    character: 1,
                },
            },
            severity: Severity::Information,
            message: "TODO".into(),
            code: Some("plugin.p.todo".into()),
            source: Some("TODO comment".into()),
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        };
        let r = Resolver::new(vec![c.clone()], &Store::default());
        assert!(r.catalogue().iter().any(|d| d.id == "plugin.p.todo"));
        assert_eq!(r.level(p, &d), Some(Level::WeakWarning));
        assert!(r.suppressed(
            p,
            "// noinspection plugin.p.todo
x
",
            31,
            "plugin.p.todo"
        ));
        let mut store = Store::default();
        store.project.entries.insert(
            "plugin.p.todo".into(),
            Entry {
                enabled: Some(false),
                ..Entry::default()
            },
        );
        let r = Resolver::new(vec![c], &store);
        assert_eq!(r.level(p, &d), None, "turned off in the profile");
    }

    #[test]
    fn comments_suppress_before_a_scope_or_at_the_top() {
        let c = InspectionContribution {
            scopes: Some(scopes),
            ..Default::default()
        };
        let r = Resolver::new(vec![c], &Store::default());
        let p = Path::new("a.rs");
        let text = "fn f() {\n    // noinspection typo\n    let x = 1;\n}\n";
        let at = text.find("    let").unwrap();
        assert!(r.suppressed(p, text, at, "typo"));
        assert!(!r.suppressed(p, text, at, "other"));
        // Not the lines outside the scope.
        assert!(!r.suppressed(p, text, 0, "typo"));
        let top = "// noinspection ALL\nfn f() {}\n";
        assert!(r.suppressed(p, top, 12, "anything"));
        let s = r.suppressions(p, "a\nb\n    let x = 1;\n", 10, "typo", Some("//"));
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].title, "Suppress for statement with comment");
        assert_eq!(
            s[0].edits,
            vec![(4..4, "    // noinspection typo\n".into())]
        );
        assert_eq!(s[1].edits, vec![(0..0, "// noinspection typo\n".into())]);
    }
}
