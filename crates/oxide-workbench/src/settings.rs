//! Settings (ADR 0008, D-159/D-160): declared once, stored in a readable
//! `settings.toml` (global) and the project's remembered state (project
//! overrides), read typed, and applied when they change.
//!
//! - **Declared:** a [`SettingDef`] per setting: its key (`editor.minimap`,
//!   the file's dotted path), title, help, page in the Settings dialog,
//!   kind and default, and whether a project may override it. The
//!   platform declares its own ([`platform`]); languages and profiles add
//!   theirs through their contributions.
//! - **Stored:** only values that differ from the default, as nested TOML
//!   tables (`[editor]` `minimap = false`). The file may be edited by hand:
//!   it's reloaded when it changes on disk ([`Settings::reload_if_changed`]).
//! - **Read:** a project value wins over the global one, which wins over
//!   the default. [`Settings::version`] changes with every change, so
//!   consumers apply settings when it moves.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

/// What kind of value a setting holds (and how the dialog edits it).
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    Int {
        min: i64,
        max: i64,
    },
    Text,
    /// One of these (value, label).
    Choice(Vec<(&'static str, &'static str)>),
    /// One of the (value, label) pairs this finds when the page is shown
    /// (installed toolchains, D-331). Any value is kept: one no longer
    /// found shows as missing rather than being dropped.
    Computed(Options),
    /// Read-only text worked out when the page is shown (D-754: the
    /// toolchain's version); never stored.
    Info(Info),
    /// A button, titled as the setting, performing an action (D-754:
    /// Install Rustup); never stored.
    Button(oxide_ui::kit::Action),
    /// A list of strings, edited as IntelliJ's lists with + and − (D-782:
    /// Trusted Locations): folders, or free text. Stored as an array; a
    /// `;`-separated text value (as such settings were written before) is
    /// read as its parts.
    List(oxide_ui::kit::widgets::ListItems),
    /// Text worked out from the page's values as they're edited, shown in
    /// the editor's font (S22: a code style's preview); never stored.
    Preview(Preview),
}

/// Whether a kind's value is stored (not text worked out, a button).
fn is_stored(k: &Kind) -> bool {
    !matches!(k, Kind::Info(_) | Kind::Button(_) | Kind::Preview(_))
}

/// Works out a [`Kind::Preview`]'s text from the settings being edited
/// (the dialog's draft) and the project's folder. Runs on the UI thread
/// when a value changes: it must be quick.
#[derive(Clone, Copy, Debug)]
pub struct Preview(pub fn(&Settings, Option<&Path>) -> String);

impl PartialEq for Preview {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// Works out a [`Kind::Info`] setting's text, given the project's folder
/// if one is open. Must not wait on anything (it runs as the page draws).
#[derive(Clone, Copy, Debug)]
pub struct Info(pub fn(Option<&Path>) -> String);

impl PartialEq for Info {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// Finds a [`Kind::Computed`] setting's (value, label) pairs, given the
/// project's folder if one is open (its Xcode projects, D-336).
#[derive(Clone, Copy, Debug)]
pub struct Options(pub fn(Option<&Path>) -> Vec<(String, String)>);

impl PartialEq for Options {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// A setting, as declared by the platform, a language or a profile.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingDef {
    /// The file's dotted path, e.g. `editor.minimap`.
    pub key: &'static str,
    pub title: &'static str,
    /// A sentence under it in the dialog (may be empty).
    pub help: &'static str,
    /// Its page: a path in the dialog's tree, e.g. `Editor/General`.
    pub page: &'static str,
    pub kind: Kind,
    pub default: Value,
    /// A project may override it (indent, checks…).
    pub project: bool,
    /// Its section on the page (a titled separator, OpenIDEA's; empty:
    /// before the titled ones; D-324).
    pub section: &'static str,
    /// Its choices are font families (D-1143): each shown in its own in
    /// the list, the default (the empty value) in this one.
    pub fonts: Option<&'static str>,
}

impl SettingDef {
    pub fn bool(key: &'static str, title: &'static str, page: &'static str, default: bool) -> Self {
        Self {
            key,
            title,
            help: "",
            page,
            kind: Kind::Bool,
            default: Value::Bool(default),
            project: false,
            section: "",
            fonts: None,
        }
    }

    pub fn int(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        default: i64,
        min: i64,
        max: i64,
    ) -> Self {
        Self {
            key,
            title,
            help: "",
            page,
            kind: Kind::Int { min, max },
            default: Value::from(default),
            project: false,
            section: "",
            fonts: None,
        }
    }

    pub fn text(key: &'static str, title: &'static str, page: &'static str, default: &str) -> Self {
        Self {
            key,
            title,
            help: "",
            page,
            kind: Kind::Text,
            default: Value::from(default),
            project: false,
            section: "",
            fonts: None,
        }
    }

    pub fn choice(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        options: &[(&'static str, &'static str)],
        default: &'static str,
    ) -> Self {
        Self {
            key,
            title,
            help: "",
            page,
            kind: Kind::Choice(options.to_vec()),
            default: Value::from(default),
            project: false,
            section: "",
            fonts: None,
        }
    }

    /// A choice among options found when the Settings page is shown
    /// ([`Kind::Computed`], D-331).
    pub fn choice_with(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        options: fn(Option<&Path>) -> Vec<(String, String)>,
        default: &'static str,
    ) -> Self {
        Self {
            kind: Kind::Computed(Options(options)),
            ..Self::text(key, title, page, default)
        }
    }

    /// Read-only text on its page (D-754).
    pub fn info(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        text: fn(Option<&Path>) -> String,
    ) -> Self {
        Self {
            kind: Kind::Info(Info(text)),
            ..Self::text(key, title, page, "")
        }
    }

    /// A list of folders or text on its page, edited with + and −
    /// ([`Kind::List`], D-782); empty by default.
    pub fn list(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        items: oxide_ui::kit::widgets::ListItems,
    ) -> Self {
        Self {
            kind: Kind::List(items),
            default: Value::Array(Vec::new()),
            ..Self::text(key, title, page, "")
        }
    }

    /// A preview of the page's values (S22), worked out as they change.
    pub fn preview(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        text: fn(&Settings, Option<&Path>) -> String,
    ) -> Self {
        Self {
            kind: Kind::Preview(Preview(text)),
            ..Self::text(key, title, page, "")
        }
    }

    /// A button on its page performing `action` (D-754).
    pub fn button(
        key: &'static str,
        title: &'static str,
        page: &'static str,
        action: oxide_ui::kit::Action,
    ) -> Self {
        Self {
            kind: Kind::Button(action),
            ..Self::text(key, title, page, "")
        }
    }

    /// Its choices are font families, each shown in its own in the list;
    /// the default's is `default` (D-1143).
    pub fn fonts(mut self, default: &'static str) -> Self {
        self.fonts = Some(default);
        self
    }

    pub fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    /// A project may override it.
    pub fn per_project(mut self) -> Self {
        self.project = true;
        self
    }

    /// Put it in a section of its page (D-324).
    pub fn section(mut self, section: &'static str) -> Self {
        self.section = section;
        self
    }

    /// `v` made valid for this setting: the right type, clamped, one of
    /// the choices; else `None`.
    pub fn check(&self, v: &Value) -> Option<Value> {
        match (&self.kind, v) {
            (Kind::Bool, Value::Bool(_)) => Some(v.clone()),
            (Kind::Int { min, max }, Value::Number(n)) => {
                Some(Value::from(n.as_i64()?.clamp(*min, *max)))
            }
            (Kind::Text, Value::String(_)) => Some(v.clone()),
            (Kind::Choice(opts), Value::String(s)) => {
                opts.iter().any(|(o, _)| o == s).then(|| v.clone())
            }
            (Kind::Computed(_), Value::String(s)) => (!s.is_empty()).then(|| v.clone()),
            (Kind::List(_), Value::Array(_) | Value::String(_)) => Some(Value::from(list_items(v))),
            _ => None,
        }
    }
}

/// A list setting's items in `v`: an array's strings, or a text's parts
/// between `;` and line breaks (the value before D-782), trimmed, the
/// empty and repeated ones dropped.
pub fn list_items(v: &Value) -> Vec<String> {
    let parts: Vec<String> = match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Value::String(s) => s.split([';', '\n']).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        let p = p.trim();
        if !p.is_empty() && !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// Where a value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project,
}

#[derive(Clone)]
pub struct Settings {
    defs: Vec<SettingDef>,
    global: BTreeMap<String, Value>,
    project: BTreeMap<String, Value>,
    /// The global file, and its modification time when last read or
    /// written.
    file: Option<PathBuf>,
    stamp: Option<SystemTime>,
    version: u64,
    /// Keys in the file that nothing declares (kept, so a newer setting
    /// survives an older OxIDE writing the file).
    unknown: BTreeMap<String, Value>,
    /// The last error reading the file, to show once.
    pub error: Option<String>,
    /// The project's folder, if one is open (computed choices read it).
    root: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new(platform())
    }
}

/// `table` flattened to dotted keys (`[editor] minimap` → `editor.minimap`).
fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, Value>) {
    match v {
        Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        _ => {
            out.insert(prefix.to_string(), v.clone());
        }
    }
}

/// Dotted keys back to nested tables.
fn nest(values: &BTreeMap<String, Value>) -> Value {
    let mut root = serde_json::Map::new();
    for (k, v) in values {
        let mut parts: Vec<&str> = k.split('.').collect();
        let last = parts.pop().unwrap_or("");
        let mut table = &mut root;
        for p in parts {
            let entry = table
                .entry(p.to_string())
                .or_insert_with(|| Value::Object(Default::default()));
            if !entry.is_object() {
                *entry = Value::Object(Default::default());
            }
            table = entry.as_object_mut().unwrap();
        }
        table.insert(last.to_string(), v.clone());
    }
    Value::Object(root)
}

/// The keymap's overrides live under `keymap` (an action id → its
/// keystrokes), not as declared settings (D-162).
const KEYMAP: &str = "keymap.";

impl Settings {
    pub fn new(mut defs: Vec<SettingDef>) -> Self {
        // In the UI's language (S21): what the Settings dialog shows.
        if oxide_ui::i18n::language() != "en" {
            for d in &mut defs {
                d.title = oxide_ui::i18n::tr_static(d.title);
                d.help = oxide_ui::i18n::tr_static(d.help);
                d.section = oxide_ui::i18n::tr_static(d.section);
            }
        }
        Self {
            defs,
            global: BTreeMap::new(),
            project: BTreeMap::new(),
            file: None,
            stamp: None,
            version: 1,
            unknown: BTreeMap::new(),
            error: None,
            root: None,
        }
    }

    /// The project these settings are for.
    pub fn set_root(&mut self, root: Option<PathBuf>) {
        self.root = root;
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Add declarations (languages' and profiles'); values already read
    /// for them become theirs.
    pub fn declare(&mut self, defs: Vec<SettingDef>) {
        for d in defs {
            if self.defs.iter().any(|x| x.key == d.key) {
                continue;
            }
            if let Some(v) = self.unknown.remove(d.key)
                && let Some(v) = d.check(&v)
            {
                self.global.insert(d.key.to_string(), v);
            }
            self.defs.push(d);
        }
        self.version += 1;
    }

    /// Take these settings' declarations away (their profile switched off,
    /// D-345): they leave the Settings window; their values stay, for when
    /// they're declared again.
    pub fn undeclare(&mut self, keys: &[&str]) {
        let before = self.defs.len();
        self.defs.retain(|d| !keys.contains(&d.key));
        if self.defs.len() != before {
            self.version += 1;
        }
    }

    pub fn defs(&self) -> &[SettingDef] {
        &self.defs
    }

    pub fn def(&self, key: &str) -> Option<&SettingDef> {
        self.defs.iter().find(|d| d.key == key)
    }

    /// Changes with every change: apply settings when it moves.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The value in effect: the project's, else the global one, else the
    /// default (`Null` for an undeclared key).
    pub fn get(&self, key: &str) -> Value {
        if let Some(v) = self.project.get(key) {
            return v.clone();
        }
        if let Some(v) = self.global.get(key) {
            return v.clone();
        }
        self.def(key).map_or(Value::Null, |d| d.default.clone())
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }

    pub fn int(&self, key: &str) -> i64 {
        self.get(key).as_i64().unwrap_or(0)
    }

    pub fn text(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or("").to_string()
    }

    /// A list setting's items ([`Kind::List`], D-782).
    pub fn list(&self, key: &str) -> Vec<String> {
        list_items(&self.get(key))
    }

    /// Every value set in `scope` (Collect Logs and Diagnostic Data).
    pub fn values_in(&self, scope: Scope) -> Vec<(String, Value)> {
        let m = match scope {
            Scope::Global => &self.global,
            Scope::Project => &self.project,
        };
        m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The value set in `scope`, if any (not inherited).
    pub fn get_in(&self, key: &str, scope: Scope) -> Option<Value> {
        match scope {
            Scope::Global => self.global.get(key).cloned(),
            Scope::Project => self.project.get(key).cloned(),
        }
    }

    /// Set (or, with `None`, clear) `key` in `scope`. A global value equal
    /// to the default is cleared; an invalid one is ignored. Returns
    /// whether anything changed.
    pub fn set(&mut self, key: &str, value: Option<Value>, scope: Scope) -> bool {
        let Some(def) = self.def(key) else {
            return false;
        };
        if scope == Scope::Project && !def.project {
            return false;
        }
        let value = match value {
            Some(v) => match def.check(&v) {
                Some(v) => Some(v),
                None => return false,
            },
            None => None,
        };
        let value = value.filter(|v| scope == Scope::Project || *v != def.default);
        let map = match scope {
            Scope::Global => &mut self.global,
            Scope::Project => &mut self.project,
        };
        let changed = match value {
            Some(v) => map.insert(key.to_string(), v.clone()) != Some(v),
            None => map.remove(key).is_some(),
        };
        if changed {
            self.version += 1;
        }
        changed
    }

    /// The keymap's overrides: action id → keystrokes (empty: unbound).
    pub fn keymap(&self) -> BTreeMap<String, Vec<String>> {
        self.global
            .iter()
            .chain(&self.unknown)
            .filter_map(|(k, v)| {
                let action = k.strip_prefix(KEYMAP)?;
                let keys = v
                    .as_array()?
                    .iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect();
                Some((action.to_string(), keys))
            })
            .collect()
    }

    /// Replace the keymap's overrides.
    pub fn set_keymap(&mut self, overrides: BTreeMap<String, Vec<String>>) {
        self.global.retain(|k, _| !k.starts_with(KEYMAP));
        self.unknown.retain(|k, _| !k.starts_with(KEYMAP));
        for (action, keys) in overrides {
            self.global.insert(
                format!("{KEYMAP}{action}"),
                Value::Array(keys.into_iter().map(Value::from).collect()),
            );
        }
        self.version += 1;
    }

    /// A table of the global file's that no setting declares (the
    /// inspection profiles, D-710): its keys nested again; `Null` when
    /// there's none.
    pub fn global_value(&self, key: &str) -> Value {
        let under = format!("{key}.");
        let found: BTreeMap<String, Value> = self
            .unknown
            .iter()
            .chain(&self.global)
            .filter_map(|(k, v)| {
                if k == key {
                    return Some((String::new(), v.clone()));
                }
                k.strip_prefix(&under).map(|r| (r.to_string(), v.clone()))
            })
            .collect();
        match found.get("") {
            Some(v) => v.clone(),
            None if found.is_empty() => Value::Null,
            None => nest(&found),
        }
    }

    /// Replace it (`None`: remove it).
    pub fn set_global_value(&mut self, key: &str, value: Option<Value>) {
        let under = format!("{key}.");
        let before = self.global_value(key);
        self.unknown
            .retain(|k, _| k != key && !k.starts_with(&under));
        self.global
            .retain(|k, _| k != key && !k.starts_with(&under));
        if let Some(v) = &value {
            let mut flat = BTreeMap::new();
            flatten(key, v, &mut flat);
            self.global.extend(flat);
        }
        if before != value.unwrap_or(Value::Null) {
            self.version += 1;
        }
    }

    /// The user's live templates and changes to the built-in ones
    /// (D-627; `live_templates::from_json` reads them).
    pub fn live_templates(&self) -> Value {
        self.global
            .get(crate::live_templates::SETTINGS_KEY)
            .or_else(|| self.unknown.get(crate::live_templates::SETTINGS_KEY))
            .cloned()
            .unwrap_or(Value::Array(Vec::new()))
    }

    /// Replace them (an empty list: none).
    pub fn set_live_templates(&mut self, entries: Value) {
        let key = crate::live_templates::SETTINGS_KEY;
        self.unknown.remove(key);
        if entries.as_array().is_some_and(|a| a.is_empty()) {
            self.global.remove(key);
        } else {
            self.global.insert(key.to_string(), entries);
        }
        self.version += 1;
    }

    /// Whether `other` holds different values (global or project, keymap
    /// included): the Settings window's Apply (D-324).
    pub fn differs(&self, other: &Settings) -> bool {
        self.global != other.global || self.project != other.project
    }

    /// Whether any setting on `page` (or under it) differs from `other`'s
    /// (the tree's edited pages; the header's Reset).
    pub fn page_differs(&self, other: &Settings, page: &str) -> bool {
        let under = format!("{page}/");
        self.defs
            .iter()
            .filter(|d| d.page == page || d.page.starts_with(&under))
            .any(|d| {
                self.global.get(d.key) != other.global.get(d.key)
                    || self.project.get(d.key) != other.project.get(d.key)
            })
    }

    /// Put back `other`'s values for the settings on `page` (Reset).
    /// IntelliJ's Copy to Project / Copy to IDE (S22): a page's values a
    /// project can have, as `from` has them (a project's inherited ones
    /// included), set in the other scope.
    pub fn copy_page(&mut self, page: &str, from: Scope) {
        let keys: Vec<&'static str> = self
            .defs
            .iter()
            .filter(|d| d.page == page && d.project && is_stored(&d.kind))
            .map(|d| d.key)
            .collect();
        for k in keys {
            let v = match from {
                Scope::Project => self
                    .get_in(k, Scope::Project)
                    .or_else(|| self.get_in(k, Scope::Global)),
                Scope::Global => self.get_in(k, Scope::Global),
            };
            let to = match from {
                Scope::Project => Scope::Global,
                Scope::Global => Scope::Project,
            };
            let v = v.or_else(|| self.def(k).map(|d| d.default.clone()));
            self.set(k, v, to);
        }
    }

    pub fn reset_page(&mut self, other: &Settings, page: &str) {
        let keys: Vec<&'static str> = self
            .defs
            .iter()
            .filter(|d| d.page == page)
            .map(|d| d.key)
            .collect();
        for k in keys {
            for (mine, theirs) in [
                (&mut self.global, &other.global),
                (&mut self.project, &other.project),
            ] {
                match theirs.get(k) {
                    Some(v) => {
                        mine.insert(k.to_string(), v.clone());
                    }
                    None => {
                        mine.remove(k);
                    }
                }
            }
        }
        self.version += 1;
    }

    /// Take `draft`'s values (the Settings dialog's OK or Apply): global
    /// and project, keymap included. Returns whether anything changed.
    pub fn adopt(&mut self, draft: &Settings) -> bool {
        if self.global == draft.global && self.project == draft.project {
            return false;
        }
        self.global = draft.global.clone();
        self.project = draft.project.clone();
        self.version += 1;
        true
    }

    // ── The global file ──────────────────────────────────────────────

    /// Read the global settings from `path` (a missing file is no
    /// settings), and remember it for saving and reloading.
    pub fn load(&mut self, path: &Path) {
        self.file = Some(path.to_path_buf());
        self.read();
    }

    fn read(&mut self) {
        let Some(path) = self.file.clone() else {
            return;
        };
        self.stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                self.error = Some(format!("Can't read {}: {e}", path.display()));
                return;
            }
        };
        let table: toml::Table = match toml::from_str(&text) {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(format!(
                    "{} isn't valid TOML: {}",
                    path.display(),
                    e.message()
                ));
                return;
            }
        };
        let json = serde_json::to_value(table).unwrap_or(Value::Null);
        let mut flat = BTreeMap::new();
        flatten("", &json, &mut flat);
        self.global.clear();
        self.unknown.clear();
        for (k, v) in flat {
            match self.def(&k) {
                Some(d) => {
                    if let Some(v) = d.check(&v) {
                        self.global.insert(k, v);
                    }
                }
                None => {
                    self.unknown.insert(k, v);
                }
            }
        }
        replaced(&mut self.global, &mut self.unknown);
        self.error = None;
        self.version += 1;
    }

    /// Write the global settings (only what differs from the defaults,
    /// plus keys nothing declares).
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(path) = self.file.clone() else {
            return Ok(());
        };
        let mut all = self.unknown.clone();
        all.extend(self.global.clone());
        let table: toml::Table = serde_json::from_value(nest(&all)).unwrap_or_default();
        let text = toml::to_string_pretty(&table).map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(
            &tmp,
            format!("# OxIDE settings (ADR 0008). Edit here or in Settings (⌘,).\n{text}"),
        )?;
        std::fs::rename(&tmp, &path)?;
        self.stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(())
    }

    /// The file changed on disk (edited by hand): read it again. Returns
    /// whether it did.
    pub fn reload_if_changed(&mut self) -> bool {
        let Some(path) = &self.file else { return false };
        let now = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if now == self.stamp {
            return false;
        }
        self.read();
        true
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    // ── Project overrides ────────────────────────────────────────────

    /// The project's overrides, for its remembered state.
    pub fn project_values(&self) -> BTreeMap<String, Value> {
        self.project.clone()
    }

    /// Adopt a project's remembered overrides.
    pub fn set_project_values(&mut self, values: BTreeMap<String, Value>) {
        self.project = values
            .into_iter()
            .filter(|(k, v)| {
                self.def(k)
                    .is_some_and(|d| d.project && d.check(v).is_some())
            })
            .collect();
        self.version += 1;
    }
}

/// The project's shared settings (S21): `.oxide/settings.toml` in its
/// folder, where version control shares them. When it's there, the
/// project's settings are read from it and written to it.
pub fn shared_file(root: &Path) -> PathBuf {
    root.join(".oxide").join("settings.toml")
}

/// Read a project's shared settings: its keys flattened (`[editor]` and
/// `indent.size = 2` is `editor.indent.size`); `None` if there's no file.
pub fn read_shared(root: &Path) -> Option<Result<BTreeMap<String, Value>, String>> {
    let text = std::fs::read_to_string(shared_file(root)).ok()?;
    Some(
        text.parse::<toml::Table>()
            .map_err(|e| format!("{}: {e}", shared_file(root).display()))
            .map(|t| {
                let mut out = BTreeMap::new();
                flatten_toml("", &toml::Value::Table(t), &mut out);
                out
            }),
    )
}

fn flatten_toml(prefix: &str, v: &toml::Value, out: &mut BTreeMap<String, Value>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_toml(&key, v, out);
            }
        }
        other => {
            if let Ok(j) = serde_json::to_value(other) {
                out.insert(prefix.to_string(), j);
            }
        }
    }
}

/// Write a project's shared settings, each key as written in
/// `settings.toml` (`"editor.indent.size" = 2`).
pub fn write_shared(root: &Path, values: &BTreeMap<String, Value>) -> std::io::Result<()> {
    let mut t = toml::Table::new();
    for (k, v) in values {
        if let Ok(tv) = toml::Value::try_from(v) {
            t.insert(k.clone(), tv);
        }
    }
    let file = shared_file(root);
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text = format!(
        "# This project's settings (OxIDE), shared through version control.\n{}",
        toml::to_string(&t).unwrap_or_default()
    );
    std::fs::write(file, text)
}

/// `values` with what changed from `before` to `now`.
pub fn with_changes(
    mut values: BTreeMap<String, Value>,
    before: &BTreeMap<String, Value>,
    now: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    for key in before.keys().chain(now.keys()) {
        match now.get(key) {
            same if same == before.get(key) => {}
            Some(value) => {
                values.insert(key.clone(), value.clone());
            }
            None => {
                values.remove(key);
            }
        }
    }
    values
}

/// Put what changed from `before` to `now` in a project's shared settings,
/// if it shares them. The rest of the file stays as it is on the disk: a
/// pull may have changed it since, and it may have settings of a newer
/// OxIDE's. One that can't be read is left alone.
pub fn update_shared(
    root: &Path,
    before: &BTreeMap<String, Value>,
    now: &BTreeMap<String, Value>,
) -> Result<(), String> {
    let Some(read) = read_shared(root) else {
        return match shared_file(root).exists() {
            true => Err(format!("{} can't be read", shared_file(root).display())),
            false => Ok(()),
        };
    };
    let on_disk = read?;
    let values = with_changes(on_disk.clone(), before, now);
    if values == on_disk {
        return Ok(());
    }
    write_shared(root, &values).map_err(|e| e.to_string())
}

/// Opened with no folder, reopen the last project (else the welcome
/// screen, D-376).
pub const STARTUP_REOPEN: &str = "system.reopen_last_project";

/// Where a project opened from a project's window opens (ADR 0022):
/// `ask`, `new` or `this`.
pub const OPEN_PROJECT_IN: &str = "system.open_project_in";

/// Whether the app reopens the last project, from the global settings
/// file (read before any window exists).
/// The project's environment variables (D-751): IntelliJ's `A=1;B=two`,
/// set for everything OxIDE runs for the project.
pub const PROJECT_ENV: &str = "project.env";

/// The project's environment variables from `settings` (D-751): set
/// before a command's own, which win.
pub fn project_env(settings: &Settings) -> Vec<(String, String)> {
    crate::run_configs::parse_env(&settings.text(PROJECT_ENV))
}

/// A global setting's value as the settings file has it (for what runs
/// without a project's settings: the welcome screen).
pub fn global_text(key: &str) -> String {
    let mut s = Settings::new(platform());
    if let Some(dir) = crate::state::data_dir() {
        s.load(&dir.join("settings.toml"));
    }
    s.text(key)
}

pub fn reopen_last_project() -> bool {
    let mut s = Settings::new(platform());
    if let Some(dir) = crate::state::data_dir() {
        s.load(&dir.join("settings.toml"));
    }
    s.bool(STARTUP_REOPEN)
}

/// Zoom IDE's steps (D-591), percent.
pub const ZOOMS: [(&str, &str); 9] = [
    ("80", "80%"),
    ("90", "90%"),
    ("100", "100%"),
    ("110", "110%"),
    ("125", "125%"),
    ("150", "150%"),
    ("175", "175%"),
    ("200", "200%"),
    ("250", "250%"),
];

/// The UI font's choices (D-591): the default, then the installed fonts.
fn ui_font_choices(_: Option<&Path>) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Default (Inter)".to_string()))
        .chain(
            oxide_render::font_families()
                .iter()
                .map(|f| (f.clone(), f.clone())),
        )
        .collect()
}

/// The editor font's choices (D-589): the default, then the installed
/// fixed-pitch fonts.
fn font_choices(_: Option<&Path>) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Default (JetBrains Mono)".to_string()))
        .chain(
            oxide_render::monospace_families()
                .iter()
                .map(|f| (f.clone(), f.clone())),
        )
        .collect()
}

/// What's drawn after the caret's line (D-1152): `problem`, `blame` or
/// `nothing`.
pub const AFTER_CARET_LINE: &str = "editor.after_caret_line";

/// Settings that replaced others (D-1152): a value set for the old key,
/// read from the file (where nothing declares it now), carries over to
/// the new one unless that's set too; the old key goes at the next save.
fn replaced(global: &mut BTreeMap<String, Value>, unknown: &mut BTreeMap<String, Value>) {
    // `editor.inline_problems = false` (D-598): nothing after the line.
    if let Some(v) = unknown.remove("editor.inline_problems")
        && !global.contains_key(AFTER_CARET_LINE)
        && v == Value::Bool(false)
    {
        global.insert(AFTER_CARET_LINE.into(), Value::from("nothing"));
    }
}

/// The platform's own settings (D-160).
/// S19's editor settings.
pub const HOVER_DOCS: &str = "editor.hover.docs";
pub const HOVER_DELAY: &str = "editor.hover.delay";
pub const DOC_FONT: &str = "editor.doc.font_size";
pub const PARAM_INFO_AUTO: &str = "editor.parameter_info.auto";
pub const PARAM_INFO_DELAY: &str = "editor.parameter_info.delay";
pub const INTENTION_BULB: &str = "editor.intention_bulb";
pub const COMPLETION_CASE: &str = "editor.completion.case";
/// System Settings (S19).
pub const DEFAULT_PROJECT_DIR: &str = "system.default_project_dir";
pub const CONFIRM_EXIT: &str = "system.confirm_exit";
pub const ON_CLOSE_RUNNING: &str = "run.on_close_running";
pub const AUTOSAVE_ON_DEACTIVATE: &str = "system.save_on_deactivate";
pub const AUTOSAVE_IDLE: &str = "system.save_when_idle";
pub const AUTOSAVE_IDLE_SECS: &str = "system.save_when_idle_secs";
/// Code style (S21): indents by language, and EditorConfig.
pub const INDENT_BY_LANGUAGE: &str = "editor.indent.by_language";
pub const EDITORCONFIG: &str = "editor.editorconfig";
/// Accessibility's colour adjustments (S21).
pub const RED_GREEN: &str = "accessibility.red_green";
pub const CONTRAST_SCROLLBARS: &str = "accessibility.contrast_scrollbars";
/// Mouse shortcuts and abbreviations (S21): `shortcut = action` and
/// `abbreviation = action`, one per entry.
pub const MOUSE_SHORTCUTS: &str = "ide.mouse_shortcuts";
pub const ABBREVIATIONS: &str = "ide.abbreviations";
/// Where the navigation bar goes (S21): `status`, `top` or `none`.
pub const NAVIGATION_BAR: &str = "appearance.navigation_bar";
/// The status bar's widgets turned off (S21), by id.
pub const STATUS_HIDDEN: &str = "status.hidden_widgets";
/// Power Save Mode (S21).
pub const POWER_SAVE: &str = "ide.power_save";
/// Save when the focus moves to the Terminal (S21).
pub const AUTOSAVE_ON_TERMINAL: &str = "system.save_on_terminal";
/// Write files through a temporary file (S21).
pub const SAFE_WRITE: &str = "system.safe_write";
pub const TAB_LIMIT: &str = "editor.tabs.limit";
/// The Editor Tabs' appearance (S23).
pub const TABS_PLACEMENT: &str = "editor.tabs.placement";
pub const TABS_OVERFLOW: &str = "editor.tabs.overflow";
pub const TABS_CLOSE_BUTTON: &str = "editor.tabs.close_button";
pub const TABS_SORT: &str = "editor.tabs.sort";
pub const TABS_NEW_AT_END: &str = "editor.tabs.new_at_end";
/// The editors' breadcrumbs (S23): `none`, `top` or `bottom`; languages
/// without them.
pub const EDITOR_CRUMBS: &str = "editor.breadcrumbs.placement";
pub const EDITOR_CRUMBS_OFF_FOR: &str = "editor.breadcrumbs.off_for";
pub const STICKY_OFF_FOR: &str = "editor.sticky_lines.off_for";
pub const CONSOLE_FONT_OWN: &str = "console.font.own";
pub const DIFF_CONTEXT: &str = "diff.context_lines";
pub const STARTUP_TASKS: &str = "run.startup_tasks";
pub const FORMAT_EXCLUDE: &str = "format.do_not_format";
pub const PASSWORDS: &str = "passwords.store";
pub const BROWSER: &str = "web.browser";
pub const BROWSER_RELOAD: &str = "web.reload_on_change";
/// File colours in search results (S19).
pub const FILE_COLORS_SEARCH: &str = "file_colors.search";
pub const FORMAT_MARKERS: &str = "format.markers";
pub const DIFF_NEXT_FILE: &str = "diff.next_file_after_last";
pub const CONSOLE_FONT_FAMILY: &str = "console.font.family";
pub const CONSOLE_FONT_SIZE: &str = "console.font.size";
pub const CONSOLE_LINE_HEIGHT: &str = "console.font.line_height";
pub const DATE_PATTERN: &str = "appearance.date.pattern";
pub const TIME_PATTERN: &str = "appearance.time.pattern";
pub const PRETTY_DATES: &str = "appearance.date.pretty";
pub const INTENTION_PREVIEW: &str = "editor.intention_preview";
/// CamelHumps (S23): word moves and deletes by humps, and a double-click
/// selecting one.
pub const CAMEL_HUMPS: &str = "editor.smart_keys.camel_humps";
/// Virtual space (S23): the caret past a line's end.
/// The caret's variable's estimated lifetime in the gutter (S23).
pub const VARIABLE_LIFETIME: &str = "editor.variable_lifetime";
pub const VIRTUAL_SPACE: &str = "editor.virtual_space";
pub const CAMEL_HUMPS_DOUBLE_CLICK: &str = "editor.mouse.camel_humps_double_click";
/// Dragging selected text in the editor (S22, S23).
pub const TEXT_DRAG_AND_DROP: &str = "editor.mouse.drag_and_drop";
/// The folding outline and its arrows (S23).
pub const FOLD_OUTLINE: &str = "editor.folding.outline";
pub const FOLD_ARROWS: &str = "editor.folding.arrows";
/// Intentions given actions for their shortcuts (S23), by title.
pub const INTENTION_ACTIONS: &str = "keymap.intention_actions";

pub fn platform() -> Vec<SettingDef> {
    let defs = vec![
        // Files' table formats (S26: Configure Format…), set from the
        // table's menu.
        SettingDef::list(
            crate::table_file::FORMATS_KEY,
            "Table formats",
            "Editor/File Types",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .help("Each file's table format, as its table's Configure Format… sets it: the file's path in the project, a tab, the format's options. Remove a line to read the file as it shows again.")
        .per_project(),
        // The predefined keymap (D-902), chosen on the Keymap page.
        SettingDef::list(
            MOUSE_SHORTCUTS,
            "Mouse shortcuts",
            "Keymap",
            oxide_ui::kit::widgets::ListItems::Text,
        ),
        SettingDef::list(
            INTENTION_ACTIONS,
            "Intentions with shortcuts",
            "Keymap",
            oxide_ui::kit::widgets::ListItems::Text,
        ),
        SettingDef::list(
            ABBREVIATIONS,
            "Abbreviations",
            "Keymap",
            oxide_ui::kit::widgets::ListItems::Text,
        ),
        SettingDef::choice_with(
            crate::keymap_page::PRESET_SETTING,
            "Keymap",
            "Keymap",
            crate::keymap_page::preset_names,
            "",
        )
        .help("The keys of another editor, or the built-in macOS keymap. Your own changes apply on top."),
        // Appearance & Behavior.
        SettingDef::choice_with(
            "appearance.theme",
            "Theme",
            "Appearance & Behavior/Appearance",
            crate::themes::names,
            crate::themes::DEFAULT,
        )
        .help("Dark, Light, or a theme file of your own in the themes folder beside settings.toml."),
        // The system's appearance picks the theme (D-591).
        SettingDef::bool(
            "appearance.sync_os",
            "Sync with OS",
            "Appearance & Behavior/Appearance",
            false,
        )
        .help("Follow macOS's light or dark appearance, with the themes below, instead of the theme above."),
        SettingDef::choice_with(
            "appearance.theme_light",
            "Preferred light theme",
            "Appearance & Behavior/Appearance",
            crate::themes::names,
            "Light",
        ),
        SettingDef::choice_with(
            "appearance.theme_dark",
            "Preferred dark theme",
            "Appearance & Behavior/Appearance",
            crate::themes::names,
            "Dark",
        ),
        // The UI's font and zoom (D-591).
        SettingDef::choice_with(
            "appearance.ui_font",
            "UI font",
            "Appearance & Behavior/Appearance",
            ui_font_choices,
            "",
        )
        .fonts("Inter"),
        SettingDef::choice(
            "appearance.zoom",
            "Zoom IDE",
            "Appearance & Behavior/Appearance",
            &ZOOMS,
            "100",
        )
        .help("Everything bigger or smaller, as a browser zooms. View ▸ Zoom IDE steps through these."),
        SettingDef::list(
            STATUS_HIDDEN,
            "Status bar widgets turned off",
            "Appearance & Behavior/Appearance",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .help("Right-click the status bar to turn its widgets on or off: tasks, problems, position, line separator, encoding, indentation, read_only, profiles, file_choices, power_save, errors."),
        SettingDef::bool(
            "appearance.breadcrumbs",
            "Show breadcrumbs in the status bar",
            "Appearance & Behavior/Appearance",
            true,
        ),
        SettingDef::choice(
            NAVIGATION_BAR,
            "Navigation bar",
            "Appearance & Behavior/Appearance",
            &[("status", "In status bar"), ("top", "Top"), ("none", "Don't show")],
            "status",
        )
        .help("Where the breadcrumbs (the project, folders, file and the symbols around the caret) show: in the status bar or under the title bar. View ▸ Navigation Bar too; ⌥Home jumps to it."),
        SettingDef::bool(
            "appearance.compact",
            "Compact mode",
            "Appearance & Behavior/Appearance",
            false,
        )
        .help("Smaller toolbars, tool window buttons, icons, gaps and tree rows, as IntelliJ's."),
        SettingDef::bool(
            "appearance.blur_panel_edges",
            "Blur the edges of tool windows' content (experimental)",
            "Appearance & Behavior/Appearance",
            false,
        )
        .help("Content scrolls under a blurred title, and blurs at the bottom while there's more below. Off: a hairline under the title once scrolled."),
        SettingDef::bool(
            "appearance.tree_indent_guides",
            "Show indent guides in trees",
            "Appearance & Behavior/Appearance",
            false,
        )
        .help("A faint vertical line down each level of the Project, Structure and other tool window trees."),
        SettingDef::bool(
            "appearance.tool_window_sizes",
            "Remember each tool window's size",
            "Appearance & Behavior/Appearance",
            true,
        )
        .help("Each tool window keeps the width or height you last gave it, and the area glides to that size when another tool window opens in its place. Off: an area keeps one size, whichever tool window it shows."),
        SettingDef::bool(
            "appearance.scrollbars",
            "Show scrollbars",
            "Appearance & Behavior/Appearance",
            true,
        )
        .help("A vertical bar where content is taller than its view, a horizontal one where it's wider."),
        SettingDef::bool(
            crate::viewers::TRACKPAD_PANS_KEY,
            "Trackpad scrolling moves images instead of zooming",
            "Appearance & Behavior/Appearance",
            false,
        )
        .help("In the image viewer, scrolling zooms in on what's under the pointer. On: scrolling with two fingers on a trackpad (or a Magic Mouse) moves the picture instead, and pinching zooms. A mouse's wheel always zooms."),
        // Accessibility (D-916), IntelliJ's.
        SettingDef::bool(
            crate::sounds::SCREEN_READERS,
            "Support screen readers",
            "Appearance & Behavior/Accessibility",
            false,
        )
        .help("For VoiceOver and other screen readers: hover tooltips for buttons and widgets don't show (the screen reader reads their names), and turning it on gives each event without a sound one of the system's (change them on the Sounds page). The title bar's and status bar's widgets are reached from the keyboard either way (⌥PgUp and ⌥PgDn)."),
        SettingDef::bool(
            RED_GREEN,
            "Adjust colors for red-green vision deficiency",
            "Appearance & Behavior/Accessibility",
            false,
        )
        .help("In every theme: what's green (added lines and files, passing results) becomes blue, and what's modified violet, so added, modified and deleted stay distinct."),
        SettingDef::bool(
            CONTRAST_SCROLLBARS,
            "Use contrast scrollbars",
            "Appearance & Behavior/Accessibility",
            false,
        )
        .help("Scrollbars drawn stronger, easier to see against the background. For a whole high-contrast look, choose the High Contrast theme (Appearance)."),
        SettingDef::bool(
            crate::sounds::OFFER_SCREEN_READERS,
            "Offer screen reader support when a screen reader is running",
            "Appearance & Behavior/Accessibility",
            true,
        ),
        SettingDef::bool(
            STARTUP_REOPEN,
            "Reopen projects on startup",
            "Appearance & Behavior/System Settings",
            true,
        )
        .help("Opened with no folder, OxIDE reopens the projects that were open when it last quit (else the last project). Off: the welcome screen, with the recent projects."),
        SettingDef::choice(
            OPEN_PROJECT_IN,
            "Open project in",
            "Appearance & Behavior/System Settings",
            &[("ask", "Ask"), ("new", "New window"), ("this", "This window")],
            "ask",
        )
        .help("Where a project opened from a project's window opens. This window closes the project that's open there (saved) and opens the new one in its place."),
        // S19: IntelliJ's System Settings and Date Formats.
        SettingDef::bool(CONFIRM_EXIT, "Confirm before exiting the IDE", "Appearance & Behavior/System Settings", true)
            .help("Quitting asks first."),
        SettingDef::text(
            DEFAULT_PROJECT_DIR,
            "Default project directory",
            "Appearance & Behavior/System Settings",
            "",
        )
        .help("Where New Project and Clone Repository put a project unless you choose another place. Empty: beside your most recent project."),
        SettingDef::bool(
            AUTOSAVE_ON_DEACTIVATE,
            "Save files when switching to a different application",
            "Appearance & Behavior/System Settings",
            true,
        )
        .section("Autosave")
        .help("Edited files are saved as OxIDE's window goes to the background. They're also saved when you close their tab and when you quit."),
        SettingDef::bool(
            AUTOSAVE_IDLE,
            "Save files if the IDE is idle",
            "Appearance & Behavior/System Settings",
            false,
        )
        .section("Autosave"),
        SettingDef::int(
            AUTOSAVE_IDLE_SECS,
            "Idle for (seconds)",
            "Appearance & Behavior/System Settings",
            15,
            1,
            3600,
        )
        .section("Autosave"),
        SettingDef::bool(
            POWER_SAVE,
            "Power Save Mode",
            "Appearance & Behavior/System Settings",
            false,
        )
        .section("Power")
        .help("Pauses background work to save battery: on-the-fly inspections, code vision, the completion popup while typing (⌃Space still completes), language servers' error checks after edits, and background fetches. Also File ▸ Power Save Mode."),
        SettingDef::bool(
            AUTOSAVE_ON_TERMINAL,
            "Save files when switching to the Terminal",
            "Appearance & Behavior/System Settings",
            true,
        )
        .section("Autosave")
        .help("Edited files are saved as the focus moves to the Terminal, so commands run there see them."),
        SettingDef::bool(
            SAFE_WRITE,
            "Use safe write (save changes to a temporary file first)",
            "Appearance & Behavior/System Settings",
            true,
        )
        .section("Autosave")
        .help("A file is written to a temporary file beside it, then put in its place, so a failure part way never leaves it half written. Turn it off where tools watching the folder are confused by the rename."),
        SettingDef::choice(
            ON_CLOSE_RUNNING,
            "When closing a tab with a running process",
            "Appearance & Behavior/System Settings",
            &[("terminate", "Terminate"), ("disconnect", "Disconnect"), ("ask", "Ask")],
            "ask",
        )
        .section("Process")
        .help("Closing a Run or Debug tab whose program still runs: stop it, leave it running without its tab, or ask."),
        // Language and Region (S21, L154).
        SettingDef::choice_with(
            crate::ui_language::LANGUAGE,
            "Language",
            "Appearance & Behavior/System Settings",
            crate::ui_language::choices,
            "",
        )
        .section("Language and Region")
        .help("The UI's language: the system's (English (UK) for an English spelled as British, else English (US) when there's no pack for it), English (US), English (UK), a language pack (a `.toml` file in the `languages` folder beside settings.toml, or a plugin's), or pseudo-localized English for checking a layout. Takes effect when OxIDE next starts."),
        SettingDef::choice_with(
            crate::ui_language::REGION,
            "Region",
            "Appearance & Behavior/System Settings",
            crate::ui_language::region_choices,
            "",
        )
        .section("Language and Region")
        .help("Where you are, for the dates' and times' formats that Date Formats leaves empty."),
        SettingDef::text(
            DATE_PATTERN,
            "Date format",
            "Appearance & Behavior/System Settings",
            "",
        )
        .section("Date Formats")
        .help("Overrides the dates shown (the log, history, notifications): `dd/MM/yyyy`, `yyyy-MM-dd`, `MMM d, yyyy`. Empty: the region's."),
        SettingDef::text(
            TIME_PATTERN,
            "Time format",
            "Appearance & Behavior/System Settings",
            "",
        )
        .section("Date Formats")
        .help("`HH:mm`, `HH:mm:ss`, `h:mm a`. Empty: the region's."),
        SettingDef::bool(
            PRETTY_DATES,
            "Use pretty formatting",
            "Appearance & Behavior/System Settings",
            true,
        )
        .section("Date Formats")
        .help("`Today 14:02`, `Yesterday 09:30` and `3 minutes ago` rather than the date."),
        // Editor.
        SettingDef::choice_with(
            "editor.font.family",
            "Font",
            "Editor/Font",
            font_choices,
            "",
        )
        .fonts("JetBrains Mono")
        .help("The installed fixed-pitch fonts. Characters it lacks come from the fallback font, then JetBrains Mono and Menlo."),
        SettingDef::choice_with(
            "editor.font.fallback",
            "Fallback font",
            "Editor/Font",
            font_choices,
            "",
        )
        .fonts("JetBrains Mono"),
        SettingDef::bool(
            "editor.font.ligatures",
            "Enable ligatures",
            "Editor/Font",
            true,
        )
        .help("Joins character pairs such as -> and != into one symbol, where the font has them."),
        SettingDef::int("editor.font.size", "Font size", "Editor/Font", 13, 8, 32),
        // The Run, Build and Services consoles' own font (S19, IntelliJ's
        // Console Font).
        SettingDef::bool(
            CONSOLE_FONT_OWN,
            "Use a console font instead of the editor's",
            "Editor/Font",
            false,
        )
        .section("Console")
        .help("The Run, Debug, Build and Services consoles; the Terminal has its own (Tools ▸ Terminal)."),
        SettingDef::choice_with(CONSOLE_FONT_FAMILY, "Console font", "Editor/Font", font_choices, "")
            .fonts("JetBrains Mono")
            .section("Console"),
        SettingDef::int(CONSOLE_FONT_SIZE, "Console font size", "Editor/Font", 13, 6, 72)
            .section("Console"),
        SettingDef::int(
            CONSOLE_LINE_HEIGHT,
            "Console line height",
            "Editor/Font",
            18,
            8,
            96,
        )
        .section("Console"),
        SettingDef::int(
            "editor.font.line_height",
            "Line height (px)",
            "Editor/Font",
            20,
            12,
            48,
        )
        .help("The height of each line, at least the font size plus a little."),
        SettingDef::bool("editor.minimap", "Show the minimap", "Editor/General", true),
        SettingDef::bool(
            "editor.sticky_lines",
            "Show sticky lines",
            "Editor/General",
            true,
        )
        .help("The headers of the blocks you're inside stay at the top as you scroll."),
        SettingDef::int(
            "editor.sticky_lines_max",
            "Sticky lines at most",
            "Editor/General",
            5,
            1,
            10,
        ),
        // IntelliJ's Editor ▸ General ▸ Breadcrumbs (S23).
        SettingDef::choice(
            EDITOR_CRUMBS,
            "Show breadcrumbs in the editor",
            "Editor/General",
            &[("none", "None"), ("top", "Top"), ("bottom", "Bottom")],
            "none",
        )
        .section("Breadcrumbs")
        .help("A strip above or below each editor with the code around its caret (the function inside the type inside the module); click a crumb for what's inside it. The status bar's breadcrumbs (Appearance ▸ Navigation bar) show the file's path too."),
        SettingDef::list(
            EDITOR_CRUMBS_OFF_FOR,
            "Not for these languages",
            "Editor/General",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .section("Breadcrumbs")
        .help("Languages (their ids: `rust`, `markdown`) whose editors show no breadcrumbs strip."),
        SettingDef::list(
            STICKY_OFF_FOR,
            "Not for these languages",
            "Editor/General",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .section("Sticky Lines")
        .help("Languages (their ids: `rust`, `markdown`) whose files show no sticky lines. Right-click the sticky lines for Disable for this language."),
        SettingDef::bool("editor.caret_blink", "Caret blinks", "Editor/General", true),
        // Documentation, Parameter Info and intentions (S19), IntelliJ's
        // Editor ▸ General ▸ Code Editing, Appearance and Code Completion.
        SettingDef::bool(
            HOVER_DOCS,
            "Show quick documentation on mouse move",
            "Editor/General",
            true,
        )
        .section("Documentation")
        .help("Resting the mouse on a name shows its documentation."),
        SettingDef::int(HOVER_DELAY, "Delay (ms)", "Editor/General", 500, 100, 5000)
            .section("Documentation"),
        SettingDef::choice(
            DOC_FONT,
            "Documentation font size",
            "Editor/General",
            &[("-1", "Small"), ("0", "Normal"), ("2", "Large"), ("4", "Larger")],
            "0",
        )
        .section("Documentation")
        .help("Hover, Quick Documentation and Parameter Info popups, shown from then on."),
        SettingDef::bool(
            crate::documentation_window::AUTO_UPDATE_KEY,
            "Documentation tool window follows the caret",
            "Editor/General",
            true,
        )
        .section("Documentation")
        .help("Auto-Update from Source: the Documentation tool window shows what the caret is on."),
        SettingDef::bool(
            PARAM_INFO_AUTO,
            "Show parameter info popup automatically",
            "Editor/General",
            true,
        )
        .section("Parameter Info")
        .help("Typing `(` or `,` in a call shows its parameters. Off: only Parameter Info (⌘P)."),
        SettingDef::int(PARAM_INFO_DELAY, "Delay (ms)", "Editor/General", 0, 0, 5000)
            .section("Parameter Info"),
        SettingDef::choice(
            COMPLETION_CASE,
            "Match case",
            "Editor/General",
            &[("none", "None"), ("first", "First letter only"), ("all", "All letters")],
            "first",
        )
        .section("Code Completion")
        .help("Whether what you type must match suggestions' case: `st` offers `String` with None, not with First letter only."),
        // IntelliJ's Editor Tabs appearance (S23).
        SettingDef::choice(
            TABS_PLACEMENT,
            "Tab placement",
            "Editor/General",
            &[("top", "Top"), ("bottom", "Bottom"), ("left", "Left"), ("right", "Right"), ("none", "None")],
            "top",
        )
        .section("Editor Tabs")
        .help("Where each editor group's tabs go: above or below its editor, or in a column beside it. None hides them: switch files with Recent Files and the Switcher."),
        SettingDef::choice(
            TABS_OVERFLOW,
            "When tabs don't fit in one row",
            "Editor/General",
            &[("scroll", "Scroll them"), ("squeeze", "Squeeze them"), ("wrap", "Show multiple rows")],
            "scroll",
        )
        .section("Editor Tabs")
        .help("For tabs above or below the editor: scroll the row sideways, make the tabs narrower (their names cut short), or wrap them onto more rows."),
        SettingDef::choice(
            TABS_CLOSE_BUTTON,
            "Close button position",
            "Editor/General",
            &[("right", "Right"), ("left", "Left"), ("none", "None")],
            "right",
        )
        .section("Editor Tabs")
        .help("At the right, it shows on the current and the hovered tab; at the left, on every tab. With none, close a tab with the middle button, its menu or ⌘W. ⌥-click a close button to close the other tabs."),
        SettingDef::bool(TABS_SORT, "Sort tabs alphabetically", "Editor/General", false)
            .section("Editor Tabs"),
        SettingDef::bool(TABS_NEW_AT_END, "Open new tabs at the end", "Editor/General", true)
            .section("Editor Tabs")
            .help("Off, a file opens in a tab right after the current one."),
        SettingDef::int(TAB_LIMIT, "Tab limit", "Editor/General", 0, 0, 100)
            .section("Editor Tabs")
            .help("Past this many tabs in a group, the ones you looked at least recently close (not pinned or edited ones). 0, the default: no limit."),
        SettingDef::bool(
            INTENTION_BULB,
            "Show intention bulb",
            "Editor/General",
            true,
        )
        .section("Intentions")
        .help("The bulb on the caret's line when there are context actions or fixes. They're still there with Show Context Actions (⌥⏎)."),
        SettingDef::bool(
            INTENTION_PREVIEW,
            "Show intention preview",
            "Editor/General",
            true,
        )
        .section("Intentions")
        .help("A preview of the selected action's change beside the list; Quick Documentation in the list turns it on or off."),
        // What the editor shows besides text (D-589), IntelliJ's Editor ▸
        // General ▸ Appearance.
        SettingDef::bool("editor.line_numbers", "Show line numbers", "Editor/General", true),
        SettingDef::bool("editor.whitespace", "Show whitespaces", "Editor/General", false),
        // Editor ▸ General ▸ Code Folding (S21, its own page S23).
        SettingDef::bool(FOLD_OUTLINE, "Show code folding outline", "Editor/Code Folding", true)
            .section("General")
            .help("The column of fold arrows in the gutter. Off, blocks still fold from the keyboard and the Folding menu, and a folded block's chip still opens it."),
        SettingDef::choice(
            FOLD_ARROWS,
            "Show fold arrows",
            "Editor/Code Folding",
            &[("hover", "On mouse hover"), ("always", "Always")],
            "hover",
        )
        .section("General")
        .help("A folded block's arrow always shows; the arrows of blocks you can fold show while the mouse is over the gutter, or always."),
        SettingDef::bool("editor.fold_default.imports", "Imports", "Editor/Code Folding", true)
            .section("Fold by Default")
            .help("What a file opens with folded, the first time (afterwards, as you left it). Where the file's language server says which ranges are which."),
        SettingDef::bool("editor.fold_default.header", "File header", "Editor/Code Folding", true)
            .section("Fold by Default")
            .help("A comment at the top of the file (a license, for example)."),
        SettingDef::bool("editor.fold_default.comments", "Documentation comments", "Editor/Code Folding", false)
            .section("Fold by Default"),
        SettingDef::bool("editor.fold_default.regions", "Custom folding regions", "Editor/Code Folding", false)
            .section("Fold by Default")
            .help("Regions you mark with comments, such as `// region` and `// endregion`."),
        // IntelliJ's Color Scheme ▸ Language Defaults ▸ Semantic
        // highlighting (S21).
        SettingDef::bool(
            "editor.semantic_highlighting",
            "Semantic highlighting: a color for each local variable and parameter",
            "Editor/General",
            false,
        )
        .help("Where the language server tells locals and parameters apart, each name gets its own color from the scheme's eight (variable.rainbow.1 to 8 in Editor ▸ Color Scheme), the same name the same color, so each is easy to follow."),
        // What's drawn after the caret's line (D-598, D-1152): its
        // problem, its Git blame, or nothing.
        SettingDef::choice(
            AFTER_CARET_LINE,
            "After the caret's line, show",
            "Editor/General",
            &[
                ("problem", "Its problem"),
                ("blame", "Its Git blame"),
                ("nothing", "Nothing"),
            ],
            "problem",
        )
        .help("Its problem: the first line of the error or warning on it (rest the mouse on the underline for all of it). Its Git blame: who last changed the line, when, and the commit's message; rest the mouse on it for the commit's details."),
        // The Structure window's switches and File Structure's narrowing
        // (S23).
        SettingDef::bool("structure.sort_alphabetically", "Sort alphabetically", "Editor/General", false)
            .section("File Structure"),
        SettingDef::bool("structure.sort_by_visibility", "Sort by visibility", "Editor/General", false)
            .section("File Structure"),
        SettingDef::bool("structure.show_fields", "Show fields", "Editor/General", true)
            .section("File Structure"),
        SettingDef::bool("structure.show_non_public", "Show non-public members", "Editor/General", true)
            .section("File Structure"),
        SettingDef::bool("structure.narrow_down", "Narrow down the File Structure popup as you type", "Editor/General", true)
            .section("File Structure")
            .help("Typing in File Structure (⌘F12) leaves only the symbols that match and those around them; off, it highlights matches in the whole list."),
        SettingDef::bool(
            "editor.scrollbar_lens",
            "Show code lens on scrollbar hover",
            "Editor/General",
            true,
        )
        .help("With the mouse over the scrollbar, a preview of the lines there shows beside it, so you can find a place before jumping to it. Over a problem's mark, its message shows instead."),
        SettingDef::bool(
            "editor.special_chars",
            "Show special characters",
            "Editor/General",
            true,
        )
        .help("Characters that show nothing or look like a space (zero-width spaces and joiners, text direction marks and overrides, non-breaking spaces, a byte order mark) are drawn as small chips with their names, such as ZWSP or RLO, so they can't hide in the text."),
        SettingDef::bool(
            "editor.method_separators",
            "Show method separators",
            "Editor/General",
            false,
        )
        .help("A line over each function and type, where the file's language has a grammar."),
        SettingDef::bool(
            "editor.right_margin.show",
            "Show the right margin",
            "Editor/General",
            true,
        ),
        SettingDef::int(
            "editor.right_margin",
            "Right margin (columns)",
            "Editor/General",
            120,
            20,
            400,
        ),
        SettingDef::bool(
            "editor.font.zoom_gestures",
            "Change font size with ⌘ + mouse wheel and pinch",
            "Editor/General",
            true,
        )
        .help("In every editor at once, until you reset it (View ▸ Reset Font Size)."),
        SettingDef::bool(
            "editor.preview_tab",
            "Enable preview tab",
            "Editor/General",
            false,
        )
        .help("A file clicked once in the Project view opens in a preview tab (its title in italics), which the next one replaces, until you edit it, pin it or open it with a double-click. Space previews a file however this is set."),
        // The Project view's behaviour (D-730), its Options ▸ Behavior.
        SettingDef::bool(
            "project_view.autoscroll_from_source",
            "Always select opened file",
            "Appearance & Behavior/Appearance",
            false,
        )
        .section("Project View")
        .help("The Project view selects the file of the editor you switch to, opening its folders."),
        SettingDef::bool(
            "project_view.single_click_open",
            "Open files with single click",
            "Appearance & Behavior/Appearance",
            false,
        )
        .section("Project View")
        .help("A file clicked once in the Project view opens in the editor (in the preview tab, if it's on), the focus staying in the tree."),
        SettingDef::bool(
            "project_view.single_click_dirs",
            "Open directories with single click",
            "Appearance & Behavior/Appearance",
            false,
        )
        .section("Project View")
        .help("A folder clicked once in the Project view opens or closes."),
        SettingDef::bool(
            "project_view.highlight_problems",
            "Highlight problematic files",
            "Appearance & Behavior/Appearance",
            true,
        )
        .section("Project View")
        .help("Files with errors, and the folders holding them, get a red wave under their names in the Project view."),
        // Its appearance (S22), its Options ▸ Appearance and Sort By.
        SettingDef::bool(
            crate::project_view::SHOW_MEMBERS,
            "Show members",
            "Appearance & Behavior/Appearance",
            false,
        )
        .section("Project View")
        .help("A source file in the Project view opens to show its types, functions and the rest, as the Structure window does; double-click one to go to it."),
        SettingDef::bool(
            crate::project_view::SHOW_EXCLUDED,
            "Show excluded files",
            "Appearance & Behavior/Appearance",
            true,
        )
        .section("Project View")
        .help("Excluded folders (build output such as target) show in the Project view, in orange; off, they're left out."),
        SettingDef::bool(
            crate::project_view::FOLDERS_ON_TOP,
            "Folders always on top",
            "Appearance & Behavior/Appearance",
            true,
        )
        .section("Project View")
        .help("Folders come before files in the Project view; off, they're sorted among them."),
        SettingDef::bool(
            crate::project_view::FILE_DETAILS,
            "Show file details",
            "Appearance & Behavior/Appearance",
            false,
        )
        .section("Project View")
        .help("Each file in the Project view shows its size and when it last changed."),
        SettingDef::choice(
            crate::project_view::SORT,
            "Sort by",
            "Appearance & Behavior/Appearance",
            &[
                ("name", "Name"),
                ("type", "Type"),
                ("modified", "Modification Time"),
            ],
            "name",
        )
        .section("Project View")
        .help("The order of each folder's files: by name, by type (extension), or the most recently changed first."),
        SettingDef::bool(
            crate::project_view::FILE_NESTING,
            "File nesting",
            "Appearance & Behavior/Appearance",
            true,
        )
        .section("Project View")
        .help("Files made from another, or belonging to it, show under it in the Project view (a.js and a.js.map under a.ts), by the rules below."),
        SettingDef {
            default: crate::project_view::nesting_default(),
            ..SettingDef::list(
                crate::project_view::NESTING_RULES,
                "File nesting rules",
                "Appearance & Behavior/Appearance",
                oxide_ui::kit::widgets::ListItems::Text,
            )
        }
        .section("Project View")
        .help("One rule a row: the holder's suffix, a colon, then the suffixes of the files under it, separated by semicolons (.ts: .js; .js.map). A whole name is a suffix too. The project's tools add their own (a manifest's lock file under it)."),
        // IntelliJ's Editor ▸ File Types ▸ Ignored Files and Folders (D-732).
        SettingDef::text(
            "files.ignored",
            "Ignored files and folders",
            "Editor/File Types",
            crate::folders::IGNORED_DEFAULT,
        )
        .help("Names of files and folders left out everywhere (the Project view, search, Find in Files, Go to File, watching for changes), separated by semicolons. * matches any run of characters, ? any one."),
        // File colours (D-736), on the File Colors page.
        SettingDef::bool(
            "file_colors.enabled",
            "Enable file colors",
            crate::settings_dialog::FILE_COLORS_PAGE,
            true,
        ),
        SettingDef::bool(
            "file_colors.tabs",
            "Use in editor tabs",
            crate::settings_dialog::FILE_COLORS_PAGE,
            true,
        ),
        SettingDef::bool(
            "file_colors.project_view",
            "Use in project view",
            crate::settings_dialog::FILE_COLORS_PAGE,
            true,
        ),
        SettingDef::bool(
            FILE_COLORS_SEARCH,
            "Use in search results",
            crate::settings_dialog::FILE_COLORS_PAGE,
            true,
        )
        .help("Recent Files, Search Everywhere's files and the Find window's files are tinted with their scope's color."),
        // Auto Import (D-601), IntelliJ's Editor ▸ General ▸ Auto Import.
        SettingDef::bool(
            "editor.auto_import.on_the_fly",
            "Add unambiguous imports on the fly",
            "Editor/General",
            true,
        )
        .help("A name with exactly one import is imported once the caret leaves it, where its language says how."),
        // Always, Ask or Never (D-606), IntelliJ's "Insert imports on paste".
        SettingDef::choice(
            "editor.auto_import.paste",
            "Insert imports on paste",
            "Editor/General",
            &[("always", "Always"), ("ask", "Ask"), ("never", "Never")],
            "always",
        )
        .help("Pasted names with exactly one import: imported, offered in a dialog first, or left. Paste as Plain Text adds none."),
        SettingDef::bool(
            "editor.highlight_usages",
            "Highlight usages of element at caret",
            "Editor/General",
            true,
        )
        .help("Every read and write of the symbol at the caret, in the file, as its language server finds them."),
        SettingDef::bool(
            VARIABLE_LIFETIME,
            "Show the estimated lifetime of the variable at the caret",
            "Editor/General",
            true,
        )
        .section("Highlight on Caret Movement")
        .help("A bar in the gutter from where the variable at the caret is declared to its last use, then fainter to the end of its scope, where it's dropped. An estimate from its uses and its block: moves and borrows aren't analyzed."),
        // Smart keys (D-583), IntelliJ's Editor ▸ General ▸ Smart Keys.
        SettingDef::bool(
            "editor.smart_keys.pair_brackets",
            "Insert paired brackets (), [], {}",
            "Editor/Smart Keys",
            true,
        )
        .help("Typing an opening bracket adds its closing one after the caret, where nothing but space or a closer follows. Typing the closer steps over it, Backspace between them deletes both, and Enter between them puts the closer on a line of its own."),
        SettingDef::bool(
            "editor.smart_keys.pair_quotes",
            "Insert pair quote",
            "Editor/Smart Keys",
            true,
        )
        .help("Typing a quote where a string can start adds the closing quote; typing it at a string's end steps over it."),
        SettingDef::bool(
            "editor.completion.auto_popup",
            "Show suggestions as you type",
            "Editor/Smart Keys",
            true,
        )
        .help("Off, code completion opens only with Basic Completion (⌃Space); typing then narrows it as usual."),
        SettingDef::bool(
            "editor.smart_keys.surround",
            "Surround selection on typing quote or brace",
            "Editor/Smart Keys",
            true,
        ),
        SettingDef::bool(
            CAMEL_HUMPS,
            "Use \"CamelHumps\" words",
            "Editor/Smart Keys",
            false,
        )
        .help("Moving by word (⌥← and ⌥→) and deleting to a word's start or end stop at the humps of camelCase and snake_case names: parseHttpRequest is three words. The \"in Different CamelHumps Mode\" actions do the other."),
        SettingDef::bool(
            TEXT_DRAG_AND_DROP,
            "Enable Drag'n'Drop functionality in editor",
            "Editor/General",
            true,
        )
        .section("Mouse Control")
        .help("Selected text can be dragged to move it (⌥ copies), into another editor too. Off, pressing in a selection starts a new one."),
        SettingDef::bool(
            VIRTUAL_SPACE,
            "Allow placement of caret after end of line",
            "Editor/General",
            false,
        )
        .section("Virtual Space")
        .help("The caret can stand past the end of a line: → goes on past it, ↑ and ↓ keep their column on shorter lines, and a click there puts it there. Typing there fills the line with spaces up to it; Backspace there steps back."),
        SettingDef::bool(
            CAMEL_HUMPS_DOUBLE_CLICK,
            "Honor \"CamelHumps\" words settings when selecting on double click",
            "Editor/General",
            true,
        )
        .section("Mouse Control")
        .help("With Use \"CamelHumps\" words on (Smart Keys), a double-click selects the hump under the mouse rather than the whole name."),
        // On save (D-593), IntelliJ's Editor ▸ General ▸ On Save.
        SettingDef::choice(
            "editor.strip_trailing",
            "Remove trailing spaces on",
            "Editor/General",
            &[("modified", "Modified lines"), ("all", "All lines"), ("none", "None")],
            "modified",
        )
        .help("When a file is saved, the spaces and tabs at its lines' ends go: those of the lines changed since it was last saved, or every line."),
        SettingDef::bool(
            "editor.strip_keep_caret",
            "Keep trailing spaces on the caret line",
            "Editor/General",
            true,
        ),
        SettingDef::text(
            "editor.strip_skip",
            "Keep trailing spaces in these files",
            "Editor/General",
            "*.md; *.markdown",
        )
        .help("Name patterns (`*.md`), separated by `;`: files where trailing spaces mean something (two at a line's end break a Markdown line)."),
        SettingDef::text(
            "editor.soft_wrap_files",
            "Soft-wrap these files",
            "Editor/General",
            "*.md; *.txt; *.rst; *.adoc",
        )
        .help("Name patterns (`*.md`), separated by `;`. View ▸ Soft-Wrap turns it on or off in one editor."),
        SettingDef::bool(
            "editor.inlay_hints",
            "Show inlay hints",
            "Editor/Inlay Hints",
            true,
        )
        .help("Types and parameter names from the language server, shown in the code."),
        SettingDef::bool(
            "editor.code_vision.usages",
            "Show usages over declarations",
            "Editor/Inlay Hints",
            true,
        )
        .help("How many places use each declaration (\"3 usages\"), on a line over it, as the language server counts them. Click it to find them."),
        SettingDef::bool(
            "editor.code_vision.authors",
            "Show authors over declarations",
            "Editor/Inlay Hints",
            true,
        )
        .help("Who wrote most of each declaration, from Git's blame, and how many others changed it (\"Ann Lee +2\"). Click it to annotate the file."),
        SettingDef::bool(
            "editor.code_vision.implementations",
            "Show implementations over declarations",
            "Editor/Inlay Hints",
            true,
        )
        .help("How many implementations a trait, interface or abstract class (or one of their members) has (\"2 implementations\"), as the language server finds them. Click it to go to them."),
        SettingDef::choice(
            "editor.indent.kind",
            "Indent with",
            "Editor/Code Style",
            &[("spaces", "Spaces"), ("tabs", "Tabs")],
            "spaces",
        )
        .per_project(),
        SettingDef::int(
            "editor.indent.size",
            "Indent size",
            "Editor/Code Style",
            4,
            1,
            16,
        )
        .per_project(),
        SettingDef::list(
            INDENT_BY_LANGUAGE,
            "By language",
            "Editor/Code Style",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .per_project()
        .help("A language's own indent, one per line: its extension (or a file's whole name), a colon, then `tabs` or `spaces` and the size. For example `go: tabs 4`, `md: spaces 2`, `Makefile: tabs 8`."),
        SettingDef::bool(
            EDITORCONFIG,
            "Enable EditorConfig support",
            "Editor/Code Style",
            true,
        )
        .per_project()
        .help("A project's `.editorconfig` files set a file's indent, trailing spaces, final line break and right margin, over these settings."),
        SettingDef::bool(
            "editor.indent.detect",
            "Detect and use existing file indents",
            "Editor/Code Style",
            true,
        )
        .per_project(),
        // IntelliJ's Tools ▸ Diff & Merge (S15).
        SettingDef::bool(
            "merge.auto_apply_non_conflicting",
            "Automatically apply non-conflicting changes",
            "Tools/Diff & Merge",
            false,
        )
        .help("The merge tool takes every change that doesn't conflict as it opens, leaving only the conflicts."),
        // Passwords (S19, IntelliJ's Appearance & Behavior ▸ System
        // Settings ▸ Passwords).
        SettingDef::choice(
            PASSWORDS,
            "Save passwords",
            "Appearance & Behavior/System Settings/Passwords",
            &[
                ("keychain", "In the system's keychain"),
                ("memory", "Do not save, forget passwords after restart"),
            ],
            "keychain",
        )
        .help("Where accounts' tokens (GitHub) are kept. Forgetting them: you sign in again each time OxIDE starts. Git's own passwords are its credential helper's."),
        // Web Browsers (S19, IntelliJ's Tools ▸ Web Browsers and Preview).
        SettingDef::text(BROWSER, "Browser", "Tools/Web Browsers and Preview", "")
            .help("The browser Open in Browser uses, by its application's name (`Safari`, `Firefox`, `Google Chrome`). Empty: the system's default."),
        SettingDef::bool(
            BROWSER_RELOAD,
            "Reload pages when files change",
            "Tools/Web Browsers and Preview",
            true,
        )
        .help("A page opened through OxIDE's web server reloads itself when you save a file in the project."),
        // Formatter (S19, IntelliJ's Code Style ▸ Formatter).
        SettingDef::list(
            FORMAT_EXCLUDE,
            "Do not format",
            "Editor/Code Style",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .per_project()
        .section("Formatter")
        .help("Files Reformat Code and reformatting on save leave alone: patterns of their names or paths from the project's folder (`*.min.js`, `generated/**`)."),
        SettingDef::bool(
            FORMAT_MARKERS,
            "Turn formatter on/off with markers in code comments",
            "Editor/Code Style",
            false,
        )
        .section("Formatter")
        .help("Lines between a comment with `@formatter:off` and one with `@formatter:on` keep their layout."),
        // Startup Tasks (S19, IntelliJ's Tools ▸ Startup Tasks): per
        // project, once it's trusted.
        SettingDef::list(
            STARTUP_TASKS,
            "Run on startup",
            "Tools/Startup Tasks",
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .per_project()
        .help("Run configurations (by name) started when the project opens, once it's trusted, in their order."),
        // S19: IntelliJ's other Diff & Merge settings.
        SettingDef::int(DIFF_CONTEXT, "Context lines", "Tools/Diff & Merge", 4, 0, 50)
            .help("How many unchanged lines stay around each change when Collapse Unchanged Fragments hides the rest."),
        SettingDef::bool(
            DIFF_NEXT_FILE,
            "Go to the next file after reaching the last change",
            "Tools/Diff & Merge",
            true,
        )
        .help("In a diff of one of several files (a commit's, a comparison's), Next Difference past the last change opens the next file's."),
        // Actions on Save (D-593), IntelliJ's Tools ▸ Actions on Save:
        // on an explicit save (⌘S), per project.
        SettingDef::bool(
            "save.reformat",
            "Reformat code",
            "Tools/Actions on Save",
            false,
        )
        .help("When you save with ⌘S, each changed file is reformatted first, by its language's formatter.")
        .per_project(),
        SettingDef::bool(
            "save.optimize_imports",
            "Optimize imports",
            "Tools/Actions on Save",
            false,
        )
        .help("When you save with ⌘S, each changed file's unused imports go first (and its imports are sorted, where its language does that).")
        .per_project(),
        // Trusted Locations (D-750), a list since D-782, where IntelliJ
        // has it: their projects open trusted.
        SettingDef::list(
            crate::trust::LOCATIONS,
            "Trusted locations",
            "Build, Execution, Deployment/Trusted Locations",
            oxide_ui::kit::widgets::ListItems::Folders,
        )
        .help("Projects in these folders, and in folders inside them, open trusted, without asking: OxIDE runs their build tools, language servers and configurations. Add a folder with +, remove the selected ones with −, and edit one in place to type a path (`~` is your home folder). Other projects open in Safe Mode until you trust them."),
        // The project's environment variables (D-751), RustRover's
        // Environment Variables, for everything run for the project.
        SettingDef::text(
            PROJECT_ENV,
            "Environment variables",
            "Build, Execution, Deployment/Environment Variables",
            "",
        )
        .help("Set for everything OxIDE runs for the project: run configurations, tests, builds, debugging, language servers and the build tools' syncs. `NAME=value` pairs separated by `;`, e.g. `LOG_LEVEL=debug;TARGET_DIR=out`; a configuration's own variables win.")
        .per_project(),
        // Commit Checks' Cleanup (D-713), IntelliJ's "Cleanup".
        SettingDef::bool("commit.check.cleanup", "Cleanup", "Version Control/Commit", false)
            .section("Commit Checks")
            .help("Applies Code Cleanup's fixes (the cleanup inspections of the profile in use) to the files being committed.")
            .per_project(),
        SettingDef::bool("save.cleanup", "Run code cleanup", "Tools/Actions on Save", false)
            .help("When you save with ⌘S, the changed file's problems whose inspections are cleanup ones (Settings ▸ Editor ▸ Inspections) are fixed first.")
            .per_project(),
        // Builds (D-614): IntelliJ's Compiler page's option.
        // The Debugger page (S19, IntelliJ's Build, Execution, Deployment
        // ▸ Debugger).
        SettingDef::bool(
            crate::debug::SHOW_ON_BREAKPOINT,
            "Show debug window on breakpoint",
            crate::debug::SETTINGS_PAGE,
            true,
        )
        .help("When the program stops at a breakpoint, the Debug window opens if it's hidden."),
        SettingDef::bool(
            crate::debug::FOCUS_ON_BREAKPOINT,
            "Focus application on breakpoint",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .help("When the program stops at a breakpoint, OxIDE comes to the front of other apps."),
        SettingDef::bool(
            crate::debug::HIDE_ON_END,
            "Hide debug window on process termination",
            crate::debug::SETTINGS_PAGE,
            false,
        ),
        SettingDef::bool(
            crate::debug::CENTER_EXECUTION_POINT,
            "Scroll execution point to center",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .help("At each stop and step, the line the program is on is scrolled to the middle of the editor."),
        SettingDef::bool(
            crate::debug::CLICK_RUNS_TO_CURSOR,
            "Click line number to perform run to cursor",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .help("While the program is stopped, clicking a line number runs to that line instead of adding a breakpoint. Shift-click, ⌥-click and the right button still work on breakpoints."),
        SettingDef::choice(
            crate::debug::REMOVE_BREAKPOINT,
            "Remove breakpoint",
            crate::debug::SETTINGS_PAGE,
            &[
                ("click", "Click with left mouse button"),
                ("middle", "Click with middle mouse button"),
            ],
            "click",
        )
        .help("With the middle button, a left click on a breakpoint turns it on or off instead of removing it."),
        SettingDef::bool(
            crate::debug::HOVER_VALUES,
            "Show value tooltip on mouse hover",
            crate::debug::SETTINGS_PAGE,
            true,
        )
        .section("Data Views")
        .help("While the program is stopped, resting the mouse on an expression shows its value. ⌥-click and Quick Evaluate Expression show it either way."),
        SettingDef::choice(
            crate::debug::CONSOLE_SHOWS,
            "Debugger console shows",
            crate::debug::SETTINGS_PAGE,
            &[
                ("all", "All messages"),
                ("warnings", "Warnings and errors"),
                ("errors", "Errors"),
            ],
            "all",
        )
        .section("Data Views")
        .help("The messages the debugger console shows: errors are `console.error`'s and the program's standard error, warnings the adapter's important messages. What you type, and its answers, always show."),
        SettingDef::bool(
            crate::debug::HEX,
            "Show integers as hex",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .section("Data Views")
        .help("Variables, watches and values are shown in hexadecimal, where the debugger can format them so. The Variables menu's View as Hex switches it too."),
        // The Debug window's layout (S22): its More ▸ Layout Settings and
        // Toolbar set these.
        SettingDef::bool(
            crate::debug::SEPARATE_WATCHES,
            "Separate Watches",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .section("Debug Window")
        .help("The watches in a tab of their own beside Threads & Variables, rather than above the variables."),
        SettingDef::bool(
            crate::debug::HIDE_FRAMES,
            "Hide frames",
            crate::debug::SETTINGS_PAGE,
            false,
        )
        .section("Debug Window")
        .help("Threads & Variables shows the variables alone, without the thread picker and frames."),
        SettingDef::list(
            crate::debug::HIDDEN_VIEWS,
            "Hidden views",
            crate::debug::SETTINGS_PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .section("Debug Window")
        .help("The Debug window's tabs left out, by title (Console, Memory View…); its More ▸ Layout Settings ticks and unticks them."),
        SettingDef::list(
            crate::debug::VIEW_ORDER,
            "Views' order",
            crate::debug::SETTINGS_PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .section("Debug Window")
        .help("The Debug window's tabs in the order they were dragged to, by title."),
        SettingDef::list(
            crate::debug::HIDDEN_TOOLS,
            "Hidden toolbar buttons",
            crate::debug::SETTINGS_PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .section("Debug Window")
        .help("The Debug window's toolbar buttons left out, by title (Step Out, Mute Breakpoints…); its More ▸ Toolbar ticks and unticks them."),
        SettingDef::bool(
            "build.show_first_error",
            "Automatically show first error in editor",
            "Build, Execution, Deployment/Build",
            true,
        )
        .help("When a build fails, its first error opens in the editor."),
        // The test runner's options (S19, its Test Runner Settings menu).
        SettingDef::choice(
            crate::test_runner::SORT_KEY,
            "Sort test results",
            "Build, Execution, Deployment/Build",
            &[
                ("run", "As they ran"),
                ("name", "Alphabetically"),
                ("duration", "By duration"),
            ],
            "run",
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[0].0,
            crate::test_runner::PREF_KEYS[0].1,
            "Build, Execution, Deployment/Build",
            true,
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[1].0,
            crate::test_runner::PREF_KEYS[1].1,
            "Build, Execution, Deployment/Build",
            true,
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[2].0,
            crate::test_runner::PREF_KEYS[2].1,
            "Build, Execution, Deployment/Build",
            false,
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[3].0,
            crate::test_runner::PREF_KEYS[3].1,
            "Build, Execution, Deployment/Build",
            false,
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[4].0,
            crate::test_runner::PREF_KEYS[4].1,
            "Build, Execution, Deployment/Build",
            false,
        )
        .section("Testing"),
        SettingDef::bool(
            crate::test_runner::PREF_KEYS[5].0,
            crate::test_runner::PREF_KEYS[5].1,
            "Build, Execution, Deployment/Build",
            false,
        )
        .section("Testing"),
        // Rerun Automatically's delay (D-625), IntelliJ's Set AutoTest
        // Delay.
        SettingDef::int(
            "test.autotest_delay",
            "AutoTest delay (seconds)",
            "Build, Execution, Deployment/Build",
            3,
            0,
            60,
        )
        .section("Testing")
        .help("How long after a file changes a test run with Rerun Automatically on runs again. The test runner's Test Runner Settings ▸ Set Auto-Test Delay sets it for the project.")
        .per_project(),
        // Live Templates' "By default expand with" (D-643), on the
        // page's own form.
        SettingDef::choice(
            crate::live_templates::EXPAND_WITH_KEY,
            "By default expand with",
            crate::settings_dialog::LIVE_TEMPLATES_PAGE,
            &[("Tab", "Tab"), ("Enter", "Enter"), ("Space", "Space")],
            "Tab",
        )
        .help("The key that expands a live template's abbreviation, for the templates that don't choose their own."),
        // Edit Configurations' Temporary configurations limit (S19).
        SettingDef::int(
            crate::run_configs::TEMPORARY_LIMIT_KEY,
            "Temporary configurations limit",
            "Advanced Settings",
            crate::run_configs::TEMPORARY_LIMIT as i64,
            1,
            100,
        )
        .section("Run/Debug")
        .help("How many configurations made by running a ▶ are kept before the oldest goes. Save one to keep it."),
        // IntelliJ's Advanced Settings ▸ Run/Debug (D-642).
        SettingDef::bool(
            "run.confirm_rerun",
            "Confirm rerun with process termination",
            "Advanced Settings",
            true,
        )
        .section("Run/Debug")
        .help("Running a configuration that doesn't allow multiple instances while it runs asks before stopping the running one."),
        // IntelliJ's Advanced Settings ▸ IDE: Local History's retention
        // (D-816); 0 turns it off.
        SettingDef::int(
            crate::history::DAYS_KEY,
            "Duration of storing changes in Local History (days)",
            "Advanced Settings",
            crate::history::KEEP_DAYS as i64,
            0,
            365,
        )
        .section("IDE")
        .help("How long Local History keeps files' versions, deletions and labels. 0 turns Local History off. Takes effect when the project next opens; what's older goes then."),
        // Version Control.
        SettingDef::text(
            "git.path",
            "Path to Git executable",
            "Version Control/Git",
            "git",
        )
        .help("Used for commits, pushes and the like; reads don't need it."),
        SettingDef::bool(
            "git.fetch_on_start",
            "Fetch when the project opens",
            "Version Control/Git",
            false,
        )
        .per_project(),
        // S19, IntelliJ's.
        SettingDef::choice(
            "git.fetch_tags",
            "Fetch tags",
            "Version Control/Git",
            &[
                ("auto", "Auto (those on the branches fetched)"),
                ("always", "All tags"),
                ("never", "No tags"),
            ],
            "auto",
        ),
        SettingDef::int(
            "git.fetch_every",
            "Fetch in the background every (minutes)",
            "Version Control/Git",
            0,
            0,
            1440,
        )
        .help("Fetches the remotes while the project's open, so incoming commits show in the log and the branches popup without asking. 0 doesn't.")
        .per_project(),
        SettingDef::bool(
            "git.check_server_conflicts",
            "Check for conflicts with the server",
            "Version Control/Git",
            true,
        )
        .help("After a background fetch, files you've changed that incoming commits change too are named, so you can update before they conflict."),
        // Directory Mappings (S16), IntelliJ's Version Control page.
        SettingDef::bool(
            "vcs.detect_roots",
            "Use every Git repository found inside the project",
            "Version Control/Directory Mappings",
            true,
        )
        .help("The repositories in the project's folders (libraries, submodules, side projects) are version-controlled with it: their changes in the Commit window, their files' colors and markers. Off, only the project's repository and the folders below are, and a repository found besides them is pointed out.")
        .per_project(),
        SettingDef::bool(
            "git.sync_branches",
            "Execute branch operations on all roots",
            "Version Control/Directory Mappings",
            true,
        )
        .help("With several repositories: checking out a branch checks it out in every repository that has it, and a new branch is made in each, as IntelliJ's synchronous branch control.")
        .per_project(),
        SettingDef::bool(
            "vcs.group_by_repository",
            "Group changes by repository",
            "Version Control/Directory Mappings",
            true,
        )
        .help("With several repositories: the Commit window shows each group's files under a node per repository, as IntelliJ's Group By ▸ Repository.")
        .per_project(),
        SettingDef::list(
            "vcs.roots",
            "Other repository roots",
            "Version Control/Directory Mappings",
            oxide_ui::kit::widgets::ListItems::Folders,
        )
        .help("Folders that are Git repositories of their own, version-controlled with the project. A path may be relative to the project (`libs/parser`).")
        .per_project(),
        SettingDef::list(
            "vcs.ignored_roots",
            "Repositories not to point out",
            "Version Control/Directory Mappings",
            oxide_ui::kit::widgets::ListItems::Folders,
        )
        .help("Repositories found in the project that you chose to leave out (Ignore, in the notification).")
        .per_project(),
        SettingDef::text(
            "git.worktree_setup",
            "New worktree setup command",
            "Version Control/Git",
            "",
        )
        .help("Run in each new worktree's folder, in the Terminal (New Worktree's Setup command, remembered).")
        .per_project(),
        SettingDef::bool(
            "git.restore_workspace",
            "Restore workspace when switching branches",
            "Version Control/Git",
            true,
        )
        .help("Each branch keeps its open files, run configuration and breakpoints: switching saves the old branch's and brings back the new one's.")
        .per_project(),
        SettingDef::bool(
            "git.update_dialog",
            "Show the Update Project dialog",
            "Version Control/Git",
            true,
        )
        .help("Off: Update Project (⌘T) updates at once, the way chosen below."),
        SettingDef::choice(
            "git.update_save",
            "Clean working tree before update",
            "Version Control/Git",
            &[("stash", "Using stash"), ("shelve", "Using shelve")],
            "stash",
        )
        .per_project(),
        SettingDef::bool(
            "git.status_colors",
            "Color file names by their status",
            "Version Control/Git",
            true,
        ),
        // S19, IntelliJ's.
        SettingDef::bool(
            "git.highlight_folders",
            "Highlight folders that contain changed files",
            "Version Control/Git",
            false,
        )
        .help("In the Project view, a folder with changed files in it (at any depth) is named in the changed color."),
        SettingDef::int(
            "git.recent_days",
            "Highlight files committed in the last (days)",
            "Version Control/Git",
            0,
            0,
            365,
        )
        .help("Files that commits in these days changed are named in their own color in the Project view, unless changed now. 0 doesn't."),
        SettingDef::bool(
            "git.signoff",
            "Sign off commits",
            "Version Control/Commit",
            false,
        )
        .help("Adds a Signed-off-by line (git commit --signoff).")
        .per_project(),
        SettingDef::bool(
            "git.run_hooks",
            "Run Git hooks",
            "Version Control/Commit",
            true,
        )
        .help("Off: commits skip the repository's pre-commit and commit-msg hooks (git commit --no-verify). Commit Options offers it when the repository has hooks.")
        .per_project(),
        // Commit checks (D-652), IntelliJ's `VcsConfiguration`: Reformat
        // and Optimize imports off, Analyze code and Check TODO on, those
        // two run after the commit.
        SettingDef::bool(
            "commit.check.reformat",
            "Reformat code",
            "Version Control/Commit",
            false,
        )
        .section("Commit Checks")
        .help("Formats the files being committed before the commit.")
        .per_project(),
        SettingDef::bool(
            "commit.check.imports",
            "Optimize imports",
            "Version Control/Commit",
            false,
        )
        .section("Commit Checks")
        .help("Optimizes the imports of the files being committed before the commit.")
        .per_project(),
        SettingDef::bool(
            "commit.check.analyze",
            "Analyze code",
            "Version Control/Commit",
            true,
        )
        .section("Commit Checks")
        .help("Looks for errors and warnings in the files being committed.")
        .per_project(),
        SettingDef::bool(
            "commit.check.todo",
            "Check TODO",
            "Version Control/Commit",
            true,
        )
        .section("Commit Checks")
        .help("Looks for TODO and FIXME comments added or changed by the commit.")
        .per_project(),
        // Run Tests (S22, IntelliJ's advanced check): a configuration run
        // before the commit (or after, with the advanced checks).
        SettingDef::bool(
            "commit.check.tests",
            "Run Tests",
            "Version Control/Commit",
            false,
        )
        .section("Commit Checks")
        .help("Runs the configuration below before the commit; if it fails (an exit code other than 0), asks whether to commit anyway.")
        .per_project(),
        SettingDef::text(
            "commit.check.tests_config",
            "Tests configuration",
            "Version Control/Commit",
            "",
        )
        .section("Commit Checks")
        .help("The run configuration Run Tests runs, by name (Commit Options lists them).")
        .per_project(),
        SettingDef::bool(
            "commit.postpone_slow_checks",
            "Run advanced checks after a commit is done",
            "Version Control/Commit",
            true,
        )
        .section("Commit Checks")
        .help("Analyze code, Check TODO and Run Tests run after the commit: failed checks will not prevent a commit.")
        .per_project(),
        // Spelling (D-725): the Typo inspection's options, IntelliJ's,
        // and the project's words; edited on Settings ▸ Editor ▸ Natural
        // Languages ▸ Spelling.
        SettingDef::bool(crate::spell::CODE_KEY, "Process code", crate::spell::PAGE, true)
            .help("Checks declared names: functions, types, fields, parameters."),
        SettingDef::bool(
            crate::spell::LITERALS_KEY,
            "Process literals",
            crate::spell::PAGE,
            true,
        )
        .help("Checks string literals."),
        SettingDef::bool(
            crate::spell::COMMENTS_KEY,
            "Process comments",
            crate::spell::PAGE,
            true,
        )
        .help("Checks comments."),
        SettingDef::text(crate::spell::PROJECT_KEY, "Project words", crate::spell::PAGE, "")
            .per_project(),
        // The English spelling checks (bundled: American or British),
        // chosen on Settings ▸ Editor ▸ Natural Languages.
        SettingDef::choice_with(
            crate::spell::ENGLISH_KEY,
            "English",
            crate::languages_page::PAGE,
            crate::languages_page::english_choices,
            "",
        )
        .help("The English spelling checks: the interface's (the system's when the interface isn't English), American or British."),
        // The inspection profile in use and Project Default (D-710),
        // edited on Settings ▸ Editor ▸ Inspections.
        SettingDef::text(
            crate::inspections::CURRENT_KEY,
            "Inspection profile",
            crate::inspections::PAGE,
            "",
        )
        .per_project(),
        SettingDef::text(
            crate::inspections::PROJECT_KEY,
            "Project Default",
            crate::inspections::PAGE,
            "",
        )
        .per_project(),
        // The commit message (D-651), IntelliJ's Version Control ▸
        // Commit: its inspections (off to start, as IntelliJ's), its right
        // margin, and what follows a commit.
        SettingDef::bool(
            "commit.clear_initial_message",
            "Clear initial commit message",
            "Version Control/Commit",
            false,
        )
        .section("Commit message")
        .help("After a commit, the message box is left empty rather than filled with the commit.template.")
        .per_project(),
        SettingDef::bool(
            "commit.inspect_blank_line",
            "Blank line between subject and body",
            "Version Control/Commit",
            false,
        )
        .section("Commit message inspections")
        .per_project(),
        SettingDef::bool(
            "commit.inspect_subject",
            "Limit subject line",
            "Version Control/Commit",
            false,
        )
        .section("Commit message inspections")
        .per_project(),
        SettingDef::int(
            "commit.subject_margin",
            "Subject right margin",
            "Version Control/Commit",
            72,
            1,
            500,
        )
        .section("Commit message inspections")
        .per_project(),
        SettingDef::bool(
            "commit.inspect_body",
            "Limit body line",
            "Version Control/Commit",
            false,
        )
        .section("Commit message inspections")
        .per_project(),
        SettingDef::int(
            "commit.body_margin",
            "Body right margin",
            "Version Control/Commit",
            72,
            1,
            500,
        )
        .section("Commit message inspections")
        .per_project(),
        SettingDef::bool(
            "commit.show_margin",
            "Show right margin",
            "Version Control/Commit",
            true,
        )
        .section("Commit message inspections")
        .help("A line at the body's right margin in the message box.")
        .per_project(),
        SettingDef::bool(
            "commit.wrap_typing",
            "Wrap when typing reaches right margin",
            "Version Control/Commit",
            false,
        )
        .section("Commit message inspections")
        .help("Typing past the body's right margin moves the word to a new line.")
        .per_project(),
        // The staging area (D-655), IntelliJ's Enable staging area (off
        // to start) and its View Options' Commit All when Nothing Is
        // Staged (on to start).
        SettingDef::bool(
            "git.staging_area",
            "Enable staging area",
            "Version Control/Git",
            false,
        )
        .help("The Commit tool window shows what's staged and what isn't instead of checkboxes, and Commit commits what's staged. The gutter marks staged lines hollow.")
        .per_project(),
        SettingDef::bool(
            "git.commit_all_when_nothing_staged",
            "Commit All when Nothing Is Staged",
            "Version Control/Git",
            true,
        )
        .help("With the staging area on and nothing staged, Commit (then \"Commit All\") commits every change to tracked files.")
        .per_project(),
        SettingDef::bool(
            "git.change_markers",
            "Mark changed lines in the gutter",
            "Version Control/Git",
            true,
        ),
        // Push (D-650), IntelliJ's Version Control ▸ Git.
        SettingDef::choice(
            "git.update_method",
            "Update method",
            "Version Control/Git",
            &[("merge", "Merge"), ("rebase", "Rebase")],
            "merge",
        )
        .section("Update")
        .help("How Update Project (⌘T) brings in what arrived, and how a rejected push updates the branch before pushing again when it does so without asking.")
        .per_project(),
        SettingDef::bool(
            "git.auto_update_on_push_rejected",
            "Auto-update if push of the current branch was rejected",
            "Version Control/Git",
            false,
        )
        .section("Push")
        .per_project(),
        SettingDef::bool(
            "git.push_dialog",
            "Show Push dialog for Commit and Push",
            "Version Control/Git",
            true,
        )
        .section("Push")
        .per_project(),
        SettingDef::bool(
            "git.push_dialog_protected_only",
            "Show Push dialog only when committing to protected branches",
            "Version Control/Git",
            false,
        )
        .section("Push")
        .per_project(),
        SettingDef::text(
            "git.protected_branches",
            "Protected branches:",
            "Version Control/Git",
            "master, main",
        )
        .section("Push")
        .help("Branches that can't be force-pushed and whose pushed commits can't be rewritten. Comma-separated; each a regular expression for the whole name.")
        .per_project(),
        SettingDef::bool(
            "git.github_protection_rules",
            "Load branch protection rules from GitHub",
            "Version Control/Git",
            true,
        )
        .section("Push")
        .help("Adds the GitHub repository's protected branches (read with the GitHub CLI, `gh`, when it's installed and signed in).")
        .per_project(),
        SettingDef::bool(
            "git.force_with_lease",
            "Use '--force-with-lease' when calling force push from IDE instead of just '--force'",
            "Advanced Settings",
            true,
        )
        .section("Version Control. Git"),
    ];
    // Each page's sections (D-324), as OpenIDEA's titled separators.
    const SECTIONS: &[(&str, &str)] = &[
        ("appearance.breadcrumbs", "Editor Tabs"),
        (NAVIGATION_BAR, "Editor Tabs"),
        ("appearance.compact", "UI Options"),
        ("appearance.blur_panel_edges", "UI Options"),
        ("appearance.tree_indent_guides", "UI Options"),
        ("appearance.tool_window_sizes", "UI Options"),
        ("appearance.scrollbars", "UI Options"),
        (crate::viewers::TRACKPAD_PANS_KEY, "UI Options"),
        ("editor.minimap", "Appearance"),
        ("editor.caret_blink", "Appearance"),
        ("editor.line_numbers", "Appearance"),
        ("editor.whitespace", "Appearance"),
        ("editor.semantic_highlighting", "Appearance"),
        (AFTER_CARET_LINE, "Appearance"),
        ("editor.special_chars", "Appearance"),
        ("editor.scrollbar_lens", "Appearance"),
        ("editor.method_separators", "Appearance"),
        ("editor.right_margin.show", "Appearance"),
        ("editor.right_margin", "Appearance"),
        ("editor.font.zoom_gestures", "Mouse Control"),
        ("editor.highlight_usages", "Highlight on Caret Movement"),
        ("editor.auto_import.on_the_fly", "Auto Import"),
        ("editor.auto_import.paste", "Auto Import"),
        ("editor.preview_tab", "Editor Tabs"),
        ("editor.sticky_lines", "Sticky Lines"),
        ("editor.sticky_lines_max", "Sticky Lines"),
        ("editor.soft_wrap_files", "Soft Wraps"),
        ("editor.strip_trailing", "On Save"),
        ("editor.strip_keep_caret", "On Save"),
        ("editor.strip_skip", "On Save"),
        ("editor.indent.kind", "Indents"),
        ("editor.indent.size", "Indents"),
        ("editor.indent.detect", "Indents"),
        ("git.path", "Executable"),
        ("git.fetch_on_start", "Updates"),
        ("git.fetch_tags", "Updates"),
        ("git.fetch_every", "Updates"),
        ("git.check_server_conflicts", "Updates"),
        ("git.update_dialog", "Update"),
        ("git.update_save", "Update"),
        ("git.status_colors", "Changes"),
        ("git.highlight_folders", "Changes"),
        ("git.recent_days", "Changes"),
        ("git.change_markers", "Changes"),
    ];
    defs.into_iter()
        .map(|d| match SECTIONS.iter().find(|(k, _)| *k == d.key) {
            Some((_, sec)) => d.section(sec),
            None => d,
        })
        // Alert sounds (D-377).
        .chain(crate::sounds::settings())
        .chain(crate::terminal::settings())
        // The MCP server (D-693) and agents' MCP servers (D-694).
        .chain(crate::agent_pages::settings())
        // HTTP Proxy and external diff and merge tools (S21).
        .chain(crate::proxy::settings())
        .chain(crate::external_diff::settings())
        // Voice input (S21).
        .chain(crate::voice::settings())
        // Diagrams' layout (S21).
        .chain(crate::diagrams::settings())
        .chain(crate::reload::settings())
        // Copyright (S23).
        .chain(crate::copyright::settings())
        // Adding new files to Git (S24).
        .chain(crate::git_add::settings())
        .chain(crate::vcs_choice::settings())
        .chain(crate::vcs_locks::settings())
        // The Commit window's view (S24).
        .chain(crate::commit_view::settings())
        // Commit warnings (S24).
        .chain(crate::commit_warnings::settings())
        .chain(crate::gpg::settings())
        .chain(crate::companion::settings())
        .chain(crate::diff_settings::settings())
        .chain(crate::merge_review::settings())
        .chain(crate::log_options::settings())
        .chain(crate::annotate_options::settings())
        .chain(crate::issue_links::settings())
        .chain(crate::file_drops::settings())
        .chain(crate::preview_look::settings())
        .chain(crate::postfix::settings())
        .chain(crate::analysis::settings())
        // Grammar (S23).
        .chain(crate::spell::grammar::settings())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shared project settings (S21): written as `settings.toml` writes
    /// keys, read back flat, nested tables too; only the project's own
    /// keys are adopted.
    #[test]
    fn shared_project_settings_round_trip() {
        let root = std::env::temp_dir().join(format!("oxide-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(read_shared(&root).is_none());
        let mut v = BTreeMap::new();
        v.insert("editor.indent.size".to_string(), Value::from(2));
        write_shared(&root, &v).unwrap();
        assert_eq!(read_shared(&root).unwrap().unwrap(), v);
        std::fs::write(
            shared_file(&root),
            "[editor.indent]\nsize = 8\n\n[editor]\nminimap = true\n",
        )
        .unwrap();
        let read = read_shared(&root).unwrap().unwrap();
        assert_eq!(read["editor.indent.size"], Value::from(8));
        let mut s = Settings::new(platform());
        s.set_project_values(read);
        assert_eq!(s.int("editor.indent.size"), 8);
        assert!(
            !s.project_values().contains_key("editor.minimap"),
            "not a project setting"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Only what was changed here is written: what a pull brought and a
    /// newer OxIDE's settings stay, and so does a file that can't be read.
    #[test]
    fn shared_project_settings_keep_the_rest() {
        let root = dir();
        let map = |all: &[(&str, i64)]| -> BTreeMap<String, Value> {
            let all = all.iter();
            all.map(|(k, v)| (k.to_string(), Value::from(*v))).collect()
        };
        let before = map(&[("a", 1), ("b", 1)]);
        let now = map(&[("a", 2), ("c", 3)]);
        update_shared(&root, &before, &now).unwrap();
        assert!(!shared_file(&root).exists(), "not shared");

        write_shared(&root, &map(&[("a", 1), ("b", 1), ("new", 9)])).unwrap();
        update_shared(&root, &before, &now).unwrap();
        let read = || read_shared(&root).unwrap().unwrap();
        assert_eq!(read(), map(&[("a", 2), ("c", 3), ("new", 9)]));

        // Nothing changed: not written again, comments and all.
        let own = "# Ours\nb = 5\n";
        std::fs::write(shared_file(&root), own).unwrap();
        update_shared(&root, &now, &now).unwrap();
        let text = || std::fs::read_to_string(shared_file(&root)).unwrap();
        assert_eq!(text(), own);

        std::fs::write(shared_file(&root), "a = = 1\n").unwrap();
        assert!(update_shared(&root, &before, &now).is_err());
        assert_eq!(text(), "a = = 1\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A project that shares its settings, opened here for the first time:
    /// they're used, and the file is left as it was (D-1798565681).
    #[test]
    fn a_new_clones_shared_settings_are_used_and_kept() {
        let root = dir().join("clone");
        std::fs::create_dir_all(root.join(".oxide")).unwrap();
        let own = "# The team's\n[editor.indent]\nsize = 3\n";
        std::fs::write(shared_file(&root), own).unwrap();
        let text = || std::fs::read_to_string(shared_file(&root)).unwrap();
        crate::state::with_test_data_dir(&root.with_extension("state"), || {
            let open = || {
                let mut tree = oxide_ui::kit::WidgetTree::new();
                let mut wb = crate::Workbench::build(
                    &mut tree,
                    root.clone(),
                    Vec::new(),
                    Box::new(|_| Box::new(|_| Vec::new())),
                );
                wb.restore_state(&mut tree);
                (tree, wb)
            };
            let (mut tree, mut wb) = open();
            assert_eq!(wb.settings.int("editor.indent.size"), 3);
            wb.save_state(&mut tree);
            assert_eq!(text(), own);

            // One changed here is shared; one a pull brings meanwhile stays.
            std::fs::write(shared_file(&root), format!("{own}\n[x]\ny = 1\n")).unwrap();
            let mut values = wb.settings.project_values();
            values.insert("editor.indent.size".into(), Value::from(5));
            wb.settings.set_project_values(values);
            wb.save_state(&mut tree);
            let read = read_shared(&root).unwrap().unwrap();
            assert_eq!(read["editor.indent.size"], Value::from(5));
            assert_eq!(read["x.y"], Value::from(1));
            assert_eq!(open().1.settings.int("editor.indent.size"), 5);
        });
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// A setting changed while the shared file can't be read: said once,
    /// and shared once the file is mended, by a later window too.
    #[test]
    fn a_change_waits_for_a_shared_file_that_cant_be_read() {
        let root = dir().join("broken");
        std::fs::create_dir_all(root.join(".oxide")).unwrap();
        let write = |text: &str| std::fs::write(shared_file(&root), text).unwrap();
        let size = "editor.indent.size";
        write("[editor.indent]\nsize = 3\n");
        crate::state::with_test_data_dir(&root.with_extension("state"), || {
            let open = || {
                let mut tree = oxide_ui::kit::WidgetTree::new();
                let mut wb = crate::Workbench::build(
                    &mut tree,
                    root.clone(),
                    Vec::new(),
                    Box::new(|_| Box::new(|_| Vec::new())),
                );
                wb.restore_state(&mut tree);
                (tree, wb)
            };
            let (mut tree, mut wb) = open();
            write("<<<<<<<\n");
            wb.settings.set(size, Some(Value::from(5)), Scope::Project);
            wb.save_state(&mut tree);
            assert!(wb.notice.take().unwrap().contains("Can't share"));
            wb.save_state(&mut tree);
            assert_eq!(wb.notice, None, "said once");
            // Still broken as it's opened again.
            let (mut tree, mut wb) = open();
            assert_eq!(wb.settings.int(size), 5);
            wb.save_state(&mut tree);
            write("[editor.indent]\nsize = 3\n\n[x]\ny = 1\n");
            let (mut tree, mut wb) = open();
            assert_eq!(wb.settings.int(size), 5);
            wb.save_state(&mut tree);
            let read = read_shared(&root).unwrap().unwrap();
            assert_eq!((&read[size], &read["x.y"]), (&5.into(), &1.into()));
            // Shared now: the file wins again.
            write("[editor.indent]\nsize = 2\n");
            assert_eq!(open().1.settings.int(size), 2);
        });
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-settings-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn defaults_global_and_project_values() {
        let mut s = Settings::default();
        assert!(s.bool("editor.minimap"), "the default");
        assert!(s.set("editor.minimap", Some(Value::Bool(false)), Scope::Global));
        assert!(!s.bool("editor.minimap"));
        // Not overridable per project: refused.
        assert!(!s.set("editor.minimap", Some(Value::Bool(true)), Scope::Project));
        // A project override wins.
        s.set("editor.indent.size", Some(Value::from(8)), Scope::Global);
        s.set("editor.indent.size", Some(Value::from(2)), Scope::Project);
        assert_eq!(s.int("editor.indent.size"), 2);
        s.set("editor.indent.size", None, Scope::Project);
        assert_eq!(s.int("editor.indent.size"), 8);
        // Clamped, and checked.
        s.set("editor.indent.size", Some(Value::from(99)), Scope::Global);
        assert_eq!(s.int("editor.indent.size"), 16);
        assert!(!s.set(
            "editor.indent.kind",
            Some(Value::from("wobbly")),
            Scope::Global
        ));
        // Back to the default: not stored.
        s.set("editor.minimap", Some(Value::Bool(true)), Scope::Global);
        assert_eq!(s.get_in("editor.minimap", Scope::Global), None);
    }

    /// The problem checkbox turned off (D-598) carries over as Nothing
    /// after the caret's line (D-1152), and the old key isn't written
    /// again; on (or the new one set too), the new setting's own value.
    #[test]
    fn a_replaced_setting_carries_over() {
        let d = dir();
        let f = d.join("settings.toml");
        std::fs::write(&f, "[editor]\ninline_problems = false\n").unwrap();
        let mut s = Settings::default();
        s.load(&f);
        assert_eq!(s.text(AFTER_CARET_LINE), "nothing");
        s.save().unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains("inline_problems"), "{text}");
        assert!(text.contains("after_caret_line = \"nothing\""), "{text}");
        std::fs::write(&f, "[editor]\ninline_problems = true\n").unwrap();
        s.load(&f);
        assert_eq!(s.text(AFTER_CARET_LINE), "problem");
        std::fs::write(
            &f,
            "[editor]\ninline_problems = false\nafter_caret_line = \"blame\"\n",
        )
        .unwrap();
        s.load(&f);
        assert_eq!(s.text(AFTER_CARET_LINE), "blame");
    }

    #[test]
    fn the_file_is_nested_tables_and_reloads_when_edited() {
        let d = dir();
        let f = d.join("settings.toml");
        let mut s = Settings::default();
        s.load(&f);
        s.set("editor.minimap", Some(Value::Bool(false)), Scope::Global);
        s.set("editor.font.size", Some(Value::from(15)), Scope::Global);
        s.save().unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("[editor]"), "{text}");
        assert!(text.contains("minimap = false"), "{text}");
        assert!(
            !text.contains("caret_blink"),
            "defaults aren't written: {text}"
        );
        // Edited by hand: picked up.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            &f,
            "[editor]\nminimap = true\nfuture_thing = 3\n[editor.font]\nsize = 17\n",
        )
        .unwrap();
        let v = s.version();
        assert!(s.reload_if_changed());
        assert!(s.version() > v);
        assert!(s.bool("editor.minimap"));
        assert_eq!(s.int("editor.font.size"), 17);
        // An unknown key survives a save.
        s.save().unwrap();
        assert!(
            std::fs::read_to_string(&f)
                .unwrap()
                .contains("future_thing = 3")
        );
        // Bad TOML: an error, the values kept.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&f, "[editor\n").unwrap();
        s.reload_if_changed();
        assert!(s.error.is_some());
        assert_eq!(s.int("editor.font.size"), 17);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn declared_later_adopts_what_the_file_had() {
        let d = dir();
        let f = d.join("settings.toml");
        std::fs::write(&f, "[lang]\nthing = true\n").unwrap();
        let mut s = Settings::default();
        s.load(&f);
        assert!(!s.bool("lang.thing"), "undeclared");
        s.declare(vec![SettingDef::bool(
            "lang.thing",
            "Thing",
            "Languages/X",
            false,
        )]);
        assert!(s.bool("lang.thing"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keymap_overrides_round_trip() {
        let d = dir();
        let f = d.join("settings.toml");
        let mut s = Settings::default();
        s.load(&f);
        let mut k = BTreeMap::new();
        k.insert("editor.gotoLine".to_string(), vec!["cmd+g".to_string()]);
        k.insert("git.push".to_string(), vec![]);
        s.set_keymap(k.clone());
        s.save().unwrap();
        let mut t = Settings::default();
        t.load(&f);
        assert_eq!(t.keymap(), k);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Copy to This project and Copy to Global (S22): the page's values
    /// a project may have, inherited ones too.
    #[test]
    fn a_page_is_copied_to_the_other_scope() {
        let mut s = Settings::default();
        s.declare(vec![
            SettingDef::int("p.size", "Size", "P", 4, 1, 16).per_project(),
            SettingDef::bool("p.tabs", "Tabs", "P", false).per_project(),
            SettingDef::bool("p.global_only", "Global only", "P", false),
            SettingDef::int("q.other", "Other", "Q", 1, 1, 9).per_project(),
        ]);
        s.set("p.size", Some(Value::from(2)), Scope::Global);
        s.copy_page("P", Scope::Global);
        assert_eq!(s.get_in("p.size", Scope::Project), Some(Value::from(2)));
        assert_eq!(s.get_in("p.tabs", Scope::Project), Some(Value::Bool(false)));
        assert_eq!(s.get_in("p.global_only", Scope::Project), None);
        assert_eq!(s.get_in("q.other", Scope::Project), None);
        s.set("p.tabs", Some(Value::Bool(true)), Scope::Project);
        s.copy_page("P", Scope::Project);
        assert!(s.bool("p.tabs"));
        assert_eq!(s.get_in("p.tabs", Scope::Global), Some(Value::Bool(true)));
    }
}
