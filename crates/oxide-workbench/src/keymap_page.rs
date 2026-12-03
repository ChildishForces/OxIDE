//! The Settings dialog's Keymap page (ADR 0008, D-162), IntelliJ's: every
//! action with its shortcuts, searchable by name or shortcut; select one to
//! add a shortcut (press it), remove one, or reset the action to the
//! default. A shortcut taken from another action is removed from it (the
//! page says so). Changes go to the dialog's draft as keymap overrides
//! (`settings.toml`'s `[keymap]`: an action's full list of keystrokes),
//! applied to the window's keymap on Apply/OK.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, Label, Panel, PopUpButton, TextField, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, Keymap, Keystroke, MeasureCx, Shortcut, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::settings::Settings;

const ROW: f32 = 24.0;

/// What the page shows and edits.
#[derive(Clone)]
pub struct KeymapData {
    /// The built-in keymap, before any preset.
    pub base: Keymap,
    /// The keymap before the user's overrides: `base` with the chosen
    /// preset applied.
    pub defaults: Keymap,
    /// Every action with a title, sorted by title.
    pub actions: Vec<(Action, String)>,
}

impl KeymapData {
    /// With the preset `id` chosen ("" for none).
    pub fn with_preset(&self, id: &str) -> Self {
        let mut defaults = self.base.clone();
        if let Some(p) = preset(id) {
            apply_preset(&mut defaults, &p);
        }
        Self {
            base: self.base.clone(),
            defaults,
            actions: self.actions.clone(),
        }
    }
}

/// The setting naming the predefined keymap in use (D-902): a preset's id,
/// or "" for the built-in one.
pub const PRESET_SETTING: &str = "ide.keymap";
/// The built-in keymap's name in the chooser.
pub const BUILT_IN: &str = "macOS";

/// A predefined keymap (D-902): another editor's keys, contributed (by the
/// app, or a plugin's manifest) as the shortcuts it gives actions, each an
/// action's whole list; actions it doesn't name keep the built-in keys.
#[derive(Clone, Debug, PartialEq)]
pub struct KeymapPreset {
    pub id: String,
    pub name: String,
    pub keys: BTreeMap<String, Vec<String>>,
}

impl KeymapPreset {
    /// Read one from its TOML: `id`, `name`, and `[keys]`, each action's
    /// shortcuts (`"editor.duplicateLine" = ["alt+shift+down"]`; `[]`
    /// takes its keys away).
    pub fn parse(text: &str) -> Result<Self, String> {
        let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let field = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (id, name) = (field("id"), field("name"));
        if id.is_empty() || name.is_empty() {
            return Err("a keymap needs an id and a name".into());
        }
        let mut keys = BTreeMap::new();
        if let Some(table) = t.get("keys").and_then(|k| k.as_table()) {
            for (action, list) in table {
                let list = list
                    .as_array()
                    .ok_or_else(|| format!("{action}: a list of shortcuts"))?;
                let mut v = Vec::new();
                for k in list {
                    let k = k.as_str().unwrap_or("");
                    if Shortcut::parse(k).is_none() {
                        return Err(format!("{action}: bad shortcut {k:?}"));
                    }
                    v.push(k.to_string());
                }
                keys.insert(action.clone(), v);
            }
        }
        Ok(Self { id, name, keys })
    }
}

impl KeymapPreset {
    /// As its TOML (what [`KeymapPreset::parse`] reads).
    pub fn to_toml(&self) -> String {
        let mut t = toml::Table::new();
        t.insert("id".into(), self.id.clone().into());
        t.insert("name".into(), self.name.clone().into());
        let keys: toml::Table = self
            .keys
            .iter()
            .map(|(a, ks)| {
                (
                    a.clone(),
                    toml::Value::Array(ks.iter().map(|k| k.clone().into()).collect()),
                )
            })
            .collect();
        t.insert("keys".into(), keys.into());
        toml::to_string_pretty(&t).unwrap_or_default()
    }
}

static PRESETS: std::sync::RwLock<Vec<KeymapPreset>> = std::sync::RwLock::new(Vec::new());
/// Your own named keymaps (S21), from the data folder's `keymaps/`.
static USER: std::sync::RwLock<Vec<KeymapPreset>> = std::sync::RwLock::new(Vec::new());

/// Your keymaps' ids start so.
const USER_PREFIX: &str = "user:";

/// Where your named keymaps are: the data folder's `keymaps/`.
pub fn user_dir() -> Option<std::path::PathBuf> {
    crate::state::data_dir().map(|d| d.join("keymaps"))
}

/// Read your named keymaps again.
pub fn reload_user() {
    let mut out: Vec<KeymapPreset> = Vec::new();
    if let Some(d) = user_dir() {
        let mut files: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect();
        files.sort();
        for f in files {
            if let Some(p) = std::fs::read_to_string(&f)
                .ok()
                .and_then(|t| KeymapPreset::parse(&t).ok())
                .filter(|p| p.id.starts_with(USER_PREFIX))
            {
                out.push(p);
            }
        }
    }
    if let Ok(mut u) = USER.write() {
        *u = out;
    }
}

/// Whether `id` is one of your keymaps.
pub fn is_user(id: &str) -> bool {
    id.starts_with(USER_PREFIX)
}

fn user_file(id: &str) -> Option<std::path::PathBuf> {
    let slug: String = id
        .trim_start_matches(USER_PREFIX)
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    user_dir().map(|d| d.join(format!("{slug}.toml")))
}

/// Save one of your keymaps (S21), and read them again.
pub fn save_user(p: &KeymapPreset) -> std::io::Result<()> {
    let file = user_file(&p.id).ok_or_else(|| std::io::Error::other("no data folder"))?;
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(file, p.to_toml())?;
    reload_user();
    Ok(())
}

/// Delete one of your keymaps.
pub fn delete_user(id: &str) -> std::io::Result<()> {
    if let Some(f) = user_file(id) {
        std::fs::remove_file(f)?;
    }
    reload_user();
    Ok(())
}

/// A new keymap of yours from `base` (a preset's id, or the built-in's
/// empty one) and `overrides` (your changes over it): every key either
/// gives, yours winning. Its id is new; its name `name`.
pub fn duplicate(
    base: &str,
    overrides: &BTreeMap<String, Vec<String>>,
    name: &str,
) -> KeymapPreset {
    let mut keys = preset(base).map(|p| p.keys).unwrap_or_default();
    for (a, k) in overrides {
        keys.insert(a.clone(), k.clone());
    }
    let taken: Vec<String> = USER
        .read()
        .map(|u| u.iter().map(|p| p.id.clone()).collect())
        .unwrap_or_default();
    let stem: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let mut id = format!("{USER_PREFIX}{stem}");
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{USER_PREFIX}{stem}-{n}");
        n += 1;
    }
    KeymapPreset {
        id,
        name: name.to_string(),
        keys,
    }
}

/// The predefined keymaps to offer (the app's, then plugins'); a later one
/// with an id already given is dropped.
pub fn set_presets(presets: Vec<KeymapPreset>) {
    let mut seen = std::collections::HashSet::new();
    let list: Vec<KeymapPreset> = presets
        .into_iter()
        .filter(|p| seen.insert(p.id.clone()))
        .collect();
    if let Ok(mut all) = PRESETS.write() {
        *all = list;
    }
}

/// The predefined keymaps offered.
pub fn presets() -> Vec<KeymapPreset> {
    PRESETS.read().map(|p| p.clone()).unwrap_or_default()
}

/// The preset `id`, if offered (yours too, S21).
pub fn preset(id: &str) -> Option<KeymapPreset> {
    if id.is_empty() {
        return None;
    }
    if is_user(id) {
        return USER.read().ok()?.iter().find(|p| p.id == id).cloned();
    }
    PRESETS.read().ok()?.iter().find(|p| p.id == id).cloned()
}

/// The keymap chooser's choices (the setting's): the built-in one, then
/// the presets by name.
pub fn preset_names(_project: Option<&std::path::Path>) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = presets().into_iter().map(|p| (p.id, p.name)).collect();
    v.sort_by_key(|a| a.1.to_lowercase());
    v.insert(0, (String::new(), BUILT_IN.into()));
    // Then yours (S21).
    let mut user: Vec<(String, String)> = USER
        .read()
        .map(|u| {
            u.iter()
                .map(|p| (p.id.clone(), format!("{} (custom)", p.name)))
                .collect()
        })
        .unwrap_or_default();
    user.sort_by_key(|a| a.1.to_lowercase());
    v.extend(user);
    v
}

/// `keymap` with a preset's shortcuts: each action it names has exactly
/// those, ahead of other actions on the same keys.
pub fn apply_preset(keymap: &mut Keymap, preset: &KeymapPreset) {
    for (action, keys) in &preset.keys {
        let a = Action(action.clone().into());
        keymap.unbind_action(&a);
        for k in keys.iter().filter_map(|k| Shortcut::parse(k)) {
            keymap.bind_shortcut_first(k, a.clone());
        }
    }
}

/// An action's shortcuts with `overrides` applied (an override is its
/// whole list).
pub fn effective(
    defaults: &Keymap,
    overrides: &BTreeMap<String, Vec<String>>,
    action: &Action,
) -> Vec<Shortcut> {
    match overrides.get(action.as_str()) {
        Some(keys) => keys.iter().filter_map(|k| Shortcut::parse(k)).collect(),
        None => defaults.shortcuts_for(action),
    }
}

/// `keymap` (the defaults) with `overrides` applied.
pub fn apply(keymap: &mut Keymap, overrides: &BTreeMap<String, Vec<String>>) {
    for (action, keys) in overrides {
        let a = Action(action.clone().into());
        keymap.unbind_action(&a);
        for k in keys.iter().filter_map(|k| Shortcut::parse(k)) {
            keymap.bind_shortcut(k, a.clone());
        }
    }
}

/// A list setting's `left = action` entries (S21: mouse shortcuts and
/// abbreviations) as pairs.
pub fn pairs(entries: &[String]) -> Vec<(String, Action)> {
    entries
        .iter()
        .filter_map(|e| {
            let (l, a) = e.split_once('=')?;
            let (l, a) = (l.trim(), a.trim());
            (!l.is_empty() && !a.is_empty()).then(|| (l.to_string(), Action(a.to_string().into())))
        })
        .collect()
}

/// `entries` with `left = action` added (one with the same left side
/// replaced), or every entry for `action` taken away (`left` None).
pub fn with_pair(entries: &[String], left: Option<&str>, action: &Action) -> Vec<String> {
    let mut out: Vec<String> = pairs(entries)
        .into_iter()
        .filter(|(l, a)| match left {
            Some(left) => l != left,
            None => a != action,
        })
        .map(|(l, a)| format!("{l} = {a}"))
        .collect();
    if let Some(l) = left {
        out.push(format!("{l} = {action}"));
    }
    out
}

/// Add `k` to `action` in `overrides`, taking it from any other action
/// that has it. Returns the titles of those it was taken from.
pub fn assign(
    data: &KeymapData,
    overrides: &mut BTreeMap<String, Vec<String>>,
    action: &Action,
    k: &Shortcut,
) -> Vec<String> {
    let mut taken = Vec::new();
    for (other, title) in &data.actions {
        if other == action {
            continue;
        }
        let keys = effective(&data.defaults, overrides, other);
        if keys.contains(k) {
            let rest: Vec<String> = keys
                .iter()
                .filter(|x| *x != k)
                .map(|x| x.to_string())
                .collect();
            overrides.insert(other.as_str().to_string(), rest);
            taken.push(title.clone());
        }
    }
    let mut mine: Vec<String> = effective(&data.defaults, overrides, action)
        .iter()
        .map(|x| x.to_string())
        .collect();
    if !mine.contains(&k.to_string()) {
        mine.push(k.to_string());
    }
    overrides.insert(action.as_str().to_string(), mine);
    taken
}

/// The other actions that have `k` (S19), by title.
pub fn holders(
    data: &KeymapData,
    overrides: &BTreeMap<String, Vec<String>>,
    action: &Action,
    k: &Shortcut,
) -> Vec<String> {
    data.actions
        .iter()
        .filter(|(other, _)| other != action)
        .filter(|(other, _)| effective(&data.defaults, overrides, other).contains(k))
        .map(|(_, t)| t.clone())
        .collect()
}

/// `k` added to `action`, the others keeping it too (S19: Leave).
pub fn add_keeping(
    data: &KeymapData,
    overrides: &mut BTreeMap<String, Vec<String>>,
    action: &Action,
    k: &Shortcut,
) {
    let mut mine: Vec<String> = effective(&data.defaults, overrides, action)
        .iter()
        .map(|x| x.to_string())
        .collect();
    if !mine.contains(&k.to_string()) {
        mine.push(k.to_string());
    }
    overrides.insert(action.as_str().to_string(), mine);
}

/// What macOS itself does with `k`, if it's one of its own shortcuts
/// (S19: IntelliJ warns of them).
pub fn system_shortcut(k: &Shortcut) -> Option<&'static str> {
    if k.second.is_some() {
        return None;
    }
    const SYSTEM: [(&str, &str); 18] = [
        ("cmd+tab", "app switcher"),
        ("cmd+space", "Spotlight"),
        ("ctrl+space", "input source switch"),
        ("cmd+h", "Hide"),
        ("alt+cmd+h", "Hide Others"),
        ("cmd+m", "Minimize"),
        ("cmd+`", "window cycling"),
        ("alt+cmd+d", "Dock hiding"),
        ("alt+cmd+escape", "Force Quit"),
        ("ctrl+cmd+q", "Lock Screen"),
        ("shift+cmd+3", "screenshot"),
        ("shift+cmd+4", "screenshot"),
        ("shift+cmd+5", "screenshot"),
        ("ctrl+up", "Mission Control"),
        ("ctrl+down", "App Exposé"),
        ("ctrl+left", "Spaces switch"),
        ("ctrl+right", "Spaces switch"),
        ("cmd+q", "Quit"),
    ];
    SYSTEM
        .iter()
        .find(|(keys, _)| Keystroke::parse(keys).is_some_and(|s| s == k.first))
        .map(|(_, what)| *what)
}

/// The actions a one-stroke shortcut can no longer reach because the same
/// keystroke starts a two-stroke one (which waits for its second stroke):
/// with `k` just given to `action`, those on the other side of the clash.
pub fn shadowed(
    data: &KeymapData,
    overrides: &BTreeMap<String, Vec<String>>,
    action: &Action,
    k: &Shortcut,
) -> Vec<String> {
    data.actions
        .iter()
        .filter(|(other, _)| other != action)
        .filter(|(other, _)| {
            effective(&data.defaults, overrides, other).iter().any(|o| {
                match (&k.second, &o.second) {
                    // A two-stroke shortcut: actions on its first stroke alone.
                    (Some(_), None) => o.first == k.first,
                    // One stroke: actions with two-stroke shortcuts it starts.
                    (None, Some(_)) => o.first == k.first,
                    _ => false,
                }
            })
        })
        .map(|(_, title)| title.clone())
        .collect()
}

/// Recording a shortcut on the page: one keystroke, or two in a row (the
/// first kept until the second).
#[derive(Clone, Debug, PartialEq)]
struct Recording {
    two: bool,
    first: Option<Keystroke>,
}

/// The list: title, shortcuts (changed ones in blue, as IntelliJ).
struct KeymapList {
    data: Rc<KeymapData>,
    draft: Rc<RefCell<Settings>>,
    query: String,
    /// Indices into `data.actions` shown.
    rows: Vec<usize>,
    selected: Option<usize>,
    /// Waiting for a shortcut to add to the selected action.
    recording: Option<Recording>,
    /// Waiting for a click to add as a mouse shortcut (S21).
    mouse_recording: bool,
    shaped: Vec<Option<(f32, ShapedLine, ShapedLine)>>,
    /// A message for the page (what a new shortcut displaced).
    note: Rc<RefCell<Option<String>>>,
    /// A shortcut recorded that other actions have (S19): the action,
    /// the shortcut and their titles, for the page to ask about.
    conflict: Option<(Action, Shortcut, Vec<String>)>,
}

impl KeymapList {
    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        let overrides = self.draft.borrow().keymap();
        self.rows = (0..self.data.actions.len())
            .filter(|&i| {
                if q.is_empty() {
                    return true;
                }
                let (a, title) = &self.data.actions[i];
                title.to_lowercase().contains(&q)
                    || a.as_str().to_lowercase().contains(&q)
                    || effective(&self.data.defaults, &overrides, a)
                        .iter()
                        .any(|k| {
                            k.display_mac().to_lowercase().contains(&q)
                                || k.to_string().contains(&q)
                        })
            })
            .collect();
        self.shaped = vec![None; self.rows.len()];
        self.selected = self.selected.filter(|&s| s < self.rows.len());
    }

    fn selected_action(&self) -> Option<Action> {
        let i = *self.rows.get(self.selected?)?;
        Some(self.data.actions[i].0.clone())
    }

    fn edit(&mut self, f: impl FnOnce(&KeymapData, &mut BTreeMap<String, Vec<String>>)) {
        let mut overrides = self.draft.borrow().keymap();
        f(&self.data, &mut overrides);
        self.draft.borrow_mut().set_keymap(overrides);
        self.shaped.iter_mut().for_each(|s| *s = None);
    }
}

impl KeymapList {
    /// A keystroke pressed while recording: the shortcut (or its first
    /// stroke), added to the selected action; Escape stops.
    fn record(&mut self, cx: &mut EventCx, k: Keystroke) -> bool {
        if k.key == "escape" && !(k.cmd || k.ctrl || k.alt || k.shift) {
            self.recording = None;
            cx.set_needs_display();
            return true;
        }
        let Some(rec) = self.recording.as_mut() else {
            return true;
        };
        // The first stroke needs a modifier; a second may be a
        // plain key (⌘K, C), as IntelliJ's second strokes may.
        if rec.first.is_none() && !(k.cmd || k.ctrl || k.alt) && k.key.chars().count() == 1 {
            *self.note.borrow_mut() = Some("A shortcut needs ⌘, ⌃ or ⌥ (or a function key)".into());
            return true;
        }
        let shortcut = match (rec.two, rec.first.take()) {
            (true, None) => {
                rec.first = Some(k);
                cx.set_needs_display();
                return true;
            }
            (_, Some(first)) => Shortcut {
                first,
                second: Some(k),
            },
            (false, None) => Shortcut::from(k),
        };
        if let Some(a) = self.selected_action() {
            // Others have it (S19): the page asks Remove, Leave or Cancel.
            let others = holders(&self.data, &self.draft.borrow().keymap(), &a, &shortcut);
            if !others.is_empty() {
                self.conflict = Some((a, shortcut, others));
                self.recording = None;
                cx.set_needs_display();
                return true;
            }
            let (mut taken, mut hidden) = (Vec::new(), Vec::new());
            self.edit(|data, o| {
                taken = assign(data, o, &a, &shortcut);
                hidden = shadowed(data, o, &a, &shortcut);
            });
            let mut note = format!("Added {}", shortcut.display_mac());
            if let Some(w) = system_shortcut(&shortcut) {
                note += &format!(
                    ". {} is macOS's {w}: macOS may take it first",
                    shortcut.display_mac()
                );
            }
            if !taken.is_empty() {
                note += &format!("; removed from {}", taken.join(", "));
            }
            if !hidden.is_empty() {
                note += &format!(
                    ". {} now waits for a second stroke, so {} can't be reached by it alone",
                    shortcut.first.display_mac(),
                    hidden.join(", ")
                );
            }
            *self.note.borrow_mut() = Some(note);
        }
        self.recording = None;
        cx.set_needs_display();
        true
    }
}

impl Widget for KeymapList {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|s| *s = None);
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (300.0, self.rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let clip = cx.scene.current_clip().intersect(&b);
        let first = (((clip.y - b.y) / ROW).floor().max(0.0)) as usize;
        let last = ((((clip.y + clip.h) - b.y) / ROW).ceil() as usize).min(self.rows.len());
        let overrides = self.draft.borrow().keymap();
        let focused = cx.is_focused();
        for r in first..last {
            let y = b.y + r as f32 * ROW;
            if Some(r) == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene
                    .quad(Quad::fill(Rect::new(b.x, y, b.w, ROW), c.get()).rounded(4.0));
            }
            let (action, title) = &self.data.actions[self.rows[r]];
            let (t, k) = match &self.shaped[r] {
                Some((sc, t, k)) if *sc == s => (t.clone(), k.clone()),
                _ => {
                    let changed = overrides.contains_key(action.as_str());
                    let mut keys: Vec<String> = effective(&self.data.defaults, &overrides, action)
                        .iter()
                        .map(Shortcut::display_mac)
                        .collect();
                    // Its mouse shortcuts and abbreviations (S21).
                    let d = self.draft.borrow();
                    for (m, a) in pairs(&d.list(crate::settings::MOUSE_SHORTCUTS)) {
                        if a == *action
                            && let Some(m) = oxide_ui::kit::MouseShortcut::parse(&m)
                        {
                            keys.push(m.display_mac());
                        }
                    }
                    for (ab, a) in pairs(&d.list(crate::settings::ABBREVIATIONS)) {
                        if a == *action {
                            keys.push(format!("\u{201c}{ab}\u{201d}"));
                        }
                    }
                    drop(d);
                    let color = if changed {
                        oxide_ui::theme::INFO
                    } else {
                        theme::UI_TEXT
                    };
                    let t = cx
                        .text
                        .shape_line(title, &[], color.get(), &ui_style(13.0), s);
                    let k = cx.text.shape_line(
                        &keys.join(",  "),
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &ui_style(13.0),
                        s,
                    );
                    self.shaped[r] = Some((s, t.clone(), k.clone()));
                    (t, k)
                }
            };
            let ty = y + (ROW - t.height / s) / 2.0;
            cx.scene
                .push_clip(Rect::new(b.x + 8.0, y, (b.w * 0.6 - 16.0).max(0.0), ROW));
            cx.text.paint_line(cx.scene, &t, (b.x + 8.0, ty));
            cx.scene.pop_clip();
            cx.text.paint_line(cx.scene, &k, (b.x + b.w * 0.6, ty));
            if self.mouse_recording && Some(r) == self.selected {
                let hint = cx.text.shape_line(
                    "Click here with modifiers held, or the middle, back or forward button…",
                    &[],
                    oxide_ui::theme::NOTICE.get(),
                    &ui_style(13.0),
                    s,
                );
                cx.text
                    .paint_line(cx.scene, &hint, (b.x + b.w - hint.width / s - 8.0, ty));
            }
            if let Some(rec) = self.recording.as_ref().filter(|_| Some(r) == self.selected) {
                let hint = match (&rec.first, rec.two) {
                    (Some(k), _) => format!("{}, then the second stroke…", k.display_mac()),
                    (None, true) => "Press the first stroke…".to_string(),
                    (None, false) => "Press a shortcut…".to_string(),
                };
                let hint = cx.text.shape_line(
                    &hint,
                    &[],
                    oxide_ui::theme::NOTICE.get(),
                    &ui_style(13.0),
                    s,
                );
                cx.text
                    .paint_line(cx.scene, &hint, (b.x + b.w - hint.width / s - 8.0, ty));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // Recording a shortcut: the one place a raw key event is
            // wanted for something other than text (ADR 0002's rule is
            // about commands, and this is choosing one).
            Event::KeyDown(key) if self.recording.is_some() => {
                match Keystroke::from_event(key, cx.modifiers()) {
                    Some(k) => self.record(cx, k),
                    None => true,
                }
            }
            // Recording a mouse shortcut (S21): this press, if it's one.
            Event::MouseDown {
                button,
                click_count,
                ..
            } if self.mouse_recording => {
                let Some(m) =
                    oxide_ui::kit::MouseShortcut::from_press(*button, cx.modifiers(), *click_count)
                else {
                    *self.note.borrow_mut() =
                        Some("Hold a modifier, or use the middle, back or forward button".into());
                    return true;
                };
                if let Some(a) = self.selected_action() {
                    let list = self.draft.borrow().list(crate::settings::MOUSE_SHORTCUTS);
                    let list = with_pair(&list, Some(&m.to_string()), &a);
                    self.draft.borrow_mut().set(
                        crate::settings::MOUSE_SHORTCUTS,
                        Some(list.into()),
                        crate::settings::Scope::Global,
                    );
                    *self.note.borrow_mut() = Some(format!("Added {}", m.display_mac()));
                }
                self.mouse_recording = false;
                self.shaped.iter_mut().for_each(|s| *s = None);
                cx.set_needs_display();
                true
            }
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.rows.len() {
                    let me = cx.id();
                    cx.focus(me);
                    self.selected = Some(i as usize);
                    self.recording = None;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        // While recording, keys are the shortcut, not commands.
        if self.recording.is_some() {
            return true;
        }
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        self.selected = Some(match self.selected {
            None => 0,
            Some(i) if *action == actions::MOVE_DOWN => (i + 1).min(n - 1),
            Some(i) if *action == actions::MOVE_UP => i.saturating_sub(1),
            _ => return false,
        });
        let b = cx.bounds();
        let i = self.selected.unwrap_or(0);
        cx.reveal_rect(Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW));
        cx.set_needs_display();
        true
    }

    /// Keys the menu bar takes (⌘C) reach a recording here.
    fn record_keystroke(&mut self, cx: &mut EventCx, keystroke: &Keystroke) -> bool {
        self.recording.is_some() && self.record(cx, keystroke.clone())
    }

    fn validate(&self, action: &Action) -> bool {
        self.recording.is_some() || *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Keymap");
    }

    oxide_ui::impl_as_any!();
}

/// A clash's dialog, the button chosen, the action and the shortcut.
type Asking = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    Action,
    Shortcut,
);

/// What the Keymap page asks the workbench (S21).
#[derive(Clone, Debug, PartialEq)]
pub enum KeymapAsk {
    /// Build the page again (the keymaps changed).
    Rebuild,
    /// Save this text, a keymap's file, named so.
    Export(String, String),
    /// Choose a keymap's file to import.
    Import,
}

/// The page's widgets, for the workbench to drive each frame.
pub struct KeymapPage {
    list: WidgetId,
    search: WidgetId,
    note_label: WidgetId,
    note: Rc<RefCell<Option<String>>>,
    requests: Rc<RefCell<Vec<&'static str>>>,
    /// The predefined keymaps offered (ids), and the one chosen in the
    /// chooser since the last frame.
    preset_ids: Vec<String>,
    preset_chosen: Rc<RefCell<Option<usize>>>,
    /// Your keymaps' buttons (S21): Duplicate, Rename, Delete, Export…,
    /// Import…; the name field; the page's parent (to build it again).
    keymap_reqs: Rc<RefCell<Vec<&'static str>>>,
    name_field: WidgetId,
    /// Add Abbreviation…'s question, for the action (S21).
    abbr_dialog: Option<(crate::history_dialogs::TextDialog, Action)>,
    pub parent: WidgetId,
    /// What the workbench does next (S21).
    pub asks: Vec<KeymapAsk>,
    /// A clash being asked about (S19): its dialog, the button chosen,
    /// and the action, shortcut and other actions' titles.
    asking: Option<Asking>,
}

impl KeymapPage {
    /// Build the page into `parent`.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        data: KeymapData,
        draft: Rc<RefCell<Settings>>,
    ) -> Self {
        let pad = LengthPercentage::length(12.0);
        let col = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad,
                    height: LengthPercentage::length(8.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad,
                    right: pad,
                    top: pad,
                    bottom: pad,
                },
                ..Default::default()
            }),
        );
        // The predefined keymap (D-902), as IntelliJ's chooser at the top.
        let presets = preset_names(None);
        let current = draft.borrow().text(PRESET_SETTING);
        let at = presets
            .iter()
            .position(|(id, _)| *id == current)
            .unwrap_or(0);
        let preset_chosen: Rc<RefCell<Option<usize>>> = Rc::default();
        let top = tree.add_child(
            col,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(8.0),
                    height: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(top, Label::new("Keymap:"));
        let chosen = preset_chosen.clone();
        tree.add_child(
            top,
            PopUpButton::new(presets.iter().map(|(_, n)| n.clone()).collect(), at)
                .on_change(move |_, i| *chosen.borrow_mut() = Some(i)),
        );
        // Your keymaps (S21): a copy of the one chosen, with your changes,
        // to name, keep, share and delete.
        let keymap_reqs: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        for (title, what) in [
            ("Duplicate", "duplicate"),
            ("Delete", "delete"),
            ("Export…", "export"),
            ("Import…", "import"),
        ] {
            let r = keymap_reqs.clone();
            tree.add_child(
                top,
                Button::new(title).on_click(move |_| r.borrow_mut().push(what)),
            );
        }
        let custom = is_user(&current);
        let name_row = tree.add_child(
            col,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(8.0),
                    height: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(name_row, Label::new("Name:"));
        let mut field = TextField::new("Name").width(220.0);
        if let Some(p) = preset(&current).filter(|_| custom) {
            field.set_text(&p.name);
        }
        let name_field = tree.add_child(name_row, field);
        let r = keymap_reqs.clone();
        tree.add_child(
            name_row,
            Button::new("Rename").on_click(move |_| r.borrow_mut().push("rename")),
        );
        tree.set_hidden(name_row, !custom);
        let bar = tree.add_child(
            col,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(6.0),
                    height: pad,
                },
                ..Default::default()
            }),
        );
        let search = tree.add_child(
            bar,
            TextField::new("Search actions or shortcuts").width(260.0),
        );
        // The buttons on a row of their own: four don't fit beside the
        // search field.
        let bar = tree.add_child(
            col,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(6.0),
                    height: pad,
                },
                ..Default::default()
            }),
        );
        let requests: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        for (title, what) in [
            ("Add Shortcut…", "add"),
            ("Add Two-Stroke Shortcut…", "chord"),
            ("Add Mouse Shortcut…", "mouse"),
            ("Add Abbreviation…", "abbr"),
            ("Remove Shortcuts", "remove"),
            ("Reset", "reset"),
        ] {
            let r = requests.clone();
            tree.add_child(
                bar,
                Button::new(title).on_click(move |_| r.borrow_mut().push(what)),
            );
        }
        let note: Rc<RefCell<Option<String>>> = Rc::default();
        let note_label = tree.add_child(
            col,
            Label::new("Select an action, then Add Shortcut… and press the keys.")
                .color(theme::TEXT_MUTED),
        );
        let mut list = KeymapList {
            data: Rc::new(data.with_preset(&current)),
            draft,
            query: String::new(),
            rows: Vec::new(),
            selected: None,
            recording: None,
            mouse_recording: false,
            shaped: Vec::new(),
            note: note.clone(),
            conflict: None,
        };
        list.refilter();
        let list = tree.add_child(col, list);
        Self {
            list,
            search,
            note_label,
            note,
            requests,
            preset_ids: presets.into_iter().map(|(id, _)| id).collect(),
            preset_chosen,
            keymap_reqs,
            name_field,
            abbr_dialog: None,
            parent,
            asks: Vec::new(),
            asking: None,
        }
    }

    /// A shortcut that others have (S19, IntelliJ's): asked Remove (from
    /// them), Leave (all keep it) or Cancel; then done.
    fn sync_conflict(&mut self, tree: &mut WidgetTree) {
        let found = tree
            .get_mut_quiet::<KeymapList>(self.list)
            .and_then(|l| l.conflict.take());
        if let Some((action, shortcut, others)) = found {
            let line = format!(
                "{} is already {} {}.",
                shortcut.display_mac(),
                if others.len() == 1 {
                    "the shortcut of"
                } else {
                    "a shortcut of"
                },
                others.join(", ")
            );
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                "Shortcut in Use",
                &[&line, "Remove it from them, or leave it to them as well?"],
                &["Remove", "Leave", "Cancel"],
                0,
                2,
            );
            self.asking = Some((overlay, choice, action, shortcut));
        }
        let Some(c) = self.asking.as_ref().and_then(|a| a.1.get()) else {
            return;
        };
        let (overlay, _, action, shortcut) = self.asking.take().expect("asked");
        tree.close_overlay(overlay);
        let Some(l) = tree.get_mut::<KeymapList>(self.list) else {
            return;
        };
        let note = match c {
            0 => {
                let mut taken = Vec::new();
                l.edit(|data, o| taken = assign(data, o, &action, &shortcut));
                format!(
                    "Added {}; removed from {}",
                    shortcut.display_mac(),
                    taken.join(", ")
                )
            }
            1 => {
                l.edit(|data, o| add_keeping(data, o, &action, &shortcut));
                format!("Added {}; the others keep it too", shortcut.display_mac())
            }
            _ => return,
        };
        *self.note.borrow_mut() = Some(note);
    }

    /// Record a shortcut for `action` (S19: Find Action's ⌥⏎): the list
    /// filtered to it by its title, it selected, and recording started.
    /// False if the page doesn't list it.
    pub fn assign(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        let Some(title) = tree.get_mut_quiet::<KeymapList>(self.list).and_then(|l| {
            l.data
                .actions
                .iter()
                .find(|(a, _)| a == action)
                .map(|(_, t)| t.clone())
        }) else {
            return false;
        };
        if let Some(f) = tree.get_mut::<TextField>(self.search) {
            f.set_text(&title);
        }
        if let Some(l) = tree.get_mut::<KeymapList>(self.list) {
            l.query = title;
            l.refilter();
            l.selected = l.rows.iter().position(|&i| l.data.actions[i].0 == *action);
        }
        self.requests.borrow_mut().push("add");
        true
    }

    /// Your keymaps' buttons (S21).
    fn sync_keymaps(&mut self, tree: &mut WidgetTree) {
        let reqs: Vec<&str> = self.keymap_reqs.borrow_mut().drain(..).collect();
        if reqs.is_empty() {
            return;
        }
        let Some(draft) = tree
            .get_mut_quiet::<KeymapList>(self.list)
            .map(|l| l.draft.clone())
        else {
            return;
        };
        let current = draft.borrow().text(PRESET_SETTING);
        let say = |me: &mut Self, t: String| *me.note.borrow_mut() = Some(t);
        for r in reqs {
            match r {
                "duplicate" => {
                    let base_name = preset(&current).map_or(BUILT_IN.to_string(), |p| p.name);
                    let overrides = draft.borrow().keymap();
                    let p = duplicate(&current, &overrides, &format!("{base_name} copy"));
                    match save_user(&p) {
                        Ok(()) => {
                            let mut d = draft.borrow_mut();
                            d.set(
                                PRESET_SETTING,
                                Some(serde_json::Value::String(p.id.clone())),
                                crate::settings::Scope::Global,
                            );
                            // Your changes are in the copy now.
                            d.set_keymap(BTreeMap::new());
                            drop(d);
                            self.asks.push(KeymapAsk::Rebuild);
                        }
                        Err(e) => say(self, format!("Can't save the keymap: {e}")),
                    }
                }
                "rename" | "delete" if !is_user(&current) => {
                    say(
                        self,
                        "Only your own keymaps: duplicate this one first".into(),
                    );
                }
                "rename" => {
                    let name = tree
                        .get_mut_quiet::<TextField>(self.name_field)
                        .map(|f| f.text().trim().to_string())
                        .unwrap_or_default();
                    if let Some(mut p) = preset(&current).filter(|_| !name.is_empty()) {
                        p.name = name;
                        match save_user(&p) {
                            Ok(()) => self.asks.push(KeymapAsk::Rebuild),
                            Err(e) => say(self, format!("Can't rename the keymap: {e}")),
                        }
                    }
                }
                "delete" => match delete_user(&current) {
                    Ok(()) => {
                        draft.borrow_mut().set(
                            PRESET_SETTING,
                            Some(serde_json::Value::String(String::new())),
                            crate::settings::Scope::Global,
                        );
                        self.asks.push(KeymapAsk::Rebuild);
                    }
                    Err(e) => say(self, format!("Can't delete the keymap: {e}")),
                },
                "export" => {
                    // The keymap as it is: its keys and your changes.
                    let base = preset(&current);
                    let name = base
                        .as_ref()
                        .map_or(BUILT_IN.to_string(), |p| p.name.clone());
                    let mut p = duplicate(&current, &draft.borrow().keymap(), &name);
                    if let Some(b) = base.filter(|b| is_user(&b.id)) {
                        p.id = b.id;
                    }
                    let file = format!(
                        "{}.toml",
                        name.chars()
                            .map(|c| if c.is_alphanumeric() { c } else { '-' })
                            .collect::<String>()
                    );
                    self.asks.push(KeymapAsk::Export(p.to_toml(), file));
                }
                "import" => self.asks.push(KeymapAsk::Import),
                _ => {}
            }
        }
    }

    /// Each frame: the search, the buttons, and the note.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        self.sync_conflict(tree);
        self.sync_keymaps(tree);
        let q = tree
            .get_mut_quiet::<TextField>(self.search)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        // Another keymap chosen: the draft says so, and the list shows its
        // keys (applied with the rest on Apply or OK).
        if let Some(i) = self.preset_chosen.borrow_mut().take()
            && let Some(id) = self.preset_ids.get(i)
            && let Some(l) = tree.get_mut::<KeymapList>(self.list)
        {
            l.draft.borrow_mut().set(
                PRESET_SETTING,
                Some(serde_json::Value::String(id.clone())),
                crate::settings::Scope::Global,
            );
            l.data = Rc::new(l.data.with_preset(id));
            l.refilter();
            *self.note.borrow_mut() = Some(match preset(id) {
                Some(p) => format!("{}: its keys, with your changes on top", p.name),
                None => format!("{BUILT_IN}: the built-in keys, with your changes on top"),
            });
        }
        let reqs: Vec<&str> = self.requests.borrow_mut().drain(..).collect();
        let mut focus_list = false;
        let mut abbr_for: Option<Action> = None;
        if let Some(l) = tree.get_mut::<KeymapList>(self.list)
            && (q != l.query || !reqs.is_empty())
        {
            if q != l.query {
                l.query = q;
                l.refilter();
            }
            for r in reqs {
                let Some(a) = l.selected_action() else {
                    *self.note.borrow_mut() = Some("Select an action first".into());
                    continue;
                };
                match r {
                    "add" | "chord" => {
                        l.recording = Some(Recording {
                            two: r == "chord",
                            first: None,
                        });
                        focus_list = true;
                    }
                    "mouse" => {
                        l.recording = None;
                        l.mouse_recording = true;
                        l.shaped.iter_mut().for_each(|s| *s = None);
                    }
                    "abbr" => abbr_for = Some(a.clone()),
                    "remove" => {
                        l.edit(|_, o| {
                            o.insert(a.as_str().to_string(), Vec::new());
                        });
                        // Its mouse shortcuts and abbreviations too (S21).
                        let mut d = l.draft.borrow_mut();
                        for key in [
                            crate::settings::MOUSE_SHORTCUTS,
                            crate::settings::ABBREVIATIONS,
                        ] {
                            let list = with_pair(&d.list(key), None, &a);
                            d.set(key, Some(list.into()), crate::settings::Scope::Global);
                        }
                        drop(d);
                        *self.note.borrow_mut() = Some("Shortcuts removed".into());
                    }
                    _ => {
                        l.edit(|_, o| {
                            o.remove(a.as_str());
                        });
                        *self.note.borrow_mut() = Some("Back to the default".into());
                    }
                }
            }
        }
        if focus_list {
            tree.set_focus(Some(self.list));
            tree.set_needs_layout();
        }
        // Add Abbreviation… (S21): asked, then added.
        if let Some(a) = abbr_for {
            self.abbr_dialog = Some((
                crate::history_dialogs::TextDialog::show(
                    tree,
                    "Add Abbreviation",
                    "An abbreviation that finds it first in Find Action:",
                    "",
                    None,
                    "Add",
                ),
                a,
            ));
        }
        if let Some((d, a)) = &mut self.abbr_dialog
            && let Some(answer) = d.sync(tree)
        {
            let a = a.clone();
            self.abbr_dialog = None;
            if let Some((text, _)) = answer.filter(|(t, _)| !t.trim().is_empty())
                && let Some(l) = tree.get_mut::<KeymapList>(self.list)
            {
                let list = l.draft.borrow().list(crate::settings::ABBREVIATIONS);
                let list = with_pair(&list, Some(text.trim()), &a);
                l.draft.borrow_mut().set(
                    crate::settings::ABBREVIATIONS,
                    Some(list.into()),
                    crate::settings::Scope::Global,
                );
                l.shaped.iter_mut().for_each(|s| *s = None);
                *self.note.borrow_mut() = Some(format!("Added the abbreviation “{}”", text.trim()));
            }
        }
        if let Some(n) = self.note.borrow_mut().take()
            && let Some(l) = tree.get_mut::<Label>(self.note_label)
        {
            l.set_text(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mouse shortcuts' and abbreviations' entries (S21): read, one
    /// added (the same left side replaced), an action's taken away.
    #[test]
    fn entries_pair_left_sides_with_actions() {
        let a = Action::new("ide.findAction");
        let list = vec!["alt+click = editor.foo".to_string(), "junk".into()];
        assert_eq!(
            pairs(&list),
            [("alt+click".to_string(), Action::new("editor.foo"))]
        );
        let list = with_pair(&list, Some("alt+click"), &a);
        assert_eq!(list, ["alt+click = ide.findAction"]);
        let list = with_pair(&list, Some("back"), &a);
        assert_eq!(list.len(), 2);
        assert!(with_pair(&list, None, &a).is_empty());
    }

    /// Named keymaps (S21): a copy of a preset with your changes, saved
    /// and offered, renamed, round-tripped as TOML, and deleted.
    #[test]
    fn named_keymaps_copy_rename_and_delete() {
        set_presets(vec![KeymapPreset {
            id: "other".into(),
            name: "Other".into(),
            keys: [(
                "editor.deleteLine".to_string(),
                vec!["cmd+shift+k".to_string()],
            )]
            .into(),
        }]);
        let overrides: BTreeMap<String, Vec<String>> = [(
            "editor.duplicateLine".to_string(),
            vec!["cmd+d".to_string()],
        )]
        .into();
        let mut p = duplicate("other", &overrides, "Other copy");
        assert!(is_user(&p.id));
        assert_eq!(p.keys.len(), 2, "the preset's keys and yours");
        save_user(&p).unwrap();
        assert!(
            preset_names(None)
                .iter()
                .any(|(id, n)| *id == p.id && n == "Other copy (custom)")
        );
        assert_eq!(preset(&p.id).unwrap().keys, p.keys);
        // A second copy of the same name gets its own id.
        let q = duplicate("other", &overrides, "Other copy");
        assert_ne!(q.id, p.id);
        p.name = "Mine".into();
        save_user(&p).unwrap();
        assert_eq!(preset(&p.id).unwrap().name, "Mine");
        assert_eq!(KeymapPreset::parse(&p.to_toml()).unwrap(), p);
        delete_user(&p.id).unwrap();
        assert!(preset(&p.id).is_none());
    }

    fn data() -> KeymapData {
        let mut defaults = Keymap::default();
        defaults.bind("cmd+l", Action::new("editor.gotoLine"));
        defaults.bind("cmd+k", Action::new("git.commit"));
        KeymapData {
            base: defaults.clone(),
            defaults,
            actions: vec![
                (Action::new("git.commit"), "Commit…".into()),
                (Action::new("editor.gotoLine"), "Line/Column…".into()),
            ],
        }
    }

    /// A predefined keymap (D-902): read from its TOML, it gives the
    /// actions it names exactly its shortcuts, ahead of others on the same
    /// keys; the rest keep theirs; the user's overrides go on top.
    #[test]
    fn a_preset_replaces_the_keys_it_names() {
        let p = KeymapPreset::parse(
            "id = \"other\"\nname = \"Other\"\n[keys]\n\"editor.gotoLine\" = [\"cmd+g\", \"cmd+k, cmd+g\"]\n\"git.commit\" = []\n",
        )
        .unwrap();
        assert!(KeymapPreset::parse("id = \"x\"\nname = \"X\"\n[keys]\na = [\"cmd+\"]\n").is_err());
        set_presets(vec![p.clone(), p.clone()]);
        assert_eq!(presets().len(), 1, "one per id");
        assert_eq!(preset_names(None)[0], (String::new(), BUILT_IN.to_string()));
        let mut d = data();
        d.base.bind("cmd+g", Action::new("editor.findNext"));
        let d = d.with_preset("other");
        let ks = |s: &str| Keystroke::parse(s).unwrap();
        let goto = Action::new("editor.gotoLine");
        assert_eq!(
            d.defaults.lookup(&ks("cmd+g")),
            [goto.clone(), Action::new("editor.findNext")]
        );
        assert!(d.defaults.lookup(&ks("cmd+l")).is_empty());
        assert!(
            d.defaults.lookup(&ks("cmd+k")).is_empty(),
            "commit's taken away"
        );
        assert_eq!(d.defaults.shortcuts_for(&goto).len(), 2);
        // Back to the built-in one.
        assert_eq!(d.with_preset("").defaults.lookup(&ks("cmd+l")), [goto]);
    }

    /// A shortcut others have (S19): who has it, Remove takes it from
    /// them, Leave lets both keep it; macOS's own shortcuts are named.
    #[test]
    fn conflicts_are_found_and_resolved_both_ways() {
        let d = data();
        let goto = Action::new("editor.gotoLine");
        let k = Shortcut::parse("cmd+k").unwrap();
        let mut o = BTreeMap::new();
        assert_eq!(holders(&d, &o, &goto, &k), ["Commit…"]);
        assert!(holders(&d, &o, &goto, &Shortcut::parse("cmd+j").unwrap()).is_empty());
        // Leave: both have it.
        add_keeping(&d, &mut o, &goto, &k);
        assert_eq!(o["editor.gotoLine"], ["cmd+l", "cmd+k"]);
        assert_eq!(holders(&d, &o, &goto, &k), ["Commit…"]);
        // Remove: only this one.
        let mut o = BTreeMap::new();
        assert_eq!(assign(&d, &mut o, &goto, &k), ["Commit…"]);
        assert!(holders(&d, &o, &goto, &k).is_empty());
        assert_eq!(
            system_shortcut(&Shortcut::parse("cmd+space").unwrap()),
            Some("Spotlight")
        );
        assert_eq!(system_shortcut(&Shortcut::parse("cmd+l").unwrap()), None);
    }

    /// A two-stroke shortcut (D-901) is kept as `"cmd+k, cmd+c"`, applied
    /// to the keymap, and names the actions its first stroke alone no
    /// longer reaches.
    #[test]
    fn two_stroke_shortcuts_are_assigned_and_warn_of_clashes() {
        let d = data();
        let mut o = BTreeMap::new();
        let goto = Action::new("editor.gotoLine");
        let chord = Shortcut::parse("cmd+k, cmd+l").unwrap();
        assert!(assign(&d, &mut o, &goto, &chord).is_empty());
        assert_eq!(o["editor.gotoLine"], ["cmd+l", "cmd+k, cmd+l"]);
        assert_eq!(shadowed(&d, &o, &goto, &chord), ["Commit…"]);
        let mut km = d.defaults.clone();
        apply(&mut km, &o);
        let mut pending = None;
        let ks = |s: &str| Keystroke::parse(s).unwrap();
        assert_eq!(
            km.resolve(&mut pending, &ks("cmd+k")),
            oxide_ui::kit::Resolved::Waiting
        );
        assert_eq!(
            km.resolve(&mut pending, &ks("cmd+l")),
            oxide_ui::kit::Resolved::Actions(vec![goto.clone()])
        );
        // From the other side: giving Commit… ⌘K alone names Line/Column….
        let commit = Action::new("git.commit");
        let one = Shortcut::parse("cmd+k").unwrap();
        assert_eq!(shadowed(&d, &o, &commit, &one), ["Line/Column…"]);
    }

    #[test]
    fn a_shortcut_moves_from_the_action_that_had_it() {
        let d = data();
        let mut o = BTreeMap::new();
        let goto = Action::new("editor.gotoLine");
        let taken = assign(&d, &mut o, &goto, &Shortcut::parse("cmd+k").unwrap());
        assert_eq!(taken, ["Commit…"]);
        assert_eq!(o["git.commit"], Vec::<String>::new());
        assert_eq!(o["editor.gotoLine"], ["cmd+l", "cmd+k"]);
        // Applied to a keymap.
        let mut km = d.defaults.clone();
        apply(&mut km, &o);
        assert_eq!(
            km.lookup(&Keystroke::parse("cmd+k").unwrap()),
            std::slice::from_ref(&goto)
        );
        assert!(km.keystrokes_for(&Action::new("git.commit")).is_empty());
        assert_eq!(km.keystrokes_for(&goto).len(), 2);
    }
}
