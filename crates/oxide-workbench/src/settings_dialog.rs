//! The Settings window (ADR 0008, D-161; a window as OpenIDEA's since
//! D-324, ⌘,): a titled window of its own (the system's traffic lights,
//! zoom off), its 40 px header the title; the search and the tree of pages
//! on the left of a split; on the right the page's header (breadcrumb,
//! Reset, the "Global | This project" scope, Back and Forward) over the
//! page; Cancel / Apply / OK below, hairlines over and under the body. Pages are generated from the settings'
//! declarations (declarative views, ADR 0003): sections as titled
//! separators, a checkbox or a label and its control per setting, its help
//! under it. A group without settings of its own is OpenIDEA's group page:
//! a description and links. The Keymap page is its own (`keymap_page`).
//!
//! Edits go to a draft copy; Apply and OK hand it back (saved to
//! `settings.toml` and the project's state), Cancel, Escape, ⌘W or the
//! window's close button drop it. The IDE stays usable meanwhile.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, SpanStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::view::{
    self, AnyView, Component, Hosted, State, ViewCx, ViewExt, embed, label, list_editor, picker,
    text_field, toggle,
};
use oxide_ui::kit::widgets::{
    Axis, Button, Hairline, Label, Panel, SearchField, Side, SplitOptions, scroll_view, split,
    ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree, WinId, WindowSpec,
    WindowStyle, actions,
};
use oxide_ui::theme;
use serde_json::Value;

use crate::settings::{Kind, Scope, SettingDef, Settings};

thread_local! {
    /// Actions pages' buttons asked for (D-754), for the workbench.
    static ASKED: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

/// The actions settings' buttons asked for since the last call (D-754).
/// The Settings window's Help (S21): the documentation for a page.
pub const SETTINGS_HELP: Action = Action::new("ide.settingsHelp");

thread_local! {
    static HELP_FOR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The previews shown (S22): bumped when the draft changes, so they're
    /// worked out again.
    static PREVIEWS: RefCell<Vec<State<u64>>> = const { RefCell::new(Vec::new()) };
}

/// The page Help was asked for, once.
pub fn take_help_page() -> Option<String> {
    HELP_FOR.with(|h| h.borrow_mut().take())
}

/// Click a page's button that performs `a` (tests).
#[cfg(test)]
pub(crate) fn ask_for_tests(a: Action) {
    ASKED.with(|q| q.borrow_mut().push(a));
}

pub fn take_asked_actions() -> Vec<Action> {
    ASKED.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// The page that isn't generated from declarations.
pub const KEYMAP_PAGE: &str = "Keymap";
/// The installed plugins (ADR 0018, D-381): built by the workbench, as
/// the Keymap page is.
pub const PLUGINS_PAGE: &str = "Plugins";
/// Settings ▸ Components (D-570).
pub const COMPONENTS_PAGE: &str = "Components";
/// Settings ▸ Editor ▸ Color Scheme (D-592), built by the workbench.
pub const COLOR_SCHEME_PAGE: &str = "Editor/Color Scheme";
/// Settings ▸ Editor ▸ Live Templates (D-628), built by the workbench.
pub const LIVE_TEMPLATES_PAGE: &str = "Editor/Live Templates";
/// Settings ▸ Appearance & Behavior ▸ Scopes and File Colors (D-735,
/// D-736), built by the workbench as [`PageEvent::ShowCustom`].
pub const SCOPES_PAGE: &str = "Appearance & Behavior/Scopes";
pub const FILE_COLORS_PAGE: &str = "Appearance & Behavior/File Colors";
/// Settings ▸ Tools ▸ MCP Server (D-693), built by the workbench.
pub const MCP_SERVER_PAGE: &str = "Tools/MCP Server";
/// Settings ▸ Tools ▸ AI Agents ▸ MCP Servers (D-694): agents' own.
pub const AGENT_MCP_PAGE: &str = "Tools/AI Agents/MCP Servers";
/// Settings ▸ Tools ▸ AI Agents ▸ Agent Registry (D-695).
pub const REGISTRY_PAGE: &str = "Tools/AI Agents/Agent Registry";
/// Settings ▸ Tools ▸ External Tools (D-818), built by the workbench.
pub const EXTERNAL_TOOLS_PAGE: &str = "Tools/External Tools";
/// The pages the workbench builds through [`PageEvent::ShowCustom`].
pub const CUSTOM_PAGES: [&str; 10] = [
    SCOPES_PAGE,
    FILE_COLORS_PAGE,
    MCP_SERVER_PAGE,
    AGENT_MCP_PAGE,
    REGISTRY_PAGE,
    EXTERNAL_TOOLS_PAGE,
    crate::intentions_page::PAGE,
    crate::copyright::PAGE,
    crate::languages_page::PAGE,
    crate::issue_links::PAGE,
];
/// Settings ▸ Editor ▸ Inspections (D-710), built by the workbench.
pub const INSPECTIONS_PAGE: &str = crate::inspections::PAGE;
/// Settings ▸ Editor ▸ Natural Languages ▸ Spelling (D-726).
pub const SPELLING_PAGE: &str = crate::spell::PAGE;

/// The window's size (OpenIDEA's), its smallest, and its sidebar's share.
const SIZE: (f32, f32) = (980.0, 720.0);
const MIN_SIZE: (f32, f32) = (900.0, 700.0);
const SIDEBAR: f32 = 0.225;

// OpenIDEA's dark tokens.
const BG: oxide_ui::theme::Token = oxide_ui::theme::DIALOG;
const BORDER: oxide_ui::theme::Token = oxide_ui::theme::SEPARATOR;
const FRAME: oxide_ui::theme::Token = oxide_ui::theme::BORDER_STRONG;
const STRONG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const TEXT: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_LABEL;
const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const SUBTLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const ACCENT: oxide_ui::theme::Token = oxide_ui::theme::ACCENT;
const SELECTED: oxide_ui::theme::Token = oxide_ui::theme::LIST_SELECTION;
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER;
const LINK: oxide_ui::theme::Token = oxide_ui::theme::LINK_BRIGHT;
const LINK_HOVER: oxide_ui::theme::Token = oxide_ui::theme::LINK_BRIGHT_HOVER;
const ERROR: oxide_ui::theme::Token = oxide_ui::theme::ERROR_TEXT;
/// A search match: the warning colour, faint (OpenIDEA's `<mark>` and
/// matched rows).
const MARK: oxide_ui::theme::Token = oxide_ui::theme::MATCH_MARK;
const MATCHED_ROW: oxide_ui::theme::Token = oxide_ui::theme::MATCH_ROW;

fn title_bar_h() -> f32 {
    if theme::compact() { 32.0 } else { 40.0 }
}

fn tree_row_h() -> f32 {
    if theme::compact() { 22.0 } else { 24.0 }
}

/// The window's edits, shared by its pages.
#[derive(Clone)]
pub struct Draft(pub Rc<RefCell<Settings>>);

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// How the window ended (or was asked to apply).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Apply,
    Cancel,
    /// Open `settings.toml` in an editor (the window closes, applying).
    EditFile,
}

// ── The pages: tree, search, groups (pure) ──────────────────────────────

/// Every page's path, in OpenIDEA's order of the top groups (the Keymap
/// among them), each group before what's under it.
fn page_paths(defs: &[SettingDef]) -> Vec<String> {
    const ORDER: [&str; 10] = [
        "Appearance & Behavior",
        "Keymap",
        "Editor",
        "Plugins",
        "Components",
        "Version Control",
        "Build, Execution, Deployment",
        "Languages & Frameworks",
        "Tools",
        // Last, as IntelliJ's (D-642).
        "Advanced Settings",
    ];
    let mut paths: Vec<String> = vec![
        KEYMAP_PAGE.to_string(),
        PLUGINS_PAGE.to_string(),
        COMPONENTS_PAGE.to_string(),
        COLOR_SCHEME_PAGE.to_string(),
        LIVE_TEMPLATES_PAGE.to_string(),
        INSPECTIONS_PAGE.to_string(),
        SPELLING_PAGE.to_string(),
    ];
    paths.extend(CUSTOM_PAGES.iter().map(|p| p.to_string()));
    for d in defs {
        let parts: Vec<&str> = d.page.split('/').collect();
        for n in 1..=parts.len() {
            let p = parts[..n].join("/");
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    let top = |p: &str| {
        let first = p.split('/').next().unwrap_or("");
        ORDER
            .iter()
            .position(|o| *o == first)
            .unwrap_or(ORDER.len())
    };
    // Appearance leads its group, as IntelliJ's (Accessibility after it,
    // D-916).
    let lead = |p: &str| !p.starts_with("Appearance & Behavior/Appearance");
    paths.sort_by(|a, b| {
        top(a)
            .cmp(&top(b))
            .then((a.contains('/') && lead(a)).cmp(&(b.contains('/') && lead(b))))
            .then(a.cmp(b))
    });
    paths
}

fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(p, _)| p)
}

fn has_children(paths: &[String], path: &str) -> bool {
    let under = format!("{path}/");
    paths.iter().any(|p| p.starts_with(&under))
}

/// A row of the tree.
#[derive(Clone, Debug, PartialEq)]
struct TreeRow {
    path: String,
    label: String,
    depth: usize,
    children: bool,
    open: bool,
    /// The label's matched bytes (a search).
    lit: Vec<Range<usize>>,
    /// The search finds the page itself (not just something under it).
    found: bool,
}

/// The search's terms: lower-cased words (OpenIDEA's: every one must be
/// found).
fn terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// What a page is found by: its path, its settings' titles, help and
/// sections.
fn page_text(defs: &[SettingDef], path: &str) -> String {
    let mut t = path.replace('/', " ").to_lowercase();
    if path == KEYMAP_PAGE {
        t.push_str(" shortcuts keys keystrokes");
    }
    if path == PLUGINS_PAGE {
        t.push_str(" extensions install languages inspections actions");
    }
    if path == COMPONENTS_PAGE {
        t.push_str(" install download tools language servers update");
    }
    if path == COLOR_SCHEME_PAGE {
        t.push_str(" colours colors theme syntax highlighting bold italic scheme");
    }
    if path == LIVE_TEMPLATES_PAGE {
        t.push_str(" snippets abbreviations expand tab variables surround");
    }
    if path == SCOPES_PAGE {
        t.push_str(" scope pattern file sets include exclude shared local");
    }
    if path == FILE_COLORS_PAGE {
        t.push_str(" colours colors tint tabs project view scope");
    }
    if path == MCP_SERVER_PAGE {
        t.push_str(" mcp model context protocol server clients auto-configure brave network");
    }
    if path == AGENT_MCP_PAGE {
        t.push_str(" mcp model context protocol servers tools agents");
    }
    if path == EXTERNAL_TOOLS_PAGE {
        t.push_str(" external tools programs commands macros arguments working directory output filters synchronize console");
    }
    if path == REGISTRY_PAGE {
        t.push_str(" acp agents registry install update browse");
    }
    if path == crate::languages_page::PAGE {
        t.push_str(" natural languages dictionaries spelling french german spanish download libreoffice hunspell");
    }
    if path == crate::copyright::PAGE {
        t.push_str(" copyright notice profiles license header update");
    }
    if path == crate::intentions_page::PAGE {
        t.push_str(" intentions context actions alt enter assists refactorings turn off disable");
    }
    if path == SPELLING_PAGE {
        t.push_str(" spelling spellchecker typo typos dictionary dictionaries words proofreading");
    }
    if path == INSPECTIONS_PAGE {
        t.push_str(" inspections profiles severity severities lints clippy problems warnings errors suppress");
    }
    for d in defs.iter().filter(|d| d.page == path) {
        for s in [d.title, d.help, d.section] {
            t.push(' ');
            t.push_str(&s.to_lowercase());
        }
    }
    t
}

fn page_matches(defs: &[SettingDef], path: &str, terms: &[String]) -> bool {
    let t = page_text(defs, path);
    // Paths are as written, titles in the UI's English: a word found in
    // either spelling (`colour` or `color`, D-1063).
    terms.iter().all(|w| {
        t.contains(w.as_str())
            || t.contains(oxide_ui::i18n::as_written(w).as_ref())
            || t.contains(oxide_ui::i18n::respelled(w).as_ref())
    })
}

/// Where `terms` are found in `label` (bytes, merged), for lighting.
fn lit(label: &str, terms: &[String]) -> Vec<Range<usize>> {
    let lower = label.to_lowercase();
    // Lower-casing kept the length (else nothing is lit).
    if lower.len() != label.len() {
        return Vec::new();
    }
    let mut out: Vec<Range<usize>> = Vec::new();
    for t in terms.iter().filter(|t| !t.is_empty()) {
        let mut from = 0;
        while let Some(i) = lower[from..].find(t.as_str()) {
            out.push(from + i..from + i + t.len());
            from += i + t.len();
        }
    }
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// The tree's rows: without a search, the open groups' children shown;
/// with one, only the pages it finds and their groups, all open.
fn tree_rows(
    paths: &[String],
    defs: &[SettingDef],
    expanded: &HashSet<String>,
    terms: &[String],
) -> Vec<TreeRow> {
    let searching = !terms.is_empty();
    let found: HashSet<&str> = if searching {
        let mut keep = HashSet::new();
        for p in paths.iter().filter(|p| page_matches(defs, p, terms)) {
            let mut cur: Option<&str> = Some(p);
            while let Some(c) = cur {
                keep.insert(c);
                cur = parent_of(c);
            }
        }
        keep
    } else {
        HashSet::new()
    };
    let mut out = Vec::new();
    for p in paths {
        if searching && !found.contains(p.as_str()) {
            continue;
        }
        // Shown while every group above it is open.
        let mut shown = true;
        let mut cur = parent_of(p);
        while let Some(c) = cur {
            if !searching && !expanded.contains(c) {
                shown = false;
                break;
            }
            cur = parent_of(c);
        }
        if !shown {
            continue;
        }
        let label = oxide_ui::i18n::tr(p.rsplit('/').next().unwrap_or("")).into_owned();
        let children = has_children(paths, p);
        out.push(TreeRow {
            found: searching && page_matches(defs, p, terms),
            lit: lit(&label, terms),
            label,
            depth: p.matches('/').count(),
            children,
            open: children && (searching || expanded.contains(p)),
            path: p.clone(),
        });
    }
    out
}

/// The page to show for a new search (OpenIDEA's): one titled as the
/// query, else one whose title starts with it, else the current one if it
/// still matches, else the first found.
fn best_page(rows: &[TreeRow], query: &str, current: &str) -> Option<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let by = |f: &dyn Fn(&str) -> bool| {
        rows.iter()
            .find(|r| f(&r.label.to_lowercase()))
            .map(|r| r.path.clone())
    };
    by(&|l| l == q)
        .or_else(|| by(&|l| l.starts_with(&q)))
        .or_else(|| {
            rows.iter()
                .any(|r| r.found && r.path == current)
                .then(|| current.to_string())
        })
        .or_else(|| rows.iter().find(|r| r.found).map(|r| r.path.clone()))
}

/// A group's description (OpenIDEA's, worded for OxIDE's pages).
fn group_description(path: &str) -> &'static str {
    match path {
        "Appearance & Behavior" => "Customize IDE appearance and behavior.",
        "Editor" => {
            "Configure code editing: fonts, minimap, sticky lines, inlay hints and code style."
        }
        "Version Control" => {
            "Configure the settings related to version control used in your project"
        }
        "Languages & Frameworks" => "Configure language servers, debuggers and build tool support.",
        "Tools" => "Configure the terminal, coding agents, external tools and other integrations.",
        _ => "",
    }
}

/// The settings on `path`, in sections (untitled first, then in the order
/// they're declared).
fn sections(defs: &[SettingDef], path: &str) -> Vec<(&'static str, Vec<SettingDef>)> {
    let mut out: Vec<(&'static str, Vec<SettingDef>)> = Vec::new();
    for d in defs.iter().filter(|d| d.page == path) {
        match out.iter_mut().find(|(s, _)| *s == d.section) {
            Some((_, v)) => v.push(d.clone()),
            None => out.push((d.section, vec![d.clone()])),
        }
    }
    out.sort_by_key(|(s, _)| !s.is_empty());
    out
}

/// A label column wide enough for the section's labels (OpenIDEA's grid
/// column, `fit-content(45%)`), from their length at 13 px.
fn label_width(defs: &[SettingDef]) -> f32 {
    let longest = defs
        .iter()
        .filter(|d| d.kind != Kind::Bool && !matches!(d.kind, Kind::List(_)))
        .map(|d| d.title.chars().count() + 1)
        .max()
        .unwrap_or(0);
    (longest as f32 * 7.2 + 6.0).clamp(60.0, 300.0)
}

// ── Rows (declarative) ──────────────────────────────────────────────────

/// One setting's row.
#[derive(Clone, PartialEq)]
struct Row {
    draft: Draft,
    def: SettingDef,
    scope: Scope,
    label_w: f32,
    /// Found by the search: tinted.
    matched: bool,
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// `key`'s value as edited in `scope`: the project's, else what it
/// inherits; the global value, else the default.
fn value_in(s: &Settings, key: &str, scope: Scope) -> Value {
    match scope {
        Scope::Project => s.get_in(key, Scope::Project).unwrap_or_else(|| {
            s.get_in(key, Scope::Global)
                .unwrap_or_else(|| s.def(key).map_or(Value::Null, |d| d.default.clone()))
        }),
        Scope::Global => s
            .get_in(key, Scope::Global)
            .unwrap_or_else(|| s.def(key).map_or(Value::Null, |d| d.default.clone())),
    }
}

impl Component for Row {
    fn body(&self, cx: &mut ViewCx) -> impl view::View {
        let d = &self.def;
        let current = value_in(&self.draft.0.borrow(), d.key, self.scope);
        let on: State<bool> = cx.state(|| current.as_bool().unwrap_or(false));
        let text: State<String> = cx.state(|| as_text(&current));
        let list: State<Vec<String>> = cx.state(|| crate::settings::list_items(&current));
        // The control's value into the draft, in the page's scope.
        // Read-only text and buttons (D-754): nothing stored.
        match &d.kind {
            Kind::Info(info) => {
                let t = (info.0)(self.draft.0.borrow().root());
                let help = (!d.help.is_empty()).then(|| {
                    let h = d.help.to_string();
                    embed(move || Help::new(h.clone()))
                });
                return oxide_ui::vstack![
                    oxide_ui::hstack![
                        label(format!("{}:", d.title))
                            .color(TEXT)
                            .width(self.label_w),
                        label(t).color(MUTED),
                    ]
                    .spacing(8.0)
                    .alignment(view::Alignment::Center),
                    help.map(|h| oxide_ui::hstack![label("").width(self.label_w + 8.0), h]),
                ]
                .spacing(4.0)
                .alignment(view::Alignment::Stretch)
                .padding(2.0)
                .boxed();
            }
            Kind::Preview(preview) => {
                // Worked out again when the draft changes (S22).
                let tick: State<u64> = cx.state(|| 0);
                PREVIEWS.with(|p| {
                    let mut p = p.borrow_mut();
                    if !p.contains(&tick) {
                        p.push(tick);
                    }
                });
                let _ = tick.get();
                let t = {
                    let s = self.draft.0.borrow();
                    (preview.0)(&s, s.root())
                };
                // A line a label, tabs shown as the editor's whitespace
                // marks show them.
                let lines: Vec<AnyView> = t
                    .lines()
                    .map(|l| {
                        let l = l.replace('\t', "→   ");
                        label(if l.is_empty() { " ".to_string() } else { l })
                            .mono()
                            .color(TEXT)
                            .boxed()
                    })
                    .collect();
                return oxide_ui::vstack![
                    label(format!("{}:", d.title)).color(TEXT),
                    view::vstack(lines)
                        .spacing(0.0)
                        .alignment(view::Alignment::Leading),
                ]
                .spacing(6.0)
                .alignment(view::Alignment::Stretch)
                .padding(2.0)
                .boxed();
            }
            Kind::Button(action) => {
                let a = action.clone();
                let help = (!d.help.is_empty()).then(|| {
                    let h = d.help.to_string();
                    embed(move || Help::new(h.clone()))
                });
                return oxide_ui::vstack![
                    oxide_ui::hstack![
                        label("").width(self.label_w),
                        view::button(d.title).on_click(move || {
                            ASKED.with(|q| q.borrow_mut().push(a.clone()));
                        }),
                    ]
                    .spacing(8.0)
                    .alignment(view::Alignment::Center),
                    help.map(|h| oxide_ui::hstack![label("").width(self.label_w + 8.0), h]),
                ]
                .spacing(4.0)
                .alignment(view::Alignment::Stretch)
                .padding(2.0)
                .boxed();
            }
            _ => {}
        }
        let value = match &d.kind {
            Kind::Bool => Some(Value::Bool(on.get())),
            Kind::Int { .. } => text.get().trim().parse::<i64>().ok().map(Value::from),
            Kind::Text | Kind::Choice(_) | Kind::Computed(_) => Some(Value::from(text.get())),
            Kind::List(_) => Some(Value::from(list.get())),
            Kind::Info(_) | Kind::Button(_) | Kind::Preview(_) => None,
        };
        let invalid = value.is_none();
        if let Some(v) = value {
            let mut s = self.draft.0.borrow_mut();
            if value_in(&s, d.key, self.scope) != v {
                s.set(d.key, Some(v), self.scope);
            }
        }
        let help = (!d.help.is_empty()).then(|| {
            let t = d.help.to_string();
            embed(move || Help::new(t.clone()))
        });
        let row: AnyView = match &d.kind {
            // A checkbox and its label; the help under the label.
            Kind::Bool => oxide_ui::vstack![
                toggle(d.title, on),
                help.map(|h| oxide_ui::hstack![label("").width(24.0), h]),
            ]
            .spacing(2.0)
            .alignment(view::Alignment::Stretch)
            .boxed(),
            // A list (D-782): its title over it, the help under it, as
            // IntelliJ's Trusted Locations.
            Kind::List(items) => oxide_ui::vstack![
                label(format!("{}:", d.title)).color(TEXT),
                list_editor(list, *items)
                    .label(d.title)
                    .empty_text(oxide_ui::i18n::tr_args(
                        "No {what}",
                        &[("what", &d.title.to_lowercase())],
                    )),
                help,
            ]
            .spacing(6.0)
            .alignment(view::Alignment::Stretch)
            .boxed(),
            kind => {
                let control: AnyView = match kind {
                    Kind::Int { min, max } => oxide_ui::hstack![
                        text_field(format!("{min}–{max}"), text).width(64.0),
                        invalid.then(|| label(format!("Enter a value between {min} and {max}"))
                            .size(12.0)
                            .color(ERROR)),
                    ]
                    .spacing(8.0)
                    .alignment(view::Alignment::Center)
                    .boxed(),
                    Kind::Choice(options) => picker(
                        options
                            .iter()
                            .map(|&(value, name)| (value.to_string(), name.to_string()))
                            .collect(),
                        text,
                    )
                    .width(220.0)
                    .boxed(),
                    Kind::Computed(find) => {
                        let mut options = (find.0)(self.draft.0.borrow().root());
                        // A saved value no longer found stays, marked
                        // (IntelliJ's missing SDK).
                        let v = text.get();
                        let missing = !v.is_empty() && !options.iter().any(|(o, _)| *o == v);
                        if missing {
                            let shown = v.split_once(':').map_or(v.as_str(), |(_, p)| p);
                            options.push((v.clone(), format!("⚠ Not found: {shown}")));
                        }
                        // Fonts, each shown in itself (D-1143); one not
                        // found in the UI's.
                        let fonts = d.fonts.map_or_else(Vec::new, |default| {
                            let found = options.len() - usize::from(missing);
                            options
                                .iter()
                                .enumerate()
                                .map(|(i, (v, _))| {
                                    (i < found)
                                        .then(|| if v.is_empty() { default } else { v }.to_string())
                                })
                                .collect()
                        });
                        picker(options, text).fonts(fonts).width(320.0).boxed()
                    }
                    // Paths and commands get the wide field.
                    _ => {
                        let wide = d.key.ends_with(".path") || d.key.ends_with(".command");
                        text_field("", text)
                            .width(if wide { 360.0 } else { 240.0 })
                            .boxed()
                    }
                };
                oxide_ui::vstack![
                    oxide_ui::hstack![
                        label(format!("{}:", d.title))
                            .color(TEXT)
                            .width(self.label_w),
                        control,
                    ]
                    .spacing(8.0)
                    .alignment(view::Alignment::Center),
                    help.map(|h| oxide_ui::hstack![label("").width(self.label_w + 8.0), h]),
                ]
                .spacing(4.0)
                .alignment(view::Alignment::Stretch)
                .boxed()
            }
        };
        if self.matched {
            row.padding(2.0)
                .background(MATCHED_ROW)
                .rounded(4.0)
                .boxed()
        } else {
            row.padding(2.0).boxed()
        }
    }
}

/// A section's title: its text, then a rule to the right edge (IDEA's
/// titled separator).
struct SectionTitle {
    title: String,
}

impl Widget for SectionTitle {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(22.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let l = cx.text.shape_line(
            &oxide_ui::i18n::tr(&self.title),
            &[],
            STRONG.get(),
            &ui_style(13.0),
            s,
        );
        let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &l, (b.x, y));
        let x = b.x + l.width / s + 8.0;
        let ry = ((b.y + b.h / 2.0) * s).round() / s;
        if x < b.x + b.w {
            cx.scene.quad(Quad::fill(
                Rect::new(x, ry, b.x + b.w - x, 1.0 / s),
                BORDER.get(),
            ));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Heading);
        cx.node.set_label(self.title.clone());
    }

    oxide_ui::impl_as_any!();
}

/// A page: its sections, each a titled separator over its rows,
/// indented 18 px.
#[derive(Clone, PartialEq)]
struct Page {
    draft: Draft,
    sections: Vec<(&'static str, Vec<SettingDef>)>,
    scope: Scope,
    terms: Vec<String>,
}

impl Component for Page {
    fn body(&self, _cx: &mut ViewCx) -> impl view::View {
        let mut items: Vec<AnyView> = Vec::new();
        for (title, defs) in &self.sections {
            let label_w = label_width(defs);
            let rows: Vec<AnyView> = defs
                .iter()
                .map(|d| {
                    let hay = format!("{} {}", d.title, d.help).to_lowercase();
                    Row {
                        draft: self.draft.clone(),
                        def: d.clone(),
                        scope: self.scope,
                        label_w,
                        matched: self.terms.iter().any(|t| hay.contains(t.as_str())),
                    }
                    .boxed()
                })
                .collect();
            let rows = view::vstack(rows)
                .spacing(6.0)
                .alignment(view::Alignment::Stretch);
            if title.is_empty() {
                items.push(rows.boxed());
            } else {
                let t = title.to_string();
                items.push(
                    oxide_ui::vstack![
                        embed(move || SectionTitle { title: t.clone() }),
                        oxide_ui::hstack![label("").width(18.0), rows.grow()],
                    ]
                    .spacing(6.0)
                    .alignment(view::Alignment::Stretch)
                    .boxed(),
                );
            }
        }
        if items.is_empty() {
            items.push(label("Nothing to set here.").color(SUBTLE).boxed());
        }
        view::vstack(items)
            .spacing(22.0)
            .alignment(view::Alignment::Stretch)
    }
}

/// A setting's help: 12 px, muted, wrapped to the room it has.
struct Help {
    text: String,
    /// Shaped once (D-268), for its scale and color: layout measures it
    /// several times a pass, and a window being resized lays out every
    /// frame.
    block: Option<(f32, Color, oxide_render::TextBlock)>,
    /// Its last wrap, by width.
    wrapped: Option<(f32, oxide_render::ShapedLine)>,
}

impl Help {
    fn new(text: String) -> Self {
        Self {
            text,
            block: None,
            wrapped: None,
        }
    }

    fn shaped(
        &mut self,
        text: &mut oxide_render::TextSystem,
        scale: f32,
        w: f32,
    ) -> &oxide_render::ShapedLine {
        let color = SUBTLE.get();
        let w = w.max(40.0);
        if self
            .block
            .as_ref()
            .is_none_or(|(s, c, _)| *s != scale || *c != color)
        {
            let block = text.prepare_block(
                &self.text,
                &[] as &[(Range<usize>, SpanStyle)],
                color,
                &ui_style(12.0),
                scale,
            );
            self.block = Some((scale, color, block));
            self.wrapped = None;
        }
        if self.wrapped.as_ref().is_none_or(|(at, _)| *at != w)
            && let Some((_, _, block)) = &mut self.block
        {
            self.wrapped = Some((w, text.wrap_block(block, w)));
        }
        &self.wrapped.as_ref().expect("just wrapped").1
    }
}

impl Widget for Help {
    fn style(&self) -> Style {
        // Its width from the row (then its height measured for it).
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            flex_basis: Dimension::length(0.0),
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut oxide_ui::kit::MeasureCx, w: Option<f32>) -> (f32, f32) {
        // Asked without a width (its smallest): it wraps to anything, so
        // it never makes its row wider than the page.
        let Some(w) = w else {
            let l = self.shaped(cx.text, cx.scale, 600.0);
            return (40.0, l.height / cx.scale + 2.0);
        };
        let l = self.shaped(cx.text, cx.scale, w);
        ((l.width / cx.scale).min(w), l.height / cx.scale + 2.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.shaped(cx.text, cx.scale, b.w);
        if let Some((_, l)) = &self.wrapped {
            cx.text.paint_line(cx.scene, l, (b.x, b.y));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Paragraph);
        cx.node.set_label(self.text.clone());
    }

    oxide_ui::impl_as_any!();
}

// ── The window's widgets (imperative) ───────────────────────────────────

/// What the window's widgets ask (applied in `poll`).
#[derive(Clone, Debug, PartialEq)]
enum Req {
    Select(String),
    Toggle(String),
    /// ↑↓ (from the tree or the search field), Home, End, PageUp/Down.
    Step(i32),
    Home,
    End,
    /// ← (collapse, or up to the parent) and → (expand, or the first
    /// child).
    Left,
    Right,
    Escape,
    Close,
    Back,
    Forward,
    Reset,
    Scope(Scope),
    /// Copy to This project / Copy to Global (S22, IntelliJ's scheme
    /// copies): the page's values into the other scope, which is shown.
    CopyScope,
    Outcome(Outcome),
    /// ? (S21): the documentation for the page shown.
    Help,
}

type Reqs = Rc<RefCell<Vec<Req>>>;

/// The window's root: its background, and the keys meant for the window
/// (Escape, ⌘W, ⌘, and the search field's ↑↓).
struct SettingsRoot {
    reqs: Reqs,
}

impl Widget for SettingsRoot {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, BG.get()));
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let id = action.0.as_ref();
        let req = if *action == actions::CANCEL {
            Req::Escape
        } else if *action == actions::MOVE_UP {
            Req::Step(-1)
        } else if *action == actions::MOVE_DOWN {
            Req::Step(1)
        } else if id == "editor.closeTab" {
            // ⌘W closes this window, not an editor tab behind it.
            Req::Close
        } else if id == "ide.settings" {
            // ⌘, here: it's open already.
            return true;
        } else {
            return false;
        };
        self.reqs.borrow_mut().push(req);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        let id = action.0.as_ref();
        *action == actions::CANCEL || id == "editor.closeTab" || id == "ide.settings"
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Settings");
    }

    oxide_ui::impl_as_any!();
}

/// The header: the title after the traffic lights, the rest a handle to
/// move the window by.
struct TitleBar;

impl Widget for TitleBar {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(title_bar_h()),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_render::TextStyle {
            weight: 600.0,
            ..ui_style(13.0)
        };
        let l = cx.text.shape_line("Settings", &[], STRONG.get(), &style, s);
        // Past the traffic lights (OpenIDEA's 82 px).
        let x = b.x + oxide_ui::title_bar_leading_inset().max(10.0) + 4.0;
        let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &l, (x, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                if let Some(w) = cx.window() {
                    let _ = w.drag_window();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TitleBar);
        cx.node.set_label("Settings");
    }

    oxide_ui::impl_as_any!();
}

/// The tree of pages (OpenIDEA's): chevrons, groups bold, edited pages
/// blue, the selection a full-width band.
struct PageTree {
    rows: Vec<TreeRow>,
    selected: Option<usize>,
    dirty: HashSet<String>,
    hover: Option<usize>,
    reqs: Reqs,
}

impl PageTree {
    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let i = ((y - b.y) / tree_row_h()).floor();
        (i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }
}

impl Widget for PageTree {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.rows.len().max(1) as f32 * tree_row_h() + 6.0),
            },
            ..Default::default()
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let h = tree_row_h();
        if self.rows.is_empty() {
            let l = cx
                .text
                .shape_line("No matches", &[], SUBTLE.get(), &ui_style(13.0), s);
            cx.text.paint_line(cx.scene, &l, (b.x + 12.0, b.y + 8.0));
            return;
        }
        for (i, r) in self.rows.iter().enumerate() {
            let y = b.y + i as f32 * h;
            let band = Rect::new(b.x, y, b.w, h);
            if self.selected == Some(i) {
                cx.scene.quad(Quad::fill(band, SELECTED.get()));
            } else if self.hover == Some(i) {
                cx.scene.quad(Quad::fill(band, HOVER.get()));
            }
            let mut x = b.x + 4.0 + r.depth as f32 * 20.0;
            if r.children {
                let icon = if r.open {
                    oxide_ui::icons::chevron_down()
                } else {
                    oxide_ui::icons::chevron_right()
                };
                cx.text
                    .paint_icon(cx.scene, icon, (x, y + (h - 16.0) / 2.0), 16.0, 0.6);
            }
            x += 16.0 + 4.0;
            let color = if self.dirty.contains(&r.path) {
                ACCENT
            } else {
                STRONG
            };
            let style = oxide_render::TextStyle {
                weight: if r.depth == 0 { 600.0 } else { 400.0 },
                ..ui_style(13.0)
            };
            let l = cx.text.shape_line(&r.label, &[], color.get(), &style, s);
            let ly = ((y + (h - l.height / s) / 2.0) * s).round() / s;
            for m in &r.lit {
                let a = l.x_for_byte(m.start) / s;
                let e = l.x_for_byte(m.end) / s;
                cx.scene.quad(
                    Quad::fill(Rect::new(x + a, ly, e - a, l.height / s), MARK.get()).rounded(2.0),
                );
            }
            cx.scene
                .push_clip(Rect::new(x, y, (b.x + b.w - 8.0 - x).max(0.0), h));
            cx.text.paint_line(cx.scene, &l, (x, ly));
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let h = self.row_at(b, pos.1);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.row_at(b, pos.1) {
                    let r = &self.rows[i];
                    let chevron = b.x + 4.0 + r.depth as f32 * 20.0;
                    let req = if r.children && pos.0 >= chevron && pos.0 < chevron + 16.0 {
                        Req::Toggle(r.path.clone())
                    } else {
                        Req::Select(r.path.clone())
                    };
                    self.reqs.borrow_mut().push(req);
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let a = action;
        let req = if *a == actions::MOVE_DOWN {
            Req::Step(1)
        } else if *a == actions::MOVE_UP {
            Req::Step(-1)
        } else if *a == actions::PAGE_DOWN {
            Req::Step(10)
        } else if *a == actions::PAGE_UP {
            Req::Step(-10)
        } else if *a == actions::MOVE_TO_BEGINNING_OF_DOCUMENT {
            Req::Home
        } else if *a == actions::MOVE_TO_END_OF_DOCUMENT {
            Req::End
        } else if *a == actions::MOVE_LEFT {
            Req::Left
        } else if *a == actions::MOVE_RIGHT {
            Req::Right
        } else {
            return false;
        };
        self.reqs.borrow_mut().push(req);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::PAGE_DOWN,
            actions::PAGE_UP,
            actions::MOVE_TO_BEGINNING_OF_DOCUMENT,
            actions::MOVE_TO_END_OF_DOCUMENT,
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Settings pages");
    }

    oxide_ui::impl_as_any!();
}

/// A link (OpenIDEA's text button): blue, lighter and underlined when
/// hovered.
struct Link {
    text: String,
    hover: bool,
    req: Req,
    reqs: Reqs,
    size: f32,
}

impl Link {
    fn new(text: impl Into<String>, req: Req, reqs: &Reqs) -> Self {
        Self {
            text: text.into(),
            hover: false,
            req,
            reqs: reqs.clone(),
            size: 13.0,
        }
    }
}

impl Widget for Link {
    /// A link: the pointing hand.
    fn mouse_cursor(&self, _frame: Rect, _pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        Some(winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut oxide_ui::kit::MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let l = cx
            .text
            .shape_line(&self.text, &[], LINK.get(), &ui_style(self.size), cx.scale);
        (l.width / cx.scale + 2.0, 20.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let c = if self.hover { LINK_HOVER } else { LINK };
        let spans = [(
            0..self.text.len(),
            SpanStyle {
                color: c.get(),
                underline: self.hover,
                ..Default::default()
            },
        )];
        let l = cx
            .text
            .shape_block(&self.text, &spans, c.get(), &ui_style(self.size), s, 1.0e6);
        let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &l, (b.x + 1.0, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.reqs.borrow_mut().push(self.req.clone());
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.text.clone());
    }

    oxide_ui::impl_as_any!();
}

/// The page's breadcrumb: its path, bold, chevrons between.
struct Breadcrumb {
    path: String,
}

impl Widget for Breadcrumb {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(20.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_render::TextStyle {
            weight: 600.0,
            ..ui_style(13.0)
        };
        let mut x = b.x;
        cx.scene.push_clip(b);
        for (i, part) in self.path.split('/').enumerate() {
            if i > 0 {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::chevron_right(),
                    (x + 4.0, b.y + (b.h - 12.0) / 2.0),
                    12.0,
                    0.5,
                );
                x += 12.0 + 8.0;
            }
            let l = cx
                .text
                .shape_line(&oxide_ui::i18n::tr(part), &[], STRONG.get(), &style, s);
            let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &l, (x, y));
            x += l.width / s;
        }
        cx.scene.pop_clip();
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Heading);
        cx.node.set_label(self.path.replace('/', " › "));
    }

    oxide_ui::impl_as_any!();
}

/// OpenIDEA's scope switch: "Global | This project", the chosen segment
/// filled.
struct ScopeSwitch {
    scope: Scope,
    hover: Option<usize>,
    reqs: Reqs,
    /// Each segment's x and width (from the left).
    segs: Vec<(f32, f32)>,
}

const SCOPES: [(&str, Scope); 2] = [("Global", Scope::Global), ("This project", Scope::Project)];

impl Widget for ScopeSwitch {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut oxide_ui::kit::MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let mut x = 2.0;
        self.segs.clear();
        for (t, _) in SCOPES {
            let l = cx
                .text
                .shape_line(t, &[], MUTED.get(), &ui_style(12.0), cx.scale);
            let w = l.width / cx.scale + 20.0;
            self.segs.push((x, w));
            x += w;
        }
        (x + 2.0, 24.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(b, Color::rgba(0.0, 0.0, 0.0, 0.0))
                .rounded(4.0)
                .border(1.0, FRAME.get()),
        );
        for (i, ((t, sc), (x, w))) in SCOPES.iter().zip(self.segs.clone()).enumerate() {
            let r = Rect::new(b.x + x, b.y + 2.0, w, 20.0);
            let on = *sc == self.scope;
            if on {
                cx.scene.quad(Quad::fill(r, FRAME.get()).rounded(3.0));
            }
            let c = if on {
                STRONG
            } else if self.hover == Some(i) {
                TEXT
            } else {
                MUTED
            };
            let l = cx.text.shape_line(t, &[], c.get(), &ui_style(12.0), s);
            let y = ((r.y + (r.h - l.height / s) / 2.0) * s).round() / s;
            cx.text
                .paint_line(cx.scene, &l, (r.x + (r.w - l.width / s) / 2.0, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        let at = |p: (f32, f32), segs: &[(f32, f32)]| {
            segs.iter()
                .position(|(x, w)| p.0 >= b.x + x && p.0 < b.x + x + w)
        };
        match event {
            Event::MouseMoved { pos } => {
                let h = at(*pos, &self.segs);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                self.hover = None;
                cx.set_needs_display();
                false
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(*pos, &self.segs) {
                    self.reqs.borrow_mut().push(Req::Scope(SCOPES[i].1));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::RadioGroup);
        cx.node.set_label("Settings scope");
    }

    oxide_ui::impl_as_any!();
}

/// Back or Forward: a 20 px icon button, faded while there's nowhere to
/// go.
struct NavButton {
    icon: &'static oxide_render::Icon,
    enabled: bool,
    hover: bool,
    req: Req,
    reqs: Reqs,
    tip: &'static str,
}

impl Widget for NavButton {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(20.0),
                height: Dimension::length(20.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        if self.hover && self.enabled {
            cx.scene
                .quad(Quad::fill(b, oxide_ui::theme::HOVER_STRONG.get()).rounded(4.0));
        }
        cx.text.paint_icon(
            cx.scene,
            self.icon,
            (b.x + 2.0, b.y + 2.0),
            16.0,
            if self.enabled { 1.0 } else { 0.4 },
        );
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.tip.into())
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                if self.enabled {
                    self.reqs.borrow_mut().push(self.req.clone());
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.tip);
    }

    oxide_ui::impl_as_any!();
}

/// A group's page (OpenIDEA's): its description, then links to what's
/// under it.
struct GroupPage {
    description: String,
    links: Vec<(String, String)>,
    hover: Option<usize>,
    reqs: Reqs,
    /// The links' rects (from the top left).
    rects: Vec<Rect>,
    width: f32,
}

impl GroupPage {
    fn layout(&mut self, text: &mut oxide_render::TextSystem, scale: f32, w: f32) -> f32 {
        let mut y = 8.0;
        if !self.description.is_empty() {
            let l = text.shape_block(
                &self.description,
                &[] as &[(Range<usize>, SpanStyle)],
                TEXT.get(),
                &ui_style(13.0),
                scale,
                w.min(720.0),
            );
            y += l.height / scale + 14.0;
        }
        self.rects.clear();
        for (label, _) in &self.links {
            let l = text.shape_line(label, &[], LINK.get(), &ui_style(13.0), scale);
            self.rects.push(Rect::new(32.0, y, l.width / scale, 20.0));
            y += 22.0;
        }
        y
    }
}

impl Widget for GroupPage {
    /// The pointing hand over a link.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let (x, y) = (pos.0 - frame.x, pos.1 - frame.y);
        self.rects
            .iter()
            .any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .then_some(winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut oxide_ui::kit::MeasureCx, w: Option<f32>) -> (f32, f32) {
        let w = w.unwrap_or(600.0);
        self.width = w;
        (w, self.layout(cx.text, cx.scale, w))
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.layout(cx.text, s, b.w);
        if !self.description.is_empty() {
            let l = cx.text.shape_block(
                &self.description,
                &[] as &[(Range<usize>, SpanStyle)],
                TEXT.get(),
                &ui_style(13.0),
                s,
                b.w.min(720.0),
            );
            cx.text.paint_line(cx.scene, &l, (b.x, b.y + 8.0));
        }
        for (i, ((label, _), r)) in self.links.iter().zip(self.rects.clone()).enumerate() {
            let hot = self.hover == Some(i);
            let c = if hot { LINK_HOVER } else { LINK };
            let spans = [(
                0..label.len(),
                SpanStyle {
                    color: c.get(),
                    underline: hot,
                    ..Default::default()
                },
            )];
            let l = cx
                .text
                .shape_block(label, &spans, c.get(), &ui_style(13.0), s, 1.0e6);
            let y = ((b.y + r.y + (r.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &l, (b.x + r.x, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        let at = |p: (f32, f32), rects: &[Rect]| {
            rects.iter().position(|r| {
                let (x, y) = (p.0 - b.x, p.1 - b.y);
                x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
            })
        };
        match event {
            Event::MouseMoved { pos } => {
                let h = at(*pos, &self.rects);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                self.hover = None;
                cx.set_needs_display();
                false
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(*pos, &self.rects) {
                    self.reqs
                        .borrow_mut()
                        .push(Req::Select(self.links[i].1.clone()));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.description.clone());
    }

    oxide_ui::impl_as_any!();
}

// ── The workbench's modal dialogs' frame ────────────────────────────────

/// The window-filling overlay of the workbench's modal dialogs (Run/Debug
/// Configurations, View Breakpoints): dims what's behind and swallows
/// input outside the box; Escape cancels, Enter is OK. (Settings is a
/// window of its own since D-324.)
pub(crate) struct Scrim {
    pub outcome: Rc<Cell<Option<Outcome>>>,
    /// The dialog's name, for accessibility.
    pub label: &'static str,
}

impl Widget for Scrim {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, oxide_ui::theme::SCRIM.get()));
    }

    fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
        // Nothing behind the dialog gets the mouse while it's open.
        matches!(
            event,
            Event::MouseDown { .. }
                | Event::MouseUp { .. }
                | Event::MouseDragged { .. }
                | Event::Scroll { .. }
        )
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL {
            self.outcome.set(Some(Outcome::Cancel));
            return true;
        }
        if *action == actions::INSERT_NEWLINE {
            self.outcome.set(Some(Outcome::Ok));
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::CANCEL || *action == actions::INSERT_NEWLINE
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label(self.label);
    }

    oxide_ui::impl_as_any!();
}

// ── The window ──────────────────────────────────────────────────────────

struct Open {
    win: WinId,
    tree_view: WidgetId,
    search: WidgetId,
    split: WidgetId,
    breadcrumb: WidgetId,
    reset: WidgetId,
    scope_switch: WidgetId,
    /// Copy to This project / Copy to Global (S22).
    copy_scope: WidgetId,
    scope_note: WidgetId,
    back: WidgetId,
    forward: WidgetId,
    doc: WidgetId,
    apply: WidgetId,
    /// Why Apply or OK can't (D-647), in the footer.
    error: WidgetId,
    /// What's shown: a page of settings, a group's page, or the Keymap's
    /// parent.
    page: Option<Hosted<Page>>,
    group: Option<WidgetId>,
    pub keymap: Option<WidgetId>,
    /// The Plugins page's parent while it shows.
    pub plugins: Option<WidgetId>,
    /// The Components page's parent while it shows.
    pub components: Option<WidgetId>,
    /// The Color Scheme page's parent while it shows (D-592).
    pub color_scheme: Option<WidgetId>,
    /// The Live Templates page's parent while it shows (D-628).
    pub live_templates: Option<WidgetId>,
    /// A page the workbench builds (`CUSTOM_PAGES`, D-693): its path and
    /// parent while it shows.
    pub custom: Option<(String, WidgetId)>,
    /// The Inspections page's parent while it shows (D-710).
    pub inspections: Option<WidgetId>,
    /// The Spelling page's (D-726).
    pub spelling: Option<WidgetId>,
    reqs: Reqs,
    draft: Draft,
    /// The values as last applied (what Cancel and Reset go back to).
    original: Settings,
    has_project: bool,
    /// The page shown, and what it was built for (its path, scope,
    /// search, and a count bumped by Reset).
    current: String,
    shown: Option<(String, Scope, Vec<String>, u64)>,
    resets: u64,
    expanded: HashSet<String>,
    query: String,
    /// The scope chosen per page (else This project where the project
    /// already has values there).
    scopes: std::collections::HashMap<String, Scope>,
    history: Vec<String>,
    at: usize,
    /// The draft's version the tree's edited pages were found for.
    dirty_for: Option<u64>,
}

/// What the window needs from the workbench on a frame.
pub enum PageEvent {
    /// The Keymap page was selected: build it into this parent (in the
    /// window's tree).
    ShowKeymap(WidgetId),
    /// The Keymap page was left: it's gone.
    HideKeymap,
    /// The Plugins page was selected, or left (D-381).
    ShowPlugins(WidgetId),
    HidePlugins,
    /// The Components page was selected, or left (D-570).
    ShowComponents(WidgetId),
    HideComponents,
    /// The Color Scheme page was selected, or left (D-592).
    ShowColorScheme(WidgetId),
    HideColorScheme,
    /// The Live Templates page was selected, or left (D-628).
    ShowLiveTemplates(WidgetId),
    HideLiveTemplates,
    /// A page the workbench builds (`CUSTOM_PAGES`, D-693) was selected,
    /// or left.
    ShowCustom(String, WidgetId),
    HideCustom,
    ShowInspections(WidgetId),
    HideInspections,
    ShowSpelling(WidgetId),
    HideSpelling,
}

/// What can't be applied (D-647, IntelliJ's `ConfigurationException`):
/// the page it's on and why.
pub type Validator = Rc<dyn Fn(&Settings) -> Option<(String, String)>>;

#[derive(Default)]
pub struct SettingsDialog {
    open: Option<Open>,
    /// Asked before Apply and OK (D-647): a problem keeps the window as
    /// it is, its message in the footer and its page shown.
    pub validator: Option<Validator>,
    /// Where the window was (screen, logical px), to open there again.
    pub frame: Option<Rect>,
    /// The sidebar's width, as last dragged.
    pub sidebar: Option<f32>,
    /// A page's working copy has edits the draft doesn't hold (D-818:
    /// External Tools): Apply is enabled for them too.
    pub other_pending: bool,
}

fn panel(style: Style) -> Panel {
    Panel::new(style)
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn row_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: px(gap),
            height: px(0.0),
        },
        ..Default::default()
    }
}

impl SettingsDialog {
    /// Open the window (or bring it forward) with a draft of `settings`;
    /// `has_project`: offer per-project values.
    pub fn show(&mut self, main: &mut WidgetTree, settings: &Settings, has_project: bool) {
        if let Some(o) = &self.open
            && let Some(w) = main.window_mut(o.win)
        {
            w.focus();
            return;
        }
        self.open = None;
        let frame = self.frame.unwrap_or_else(|| {
            // Centred over the IDE, never above its top.
            let (ox, oy) = main.screen_origin();
            let size = main
                .root()
                .map(|r| main.frame(r))
                .map_or(SIZE, |f| (f.w, f.h));
            let (w, h) = SIZE;
            Rect::new(
                ox + ((size.0 - w) / 2.0).max(0.0),
                oy + ((size.1 - h) / 2.0).max(0.0),
                w,
                h,
            )
        });
        let reqs: Reqs = Rc::default();
        let win = main.open_window(
            WindowSpec {
                title: "Settings".into(),
                frame,
                min_size: MIN_SIZE,
                style: WindowStyle::Titled {
                    title_bar: title_bar_h(),
                    maximizable: false,
                },
            },
            SettingsRoot { reqs: reqs.clone() },
        );
        let tree = main.window_tree(win).expect("just opened");
        let root = tree.root().expect("its root");
        tree.add_child(root, TitleBar);
        // Hairlines between the title and the settings, and the settings
        // and the buttons (D-574).
        tree.add_child(root, Hairline(oxide_ui::theme::SHELL.into()));
        // The body: the sidebar and the page, split.
        let body = tree.add_child(
            root,
            panel(Style {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let sidebar = tree.add(panel(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }));
        let field_box = tree.add_child(
            sidebar,
            panel(Style {
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(5.0),
                    right: px(5.0),
                    top: px(7.0),
                    bottom: px(6.0),
                },
                ..Default::default()
            }),
        );
        let search = tree.add_child(
            field_box,
            SearchField::new("")
                // ↑↓ move the tree's selection, the focus staying here.
                .pass_through(|a, _| *a == actions::MOVE_UP || *a == actions::MOVE_DOWN),
        );
        let tree_host = tree.add_child(
            sidebar,
            panel(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let (_, tree_doc) = scroll_view(tree, tree_host, Style::default());
        let tree_view = tree.add_child(
            tree_doc,
            PageTree {
                rows: Vec::new(),
                selected: None,
                dirty: HashSet::new(),
                hover: None,
                reqs: reqs.clone(),
            },
        );
        let content = tree.add(panel(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }));
        let width = self.sidebar.unwrap_or(frame.w * SIDEBAR);
        let split = split(
            tree,
            body,
            sidebar,
            content,
            SplitOptions {
                min: 160.0,
                max_fraction: 0.4,
                line: BORDER.into(),
                ..SplitOptions::new(Axis::Horizontal, Side::Leading, width)
            },
        );
        // The page's header: breadcrumb, Reset, scope, Back / Forward.
        let header = tree.add_child(
            content,
            panel(Style {
                flex_shrink: 0.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::auto(),
                    height: LengthPercentageAuto::length(40.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(20.0),
                    right: px(12.0),
                    top: px(0.0),
                    bottom: px(0.0),
                },
                ..row_style(12.0)
            }),
        );
        let breadcrumb = tree.add_child(
            header,
            Breadcrumb {
                path: String::new(),
            },
        );
        let reset = tree.add_child(header, Link::new("Reset", Req::Reset, &reqs));
        tree.set_hidden(reset, true);
        let scope_switch = tree.add_child(
            header,
            ScopeSwitch {
                scope: Scope::Global,
                hover: None,
                reqs: reqs.clone(),
                segs: Vec::new(),
            },
        );
        tree.set_hidden(scope_switch, true);
        let copy_scope = tree.add_child(
            header,
            Link::new("Copy to This project", Req::CopyScope, &reqs),
        );
        tree.set_hidden(copy_scope, true);
        let nav = tree.add_child(header, panel(row_style(2.0)));
        let back = tree.add_child(
            nav,
            NavButton {
                icon: oxide_ui::icons::general_left(),
                enabled: false,
                hover: false,
                req: Req::Back,
                reqs: reqs.clone(),
                tip: "Back",
            },
        );
        let forward = tree.add_child(
            nav,
            NavButton {
                icon: oxide_ui::icons::general_right(),
                enabled: false,
                hover: false,
                req: Req::Forward,
                reqs: reqs.clone(),
                tip: "Forward",
            },
        );
        let scope_note = tree.add_child(
            content,
            Label::new("").size(12.0).color(SUBTLE).with_style(Style {
                flex_shrink: 0.0,
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(20.0),
                    right: LengthPercentageAuto::length(16.0),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::length(6.0),
                },
                ..Default::default()
            }),
        );
        tree.set_hidden(scope_note, true);
        let page_host = tree.add_child(
            content,
            panel(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let (_, scroll_doc) = scroll_view(tree, page_host, Style::default());
        let doc = tree.add_child(
            scroll_doc,
            panel(Style {
                flex_direction: FlexDirection::Column,
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(20.0),
                    right: px(20.0),
                    top: px(4.0),
                    bottom: px(20.0),
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                max_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(720.0),
                    height: LengthPercentageAuto::auto(),
                },
                ..Default::default()
            }),
        );
        tree.add_child(root, Hairline(oxide_ui::theme::SHELL.into()));
        // The footer: the file at the left; Cancel, Apply, OK (macOS's
        // order) at the right.
        let footer = tree.add_child(
            root,
            panel(Style {
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(16.0),
                    right: px(16.0),
                    top: px(12.0),
                    bottom: px(12.0),
                },
                ..row_style(12.0)
            }),
        );
        tree.add_child(
            footer,
            Link::new("Edit settings.toml", Req::Outcome(Outcome::EditFile), &reqs),
        );
        // Contextual help (S21), as IntelliJ's ? in the corner.
        tree.add_child(footer, Link::new("?  Help", Req::Help, &reqs));
        let error = tree.add_child(footer, Label::new("").color(oxide_ui::theme::ERROR_TEXT));
        tree.set_hidden(error, true);
        tree.add_child(
            footer,
            panel(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let mut apply = None;
        let order: [(&str, Outcome); 3] = if cfg!(target_os = "macos") {
            [
                ("Cancel", Outcome::Cancel),
                ("Apply", Outcome::Apply),
                ("OK", Outcome::Ok),
            ]
        } else {
            [
                ("OK", Outcome::Ok),
                ("Cancel", Outcome::Cancel),
                ("Apply", Outcome::Apply),
            ]
        };
        for (name, which) in order {
            let r = reqs.clone();
            let mut b =
                Button::new(name).on_click(move |_| r.borrow_mut().push(Req::Outcome(which)));
            if which == Outcome::Ok {
                b = b.default_button();
            }
            let id = tree.add_child(footer, b);
            if which == Outcome::Apply {
                apply = Some(id);
            }
        }
        tree.set_focus(Some(search));
        let first = page_paths(settings.defs())
            .into_iter()
            .find(|p| settings.defs().iter().any(|d| d.page == *p))
            .unwrap_or_else(|| KEYMAP_PAGE.to_string());
        let mut expanded = HashSet::new();
        let mut cur = parent_of(&first);
        while let Some(c) = cur {
            expanded.insert(c.to_string());
            cur = parent_of(c);
        }
        self.open = Some(Open {
            win,
            tree_view,
            search,
            split,
            breadcrumb,
            reset,
            scope_switch,
            copy_scope,
            scope_note,
            back,
            forward,
            doc,
            apply: apply.expect("an Apply button"),
            error,
            page: None,
            group: None,
            keymap: None,
            plugins: None,
            components: None,
            color_scheme: None,
            live_templates: None,
            custom: None,
            inspections: None,
            spelling: None,
            reqs,
            draft: Draft(Rc::new(RefCell::new(settings.clone()))),
            original: settings.clone(),
            has_project,
            current: first.clone(),
            shown: None,
            resets: 0,
            expanded,
            query: String::new(),
            scopes: Default::default(),
            history: vec![first],
            at: 0,
            dirty_for: None,
        });
    }

    /// Press OK, Apply or Cancel (tests).
    #[cfg(test)]
    pub(crate) fn press_for_tests(&mut self, outcome: Outcome) {
        if let Some(o) = &mut self.open {
            o.reqs.borrow_mut().push(Req::Outcome(outcome));
        }
    }

    /// The page shown, if open.
    #[cfg(test)]
    pub(crate) fn page(&self) -> Option<String> {
        self.open.as_ref().map(|o| o.current.clone())
    }

    /// The window, if open.
    pub(crate) fn window(&self) -> Option<WinId> {
        self.open.as_ref().map(|o| o.win)
    }

    /// The draft's settings (the Keymap page edits them too).
    pub fn draft(&self) -> Option<Rc<RefCell<Settings>>> {
        self.open.as_ref().map(|o| o.draft.0.clone())
    }

    /// `keys`' global values were applied from outside the window (a
    /// page's button that turns its feature on): the draft has them, and
    /// they're no edit of it. Its page is built again to show them.
    pub(crate) fn applied(&mut self, settings: &Settings, keys: &[&str]) {
        let Some(o) = &mut self.open else { return };
        for key in keys {
            let v = settings.get_in(key, Scope::Global);
            o.draft.0.borrow_mut().set(key, v.clone(), Scope::Global);
            o.original.set(key, v, Scope::Global);
        }
        o.resets += 1;
    }

    /// The scope the shown page's switch chooses (Global where it has
    /// none), for a page the workbench builds (S23: Copyright's).
    pub fn current_scope(&self) -> Scope {
        self.open
            .as_ref()
            .and_then(|o| Self::scope_of(o, &o.current))
            .unwrap_or(Scope::Global)
    }

    /// Show the page at `path` (e.g. `Editor/Font`) if the window is open
    /// and has it; the next poll builds it.
    pub fn select_page(&mut self, _main: &mut WidgetTree, path: &str) {
        if let Some(o) = &mut self.open
            && page_paths(o.draft.0.borrow().defs())
                .iter()
                .any(|p| p == path)
        {
            o.reqs.borrow_mut().push(Req::Select(path.to_string()));
        }
    }

    /// The page's scope: as chosen, else This project where the project
    /// already has values on it.
    fn scope_of(o: &Open, path: &str) -> Option<Scope> {
        let s = o.draft.0.borrow();
        let defs: Vec<&SettingDef> = s.defs().iter().filter(|d| d.page == path).collect();
        if !o.has_project || !defs.iter().any(|d| d.project) {
            return None;
        }
        Some(
            *o.scopes.get(path).unwrap_or(
                if defs
                    .iter()
                    .any(|d| s.get_in(d.key, Scope::Project).is_some())
                {
                    &Scope::Project
                } else {
                    &Scope::Global
                },
            ),
        )
    }

    fn go(o: &mut Open, path: String, record: bool) {
        if path == o.current {
            return;
        }
        // Its groups open.
        let mut cur = parent_of(&path).map(str::to_string);
        while let Some(c) = cur {
            cur = parent_of(&c).map(str::to_string);
            o.expanded.insert(c);
        }
        if record {
            o.history.truncate(o.at + 1);
            o.history.push(path.clone());
            o.at = o.history.len() - 1;
        }
        o.current = path;
    }

    /// Each frame: follow the search, the tree and the header, rebuild
    /// the page when it changes, and report how the window ended (once)
    /// and a request about the Keymap page.
    pub fn poll(&mut self, main: &mut WidgetTree) -> (Option<Outcome>, Option<PageEvent>) {
        let other_pending = self.other_pending;
        let Some(o) = &mut self.open else {
            return (None, None);
        };
        // Closed by its button: Cancel.
        if main.window(o.win).is_none() {
            self.open = None;
            return (Some(Outcome::Cancel), Some(PageEvent::HideKeymap));
        }
        if let Some(w) = main.window(o.win) {
            self.frame = Some(w.frame);
        }
        let Some(tree) = main.window_tree(o.win) else {
            return (None, None);
        };
        if let Some(w) = oxide_ui::kit::widgets::pane_size(tree, o.split) {
            self.sidebar = Some(w);
        }
        let mut outcome = None;
        let paths = page_paths(o.draft.0.borrow().defs());
        // The search.
        let q = tree
            .get_mut_quiet::<SearchField>(o.search)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let searched = q != o.query;
        o.query = q;
        let t = terms(&o.query);
        let rows = {
            let s = o.draft.0.borrow();
            tree_rows(&paths, s.defs(), &o.expanded, &t)
        };
        if searched && let Some(p) = best_page(&rows, &o.query, &o.current) {
            Self::go(o, p, true);
        }
        // What the window's widgets asked.
        let reqs = std::mem::take(&mut *o.reqs.borrow_mut());
        // The keys moved the selection: the tree's scroll view follows
        // (D-1141).
        let stepped = reqs
            .iter()
            .any(|r| matches!(r, Req::Step(_) | Req::Home | Req::End));
        for r in reqs {
            let rows = {
                let s = o.draft.0.borrow();
                tree_rows(&paths, s.defs(), &o.expanded, &t)
            };
            let at = rows.iter().position(|r| r.path == o.current);
            match r {
                Req::Select(p) => Self::go(o, p, true),
                Req::Toggle(p) => {
                    if !o.expanded.remove(&p) {
                        o.expanded.insert(p);
                    }
                }
                Req::Step(d) if !rows.is_empty() => {
                    let i = at.map_or(0, |i| {
                        (i as i32 + d).clamp(0, rows.len() as i32 - 1) as usize
                    });
                    Self::go(o, rows[i].path.clone(), true);
                }
                Req::Home if !rows.is_empty() => Self::go(o, rows[0].path.clone(), true),
                Req::End if !rows.is_empty() => {
                    Self::go(o, rows[rows.len() - 1].path.clone(), true)
                }
                Req::Right => {
                    if let Some(i) = at
                        && rows[i].children
                    {
                        if rows[i].open {
                            if let Some(next) = rows.get(i + 1) {
                                Self::go(o, next.path.clone(), true);
                            }
                        } else {
                            o.expanded.insert(rows[i].path.clone());
                        }
                    }
                }
                Req::Left => {
                    if let Some(i) = at {
                        if rows[i].open && t.is_empty() {
                            o.expanded.remove(&rows[i].path);
                        } else if let Some(p) = parent_of(&rows[i].path) {
                            Self::go(o, p.to_string(), true);
                        }
                    }
                }
                Req::Escape => {
                    // A search is cleared first.
                    if !o.query.is_empty() {
                        if let Some(f) = tree.get_mut::<SearchField>(o.search) {
                            f.set_text("");
                        }
                        o.query.clear();
                    } else {
                        outcome = Some(Outcome::Cancel);
                    }
                }
                Req::Close => outcome = Some(Outcome::Cancel),
                Req::Back if o.at > 0 => {
                    o.at -= 1;
                    let p = o.history[o.at].clone();
                    Self::go(o, p, false);
                }
                Req::Forward if o.at + 1 < o.history.len() => {
                    o.at += 1;
                    let p = o.history[o.at].clone();
                    Self::go(o, p, false);
                }
                Req::Help => {
                    HELP_FOR.with(|h| *h.borrow_mut() = Some(o.current.clone()));
                    ASKED.with(|q| q.borrow_mut().push(SETTINGS_HELP));
                }
                Req::Reset => {
                    let path = o.current.clone();
                    o.draft.0.borrow_mut().reset_page(&o.original, &path);
                    o.resets += 1;
                }
                Req::Scope(s) => {
                    o.scopes.insert(o.current.clone(), s);
                }
                Req::CopyScope => {
                    let from = Self::scope_of(o, &o.current).unwrap_or(Scope::Global);
                    let page = o.current.clone();
                    o.draft.0.borrow_mut().copy_page(&page, from);
                    let to = match from {
                        Scope::Global => Scope::Project,
                        Scope::Project => Scope::Global,
                    };
                    o.scopes.insert(page, to);
                    o.resets += 1;
                }
                // A problem stops Apply and OK (D-647), IntelliJ's.
                Req::Outcome(x @ (Outcome::Apply | Outcome::Ok)) => {
                    let problem = self.validator.as_ref().and_then(|v| v(&o.draft.0.borrow()));
                    match problem {
                        Some((page, msg)) => {
                            if let Some(l) = tree.get_mut::<Label>(o.error) {
                                l.set_text(msg);
                            }
                            tree.set_hidden(o.error, false);
                            if o.current != page {
                                Self::go(o, page, true);
                            }
                        }
                        None => {
                            if !tree.is_hidden(o.error) {
                                tree.set_hidden(o.error, true);
                            }
                            outcome = Some(x);
                        }
                    }
                }
                Req::Outcome(x) => outcome = Some(x),
                _ => {}
            }
        }
        let t = terms(&o.query);
        let rows = {
            let s = o.draft.0.borrow();
            tree_rows(&paths, s.defs(), &o.expanded, &t)
        };
        let scope = Self::scope_of(o, &o.current);
        // The tree, its edited pages blue.
        let version = o.draft.0.borrow().version();
        // A value changed: the page's previews again (S22).
        if o.dirty_for.is_some_and(|v| v != version) {
            PREVIEWS.with(|p| {
                for t in p.borrow().iter() {
                    t.set(version);
                }
            });
        }
        let dirty: Option<HashSet<String>> = (o.dirty_for != Some(version)).then(|| {
            o.dirty_for = Some(version);
            let s = o.draft.0.borrow();
            paths
                .iter()
                .filter(|p| s.page_differs(&o.original, p))
                .cloned()
                .collect()
        });
        // Touched only when something it shows changed: `get_mut`
        // repaints the whole tree and lays the window out again, which on
        // every frame doubled each scroll's frames.
        let selected = rows.iter().position(|r| r.path == o.current);
        let stale = tree
            .get_mut_quiet::<PageTree>(o.tree_view)
            .is_some_and(|v| {
                v.selected != selected
                    || v.rows != rows
                    || dirty.as_ref().is_some_and(|d| *d != v.dirty)
            });
        if stale && let Some(v) = tree.get_mut::<PageTree>(o.tree_view) {
            v.selected = selected;
            v.rows = rows;
            if let Some(d) = dirty {
                v.dirty = d;
            }
        }
        let shown = selected;
        if stepped && let Some(i) = shown {
            let f = tree.frame(o.tree_view);
            let h = tree_row_h();
            tree.reveal_rect(o.tree_view, Rect::new(f.x, f.y + i as f32 * h, 1.0, h));
        }
        // The header.
        let page_edited = o.draft.0.borrow().page_differs(&o.original, &o.current)
            && o.draft
                .0
                .borrow()
                .defs()
                .iter()
                .any(|d| d.page == o.current);
        if tree.is_hidden(o.reset) == page_edited {
            tree.set_hidden(o.reset, !page_edited);
        }
        if tree.is_hidden(o.scope_switch) != scope.is_none() {
            tree.set_hidden(o.scope_switch, scope.is_none());
            tree.set_hidden(o.copy_scope, scope.is_none());
        }
        // Copy to the other scope (S22).
        let copy = match scope {
            Some(Scope::Project) => "Copy to Global",
            _ => "Copy to This project",
        };
        if tree
            .get_mut_quiet::<Link>(o.copy_scope)
            .is_some_and(|l| l.text != copy)
            && let Some(l) = tree.get_mut::<Link>(o.copy_scope)
        {
            l.text = copy.into();
            let f = tree.frame(o.copy_scope);
            tree.invalidate(f);
        }
        if let (Some(s), Some(w)) = (scope, tree.get_mut_quiet::<ScopeSwitch>(o.scope_switch))
            && w.scope != s
            && let Some(w) = tree.get_mut::<ScopeSwitch>(o.scope_switch)
        {
            w.scope = s;
        }
        let note = match scope {
            Some(Scope::Project) => Some(
                "Saved to this project's settings; overrides the global value. Settings a project can't override are under Global.",
            ),
            Some(Scope::Global) => {
                Some("Saved to the global settings: used by projects without their own value.")
            }
            None => None,
        };
        if tree.is_hidden(o.scope_note) != note.is_none() {
            tree.set_hidden(o.scope_note, note.is_none());
        }
        if let Some(n) = note
            && tree
                .get_mut_quiet::<Label>(o.scope_note)
                .is_some_and(|l| l.text() != n)
            && let Some(l) = tree.get_mut::<Label>(o.scope_note)
        {
            l.set_text(n);
        }
        for (b, on) in [(o.back, o.at > 0), (o.forward, o.at + 1 < o.history.len())] {
            if tree
                .get_mut_quiet::<NavButton>(b)
                .is_some_and(|x| x.enabled != on)
                && let Some(x) = tree.get_mut::<NavButton>(b)
            {
                x.enabled = on;
            }
        }
        // Apply while there's something to apply.
        let pending = o.draft.0.borrow().differs(&o.original) || other_pending;
        if tree
            .get_mut_quiet::<Button>(o.apply)
            .is_some_and(|b| b.is_enabled() != pending)
            && let Some(b) = tree.get_mut::<Button>(o.apply)
        {
            b.set_enabled(pending);
        }
        // The page, rebuilt when it changes.
        let mut event = None;
        let page_scope = scope.unwrap_or(Scope::Global);
        let want = (o.current.clone(), page_scope, t.clone(), o.resets);
        if o.shown.as_ref() != Some(&want) {
            o.shown = Some(want);
            if let Some(p) = o.page.take() {
                PREVIEWS.with(|p| p.borrow_mut().clear());
                p.remove(tree);
            }
            if let Some(g) = o.group.take() {
                tree.remove(g);
            }
            if o.keymap.take().is_some() {
                event = Some(PageEvent::HideKeymap);
            }
            if o.plugins.take().is_some() {
                event = Some(PageEvent::HidePlugins);
            }
            if o.components.take().is_some() {
                event = Some(PageEvent::HideComponents);
            }
            if o.color_scheme.take().is_some() {
                event = Some(PageEvent::HideColorScheme);
            }
            if o.live_templates.take().is_some() {
                event = Some(PageEvent::HideLiveTemplates);
            }
            if o.custom.take().is_some() {
                event = Some(PageEvent::HideCustom);
            }
            if o.inspections.take().is_some() {
                event = Some(PageEvent::HideInspections);
            }
            if o.spelling.take().is_some() {
                event = Some(PageEvent::HideSpelling);
            }
            for c in tree.children(o.doc).to_vec() {
                tree.remove(c);
            }
            if let Some(b) = tree.get_mut::<Breadcrumb>(o.breadcrumb) {
                b.path = o.current.clone();
            }
            let path = o.current.clone();
            let own: Vec<SettingDef> = o
                .draft
                .0
                .borrow()
                .defs()
                .iter()
                .filter(|d| d.page == path)
                .cloned()
                .collect();
            if CUSTOM_PAGES.contains(&path.as_str()) {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                        },
                        ..Default::default()
                    }),
                );
                o.custom = Some((path.clone(), parent));
                event = Some(PageEvent::ShowCustom(path.clone(), parent));
            } else if path == SPELLING_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                        },
                        ..Default::default()
                    }),
                );
                o.spelling = Some(parent);
                event = Some(PageEvent::ShowSpelling(parent));
            } else if path == INSPECTIONS_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                        },
                        ..Default::default()
                    }),
                );
                o.inspections = Some(parent);
                event = Some(PageEvent::ShowInspections(parent));
            } else if path == LIVE_TEMPLATES_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                        },
                        ..Default::default()
                    }),
                );
                o.live_templates = Some(parent);
                event = Some(PageEvent::ShowLiveTemplates(parent));
            } else if path == COLOR_SCHEME_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(10.0),
                        },
                        ..Default::default()
                    }),
                );
                o.color_scheme = Some(parent);
                event = Some(PageEvent::ShowColorScheme(parent));
            } else if path == COMPONENTS_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                o.components = Some(parent);
                event = Some(PageEvent::ShowComponents(parent));
            } else if path == PLUGINS_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                o.plugins = Some(parent);
                event = Some(PageEvent::ShowPlugins(parent));
            } else if path == KEYMAP_PAGE {
                let parent = tree.add_child(
                    o.doc,
                    panel(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                o.keymap = Some(parent);
                event = Some(PageEvent::ShowKeymap(parent));
            } else if own.is_empty() {
                // A group: its description and links.
                let under = format!("{path}/");
                let links = paths
                    .iter()
                    .filter(|p| {
                        p.strip_prefix(&under)
                            .is_some_and(|rest| !rest.contains('/'))
                    })
                    .map(|p| (p.rsplit('/').next().unwrap_or("").to_string(), p.clone()))
                    .collect();
                o.group = Some(tree.add_child(
                    o.doc,
                    GroupPage {
                        description: group_description(&path).into(),
                        links,
                        hover: None,
                        reqs: o.reqs.clone(),
                        rects: Vec::new(),
                        width: 0.0,
                    },
                ));
            } else {
                // In This project, only what a project can override.
                let mut secs = {
                    let s = o.draft.0.borrow();
                    sections(s.defs(), &path)
                };
                if page_scope == Scope::Project {
                    for (_, v) in &mut secs {
                        v.retain(|d| d.project);
                    }
                    secs.retain(|(_, v)| !v.is_empty());
                }
                PREVIEWS.with(|p| p.borrow_mut().clear());
                o.page = Some(view::host(
                    tree,
                    o.doc,
                    Page {
                        draft: o.draft.clone(),
                        sections: secs,
                        scope: page_scope,
                        terms: t,
                    },
                ));
            }
            let f = tree.frame(o.doc);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        // Applied: what Cancel and Reset go back to.
        if matches!(outcome, Some(Outcome::Apply)) {
            o.original = o.draft.0.borrow().clone();
            o.dirty_for = None;
        }
        (outcome, event)
    }

    /// The window's tree (the Keymap page builds and syncs in it).
    pub fn tree<'a>(&self, main: &'a mut WidgetTree) -> Option<&'a mut WidgetTree> {
        let win = self.open.as_ref()?.win;
        main.window_tree(win)
    }

    pub fn close(&mut self, main: &mut WidgetTree) {
        if let Some(o) = self.open.take() {
            if let Some(w) = main.window(o.win) {
                self.frame = Some(w.frame);
            }
            if let Some(t) = main.window_tree(o.win)
                && let Some(p) = o.page
            {
                PREVIEWS.with(|p| p.borrow_mut().clear());
                p.remove(t);
            }
            main.close_window(o.win);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Vec<SettingDef> {
        let mut d = crate::settings::platform();
        d.push(SettingDef::text(
            "lang.server.path",
            "Language server executable",
            "Languages & Frameworks/Lang",
            "server",
        ));
        d.push(SettingDef::bool(
            "tool.check_on_save",
            "Check on save",
            "Languages & Frameworks/Lang/Tool",
            true,
        ));
        d
    }

    fn shape(rows: &[TreeRow]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                format!(
                    "{}{}{}",
                    "  ".repeat(r.depth),
                    if r.children {
                        if r.open { "v " } else { "> " }
                    } else {
                        ""
                    },
                    r.label
                )
            })
            .collect()
    }

    /// Every page is in the tree once, with every group open (D-738:
    /// pages listed by hand and as custom pages came twice).
    #[test]
    fn the_tree_has_each_page_once() {
        let d = defs();
        let paths = page_paths(&d);
        let mut seen = HashSet::new();
        for p in &paths {
            assert!(seen.insert(p.clone()), "{p} twice");
        }
        let all: HashSet<String> = paths.iter().cloned().collect();
        let rows = tree_rows(&paths, &d, &all, &[]);
        assert_eq!(rows.len(), paths.len());
        assert_eq!(
            rows.iter().filter(|r| r.label == "Scopes").count(),
            1,
            "Scopes once"
        );
        assert_eq!(rows.iter().filter(|r| r.label == "File Colors").count(), 1);
    }

    /// OpenIDEA's tree: the groups in order (the Keymap among them),
    /// closed until opened, chevrons on groups; a search keeps what it
    /// finds and their groups, open, lit.
    #[test]
    fn the_tree_in_openideas_order() {
        let d = defs();
        let paths = page_paths(&d);
        let rows = tree_rows(&paths, &d, &HashSet::new(), &[]);
        assert_eq!(
            shape(&rows),
            [
                "> Appearance & Behavior",
                "Keymap",
                "> Editor",
                "Plugins",
                "Components",
                "> Version Control",
                "> Build, Execution, Deployment",
                "> Languages & Frameworks",
                "> Tools",
                "Advanced Settings"
            ]
        );
        let open: HashSet<String> = ["Languages & Frameworks", "Languages & Frameworks/Lang"]
            .map(String::from)
            .into();
        let rows = tree_rows(&paths, &d, &open, &[]);
        assert_eq!(
            &shape(&rows)[7..],
            [
                "v Languages & Frameworks",
                "  v Lang",
                "    Tool",
                // The platform's own (S25).
                "  Language Servers",
                "> Tools",
                "Advanced Settings"
            ]
        );
        let t = terms("minimap");
        let rows = tree_rows(&paths, &d, &HashSet::new(), &t);
        // General has pages under it (S25: Postfix Completion).
        assert_eq!(shape(&rows), ["v Editor", "  v General"]);
        // Every word must be found; the label's matches lit.
        let t = terms("edit font");
        let rows = tree_rows(&paths, &d, &HashSet::new(), &t);
        // The Terminal's page has a font and mentions the editor (D-453);
        // General changes the editor's font size by gestures (D-589);
        // Appearance has the UI font (D-591); Previews their font size,
        // beside or below the editor (S25).
        assert_eq!(
            shape(&rows),
            [
                "v Appearance & Behavior",
                "  Appearance",
                "v Editor",
                "  Font",
                "  v General",
                "  Previews",
                "v Tools",
                "  Terminal"
            ]
        );
        assert_eq!(rows[2].lit.first(), Some(&(0..4)));
        assert_eq!(rows[3].lit.first(), Some(&(0..4)));
        // A new search picks a page titled as it, else starting with it.
        // Found under a group: the page, not the group.
        let rows = tree_rows(&paths, &d, &HashSet::new(), &terms("sticky"));
        assert_eq!(
            best_page(&rows, "sticky", "Keymap").as_deref(),
            Some("Editor/General")
        );
        let rows = tree_rows(&paths, &d, &HashSet::new(), &terms("git"));
        assert_eq!(
            best_page(&rows, "git", "Keymap").as_deref(),
            Some("Version Control/Git")
        );
        assert_eq!(
            best_page(
                &tree_rows(&paths, &d, &HashSet::new(), &terms("font")),
                "font",
                "x"
            )
            .as_deref(),
            Some("Editor/Font")
        );
    }

    #[test]
    fn sections_and_groups() {
        let d = defs();
        let s = sections(&d, "Editor/General");
        let names: Vec<&str> = s.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            [
                "Appearance",
                "Sticky Lines",
                "Breadcrumbs",
                "Documentation",
                "Parameter Info",
                "Code Completion",
                "Editor Tabs",
                "Intentions",
                "File Structure",
                "Mouse Control",
                "Auto Import",
                "Highlight on Caret Movement",
                "Virtual Space",
                "On Save",
                "Soft Wraps"
            ]
        );
        assert!(!group_description("Editor").is_empty());
        assert!(label_width(&s[1].1) > 60.0);
    }

    /// The window: titled, Escape clearing a search first then
    /// cancelling, ⌘W cancelling, the scope switch on a page a project
    /// can override, Apply only with edits, Reset putting a page back.
    /// Read-only lines and buttons on a page (D-754): the line's text
    /// worked out as the page shows, the button titled as its setting.
    #[test]
    fn info_lines_and_buttons() {
        let mut main = WidgetTree::new();
        let root = main.add(Panel::new(Style::default()));
        main.set_root(root);
        let mut d = defs();
        d.push(SettingDef::info(
            "lang.version",
            "Version",
            "Languages & Frameworks/Lang",
            |_| "lang 1.2.3".into(),
        ));
        d.push(SettingDef::button(
            "lang.install",
            "Install Lang",
            "Languages & Frameworks/Lang",
            Action::new("lang.install"),
        ));
        let settings = Settings::new(d);
        let mut dlg = SettingsDialog::default();
        dlg.show(&mut main, &settings, true);
        let win = dlg.window().unwrap();
        dlg.select_page(&mut main, "Languages & Frameworks/Lang");
        dlg.poll(&mut main);
        view::flush(main.window_tree(win).unwrap());
        let t = main.window_tree(win).unwrap();
        let mut texts = Vec::new();
        let mut stack: Vec<WidgetId> = t.root().into_iter().collect();
        while let Some(id) = stack.pop() {
            if let Some(l) = t.get_mut_quiet::<Label>(id) {
                texts.push(l.text().to_string());
            }
            if let Some(b) = t.get_mut_quiet::<Button>(id) {
                texts.push(b.title().to_string());
            }
            stack.extend(t.children(id).iter().copied());
        }
        assert!(texts.iter().any(|t| t == "lang 1.2.3"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Version:"));
        assert!(texts.iter().any(|t| t == "Install Lang"));
        // Neither is stored.
        let draft = dlg.draft().unwrap();
        assert_eq!(draft.borrow().get_in("lang.version", Scope::Global), None);
        dlg.close(&mut main);
    }

    /// Values a page's button applied itself (D-1797410429): in the draft, not
    /// an edit of it; what else was edited still is.
    #[test]
    fn values_applied_from_outside_are_no_edit() {
        let mut main = WidgetTree::new();
        let root = main.add(Panel::new(Style::default()));
        main.set_root(root);
        let mut settings = Settings::new(defs());
        let mut dlg = SettingsDialog::default();
        dlg.show(&mut main, &settings, true);
        let path = "lang.server.path";
        settings.set(path, Some("/bin/lang".into()), Scope::Global);
        dlg.applied(&settings, &[path]);
        let o = dlg.open.as_ref().unwrap();
        assert_eq!(o.draft.0.borrow().text(path), "/bin/lang");
        assert!(!o.draft.0.borrow().differs(&o.original), "no edit");
        o.draft
            .0
            .borrow_mut()
            .set("editor.indent.size", Some(7.into()), Scope::Global);
        dlg.applied(&settings, &[path]);
        let o = dlg.open.as_ref().unwrap();
        assert!(o.draft.0.borrow().differs(&o.original), "the other edit");
        dlg.close(&mut main);
    }

    #[test]
    fn the_window_keys_scope_and_apply() {
        let mut main = WidgetTree::new();
        let root = main.add(Panel::new(Style::default()));
        main.set_root(root);
        let settings = Settings::new(defs());
        let mut dlg = SettingsDialog::default();
        dlg.show(&mut main, &settings, true);
        let win = dlg.window().unwrap();
        assert!(matches!(
            main.window(win).unwrap().spec.style,
            WindowStyle::Titled {
                maximizable: false,
                ..
            }
        ));
        dlg.poll(&mut main);
        let o = dlg.open.as_ref().unwrap();
        assert_eq!(o.current, "Appearance & Behavior/Appearance");
        let (apply, scope_switch) = (o.apply, o.scope_switch);
        let t = main.window_tree(win).unwrap();
        assert!(!t.get_mut_quiet::<Button>(apply).unwrap().is_enabled());
        assert!(t.is_hidden(scope_switch), "nothing per-project here");
        // Git: per-project settings, so the switch; This project shows
        // only those.
        dlg.select_page(&mut main, "Version Control/Git");
        dlg.poll(&mut main);
        let t = main.window_tree(win).unwrap();
        assert!(!t.is_hidden(scope_switch));
        dlg.open
            .as_ref()
            .unwrap()
            .reqs
            .borrow_mut()
            .push(Req::Scope(Scope::Project));
        dlg.poll(&mut main);
        let o = dlg.open.as_ref().unwrap();
        let page = o.page.as_ref().unwrap();
        let _ = page;
        // An edit: Apply on, the page blue in the tree, Reset shown.
        o.draft.0.borrow_mut().set(
            "git.fetch_on_start",
            Some(Value::Bool(true)),
            Scope::Project,
        );
        dlg.poll(&mut main);
        let o = dlg.open.as_ref().unwrap();
        let (reset, tree_view) = (o.reset, o.tree_view);
        let t = main.window_tree(win).unwrap();
        assert!(t.get_mut_quiet::<Button>(apply).unwrap().is_enabled());
        assert!(!t.is_hidden(reset));
        assert!(
            t.get_mut_quiet::<PageTree>(tree_view)
                .unwrap()
                .dirty
                .contains("Version Control/Git")
        );
        // Reset puts it back.
        dlg.open
            .as_ref()
            .unwrap()
            .reqs
            .borrow_mut()
            .push(Req::Reset);
        dlg.poll(&mut main);
        assert!(!dlg.draft().unwrap().borrow().differs(&settings));
        // A search, then Escape clears it; Escape again cancels.
        let search = dlg.open.as_ref().unwrap().search;
        main.window_tree(win)
            .unwrap()
            .get_mut::<SearchField>(search)
            .unwrap()
            .set_text("font");
        dlg.poll(&mut main);
        assert_eq!(dlg.open.as_ref().unwrap().current, "Editor/Font");
        main.window_tree(win)
            .unwrap()
            .perform_action(&actions::CANCEL);
        assert_eq!(dlg.poll(&mut main).0, None);
        assert_eq!(dlg.open.as_ref().unwrap().query, "");
        // ⌘W: cancels (never an editor tab behind).
        main.window_tree(win)
            .unwrap()
            .perform_action(&Action::new("editor.closeTab"));
        assert_eq!(dlg.poll(&mut main).0, Some(Outcome::Cancel));
        dlg.close(&mut main);
        assert!(main.window(win).is_none());
        // Closed by its button: Cancel.
        dlg.show(&mut main, &settings, true);
        let win = dlg.window().unwrap();
        main.close_window(win);
        assert_eq!(dlg.poll(&mut main).0, Some(Outcome::Cancel));
    }

    /// A help line is shaped once and wraps as shaping it afresh would,
    /// at each width and back (a window being resized lays it out every
    /// frame).
    #[test]
    fn help_wraps_as_shaped_afresh() {
        let mut text = oxide_render::TextSystem::new();
        let words = "Where the breadcrumbs show: in the status bar or under the title bar. View ▸ Navigation Bar too; ⌥Home jumps to it.";
        let mut h = Help::new(words.into());
        for w in [520.0, 200.0, 90.0, 520.0] {
            let got = h.shaped(&mut text, 2.0, w).clone();
            let fresh = text.shape_block(
                words,
                &[] as &[(Range<usize>, SpanStyle)],
                SUBTLE.get(),
                &ui_style(12.0),
                2.0,
                w,
            );
            assert_eq!(
                (got.width, got.height),
                (fresh.width, fresh.height),
                "at {w}"
            );
        }
        assert!(h.shaped(&mut text, 2.0, 90.0).height > h.shaped(&mut text, 2.0, 520.0).height);
    }

    /// The window's per-frame sync touches nothing when nothing changed
    /// (it ran on every frame and repainted the whole tree, so each scroll
    /// drew the window twice), and a scroll then repaints only strips.
    #[test]
    fn an_idle_poll_leaves_the_window_clean() {
        use oxide_ui::kit::widgets::ScrollView;
        let mut main = WidgetTree::new();
        let root = main.add(Panel::new(Style::default()));
        main.set_root(root);
        let mut d = defs();
        for i in 0..60 {
            let key: &'static str = Box::leak(format!("long.k{i}").into_boxed_str());
            let title: &'static str = Box::leak(format!("Setting number {i}").into_boxed_str());
            d.push(SettingDef::text(key, title, "Tools/Long", "value"));
        }
        let settings = Settings::new(d);
        let mut dlg = SettingsDialog::default();
        dlg.show(&mut main, &settings, true);
        let win = dlg.window().unwrap();
        dlg.select_page(&mut main, "Tools/Long");
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        let frame = |dlg: &mut SettingsDialog,
                     main: &mut WidgetTree,
                     text: &mut oxide_render::TextSystem| {
            dlg.poll(main);
            let t = main.window_tree(win).unwrap();
            view::flush(t);
            t.layout((980.0, 720.0), 1.0, text);
        };
        for _ in 0..3 {
            frame(&mut dlg, &mut main, &mut text);
            main.window_tree(win).unwrap().paint(&mut scene, &mut text);
        }
        for _ in 0..3 {
            dlg.poll(&mut main);
            assert!(!main.window_tree(win).unwrap().has_damage());
        }
        // A scroll of the page: a blit and a strip, the sidebar untouched.
        let t = main.window_tree(win).unwrap();
        let mut sv = dlg.open.as_ref().unwrap().doc;
        while t.get_mut_quiet::<ScrollView>(sv).is_none() {
            sv = t.parent(sv).expect("the page's scroll view");
        }
        let view = t.frame(sv);
        ScrollView::scroll_to_y(t, sv, 3.0);
        frame(&mut dlg, &mut main, &mut text);
        scene.clear(1.0);
        let rects = main
            .window_tree(win)
            .unwrap()
            .paint(&mut scene, &mut text)
            .expect("a partial repaint");
        let area: f32 = rects.iter().map(|r| r.w * r.h).sum();
        assert!(
            area < view.w * view.h / 10.0,
            "repainted {area} px² of {}: {rects:?}",
            view.w * view.h
        );
    }

    /// The Trusted Locations page (D-782): found by the search, its list
    /// showing the old text's folders, and +, − and edits reaching the
    /// draft as an array.
    #[test]
    fn trusted_locations_are_a_list() {
        use oxide_ui::kit::widgets::ListEditor;
        let mut main = WidgetTree::new();
        let root = main.add(Panel::new(Style::default()));
        main.set_root(root);
        let mut settings = Settings::new(defs());
        // As written before D-782.
        assert!(settings.set(
            crate::trust::LOCATIONS,
            Some(Value::from("~/dev; /opt/x")),
            Scope::Global,
        ));
        assert_eq!(
            settings.get(crate::trust::LOCATIONS),
            serde_json::json!(["~/dev", "/opt/x"])
        );
        let mut dlg = SettingsDialog::default();
        dlg.show(&mut main, &settings, true);
        let win = dlg.window().unwrap();
        dlg.poll(&mut main);
        let search = dlg.open.as_ref().unwrap().search;
        main.window_tree(win)
            .unwrap()
            .get_mut::<SearchField>(search)
            .unwrap()
            .set_text("trusted locations");
        dlg.poll(&mut main);
        assert_eq!(
            dlg.open.as_ref().unwrap().current,
            "Build, Execution, Deployment/Trusted Locations"
        );
        let t = main.window_tree(win).unwrap();
        view::flush(t);
        let mut text_system = oxide_render::TextSystem::new();
        t.layout((980.0, 720.0), 1.0, &mut text_system);
        let mut stack: Vec<WidgetId> = t.root().into_iter().collect();
        let mut found = None;
        while let Some(id) = stack.pop() {
            if t.get_mut_quiet::<ListEditor>(id).is_some() {
                found = Some(id);
            }
            stack.extend(t.children(id).iter().copied());
        }
        let list = found.expect("the list");
        assert_eq!(
            t.get_mut_quiet::<ListEditor>(list).unwrap().items(),
            ["~/dev", "/opt/x"]
        );
        assert!(t.frame(list).h > 100.0, "laid out: {:?}", t.frame(list));
        let draft = || {
            dlg.draft()
                .unwrap()
                .borrow()
                .get_in(crate::trust::LOCATIONS, Scope::Global)
        };
        // +: the folder panel's answer, added as `~/…`.
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
        t.set_focus(Some(list));
        oxide_ui::kit::answer_next_folder_choice(Some(home.join("work")));
        t.perform_action(&actions::GENERATE);
        t.update(0.0);
        view::flush(t);
        assert_eq!(
            draft(),
            Some(serde_json::json!(["~/dev", "/opt/x", "~/work"]))
        );
        // −: the selected row (the one just added), then the first.
        t.perform_action(&actions::DELETE_BACKWARD);
        t.perform_action(&actions::MOVE_TO_BEGINNING_OF_DOCUMENT);
        t.perform_action(&actions::DELETE_BACKWARD);
        view::flush(t);
        assert_eq!(draft(), Some(serde_json::json!(["/opt/x"])));
        // Edited in place.
        t.perform_action(&actions::INSERT_NEWLINE);
        t.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "~/src".into(),
        )));
        t.perform_action(&actions::INSERT_NEWLINE);
        t.update(0.0);
        view::flush(t);
        assert_eq!(draft(), Some(serde_json::json!(["~/src"])));
        // All gone: back to the default (nothing stored).
        t.perform_action(&actions::DELETE_BACKWARD);
        view::flush(t);
        assert_eq!(draft(), None);
        dlg.close(&mut main);
    }
}
