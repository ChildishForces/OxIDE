//! Settings ▸ Editor ▸ Inspections (D-710), IntelliJ's page:
//!
//! - **Profile:** Project Default (stored in the project,
//!   `.oxide/inspections.toml`) or one of the IDE's (Default, and any
//!   made); **Duplicate**, **Delete**, its **Name**, **Export…** and
//!   **Import…** (a profile's TOML), **Restore Defaults**.
//! - **The inspections:** every one the languages, profiles and the
//!   platform declare, by group (Rust ▸ Clippy ▸ Style…), each with a
//!   checkbox; a group's turns them all on or off. Search by name, group
//!   or id. Clicking a group opens or closes it.
//! - **The selected one:** its description, its **Severity** (IntelliJ's
//!   and the user's) and whether Code Cleanup fixes it; and, as IntelliJ's,
//!   its settings in **scopes** (D-724): each scope added on or off at a
//!   severity, in order (the first holding a file decides, moved with ↑
//!   and ↓), the inspection's own setting then "everywhere else".
//! - **Edit Severities…:** the user's severities, each with a name, a
//!   colour, an effect and a scrollbar mark.
//!
//! Changes go to the Settings window's draft, applied with Apply or OK.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect as TRect,
    Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, Label, ListView, Panel, PopUpButton, Prose, ScrollView, StyledRow, TextField, Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::inspections::{
    CustomSeverity, DEFAULT, Effect, InspectionDef, Level, PROJECT_DEFAULT, Profile, ScopedEntry,
    Store,
};
use crate::settings::Settings;

thread_local! {
    /// The inspection to select when the page next shows (⌥⏎'s Edit
    /// inspection profile setting).
    static SELECT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Select `id` when the page next shows.
pub fn select_next(id: Option<&str>) {
    SELECT.with(|s| *s.borrow_mut() = id.map(str::to_string));
}

fn take_selection() -> Option<String> {
    SELECT.with(|s| s.borrow_mut().take())
}

const BODY_H: f32 = 430.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Profile(usize),
    Duplicate,
    Delete,
    Name(String),
    Export,
    Import,
    Restore,
    Filter(String),
    Select(usize),
    Check(usize),
    Level(usize),
    Severities,
    AddSeverity,
    RemoveSeverity(usize),
    SevName(usize, String),
    SevColor(usize, String),
    SevEffect(usize, usize),
    SevStripe(usize, bool),
    /// The selected inspection's settings in scopes (D-724): add one for
    /// the scope at this index of the choices, on or off, its level, up,
    /// down, remove.
    AddScope(usize),
    ScopeOn(usize, bool),
    ScopeLevel(usize, usize),
    ScopeUp(usize),
    ScopeDown(usize),
    RemoveScope(usize),
}

/// A row of the list: a group (its path) or an inspection (its index in
/// the catalogue).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(Vec<String>),
    Item(usize),
}

#[derive(Default)]
struct Shown {
    store: Store,
    defs: Vec<InspectionDef>,
    rows: Vec<Row>,
    /// Every scope's name (predefined, then the project's).
    scopes: Vec<String>,
}

impl Shown {
    fn enabled(&self, d: &InspectionDef) -> bool {
        self.store
            .profile()
            .entries
            .get(&d.id)
            .and_then(|e| e.enabled)
            .unwrap_or(d.enabled)
    }

    fn level(&self, d: &InspectionDef) -> Level {
        self.store
            .profile()
            .entries
            .get(&d.id)
            .and_then(|e| e.level.clone())
            .unwrap_or_else(|| d.level.clone())
    }

    fn under(&self, path: &[String]) -> impl Iterator<Item = &InspectionDef> {
        self.defs.iter().filter(move |d| d.group.starts_with(path))
    }
}

pub struct InspectionsPage {
    draft: Rc<RefCell<Settings>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    filter: String,
    expanded: HashSet<Vec<String>>,
    selected: Option<usize>,
    list: WidgetId,
    pane: WidgetId,
    profiles: WidgetId,
    name: WidgetId,
    delete: WidgetId,
    severities: Option<WidgetId>,
    severities_box: WidgetId,
    /// A file chosen for Export or Import.
    chosen: Rc<RefCell<Option<(bool, PathBuf)>>>,
    /// What the last Import or Export said.
    pub note: Option<String>,
}

fn row_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

/// The profile list's labels: where each is stored.
fn profile_labels(store: &Store) -> Vec<String> {
    store
        .names()
        .into_iter()
        .map(|n| {
            if n == PROJECT_DEFAULT {
                format!("{n} (Project)")
            } else {
                format!("{n} (IDE)")
            }
        })
        .collect()
}

impl InspectionsPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Rc<RefCell<Settings>>,
        catalogue: Vec<InspectionDef>,
        scopes: Vec<String>,
    ) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        let store = Store::from_settings(&draft.borrow());
        let current = store
            .names()
            .iter()
            .position(|n| *n == store.current)
            .unwrap_or(0);
        // The profile and what's done to it.
        let top = tree.add_child(parent, Panel::new(row_style(8.0)));
        tree.add_child(top, Label::new("Profile:"));
        let p = push(&reqs);
        let profiles = tree.add_child(
            top,
            PopUpButton::new(profile_labels(&store), current)
                .on_change(move |_, i| p(Req::Profile(i))),
        );
        let mut buttons = Vec::new();
        for (title, req) in [
            ("Duplicate", Req::Duplicate),
            ("Delete", Req::Delete),
            ("Export…", Req::Export),
            ("Import…", Req::Import),
            ("Restore Defaults", Req::Restore),
        ] {
            let p = push(&reqs);
            buttons.push(tree.add_child(top, Button::new(title).on_click(move |_| p(req.clone()))));
        }
        let name_row = tree.add_child(parent, Panel::new(row_style(8.0)));
        tree.add_child(name_row, Label::new("Name:"));
        let p = push(&reqs);
        let name = tree.add_child(
            name_row,
            field("Profile name", &store.current)
                .on_change(move |_, t| p(Req::Name(t.to_string()))),
        );
        let p = push(&reqs);
        tree.add_child(
            name_row,
            Button::new("Edit Severities…").on_click(move |_| p(Req::Severities)),
        );
        let p = push(&reqs);
        tree.add_child(
            parent,
            TextField::new("Search inspections")
                .on_change(move |_, t| p(Req::Filter(t.to_string()))),
        );
        let body = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(BODY_H),
                },
                flex_shrink: 0.0,
                gap: Size {
                    width: LengthPercentage::length(12.0),
                    height: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        let list_box = tree.add_child(
            body,
            Panel::new(Style {
                size: Size {
                    width: Dimension::length(330.0),
                    height: Dimension::auto(),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let shown: Rc<RefCell<Shown>> = Rc::new(RefCell::new(Shown {
            store,
            defs: catalogue,
            rows: Vec::new(),
            scopes,
        }));
        let s = shown.clone();
        let p = push(&reqs);
        let list = tree.add_child(
            list_box,
            ListView::styled(0, move |i| row_view(&s.borrow(), i))
                .labeled("Inspections")
                .on_select(move |_, i| p(Req::Select(i)))
                .on_check({
                    let p = push(&reqs);
                    move |_, i| p(Req::Check(i))
                }),
        );
        let pane_box = tree.add_child(
            body,
            Panel::new(Style {
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..column(0.0)
            }),
        );
        let scroll = tree.add_child(pane_box, ScrollView::new());
        let pane = tree.add_child(
            scroll,
            Panel::new(Style {
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                padding: TRect {
                    left: LengthPercentage::length(0.0),
                    right: LengthPercentage::length(14.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(8.0),
                },
                ..column(8.0)
            }),
        );
        let severities_box = tree.add_child(parent, Panel::new(column(6.0)));
        let mut page = Self {
            draft,
            reqs,
            shown,
            filter: String::new(),
            expanded: HashSet::new(),
            selected: None,
            list,
            pane,
            profiles,
            name,
            delete: buttons[1],
            severities: None,
            severities_box,
            chosen: Rc::default(),
            note: None,
        };
        if let Some(id) = take_selection() {
            page.reveal(&id);
        }
        page.refresh(tree);
        page
    }

    /// Open the groups down to an inspection, and select it.
    fn reveal(&mut self, id: &str) {
        let s = self.shown.borrow();
        let Some(i) = s.defs.iter().position(|d| d.id == id) else {
            return;
        };
        let group = s.defs[i].group.clone();
        drop(s);
        for n in 1..=group.len() {
            self.expanded.insert(group[..n].to_vec());
        }
        self.selected = Some(i);
    }

    fn rows(&self) -> Vec<Row> {
        let s = self.shown.borrow();
        let terms: Vec<String> = self
            .filter
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let found = |d: &InspectionDef| {
            let text = format!("{} {} {}", d.title, d.id, d.group.join(" ")).to_lowercase();
            terms.iter().all(|t| text.contains(t.as_str()))
        };
        let searching = !terms.is_empty();
        let mut out = Vec::new();
        let mut seen: HashSet<Vec<String>> = HashSet::new();
        for (i, d) in s.defs.iter().enumerate() {
            if searching && !found(d) {
                continue;
            }
            // Its groups, each once, the first time one of theirs shows.
            let mut open = true;
            for n in 1..=d.group.len() {
                let path = d.group[..n].to_vec();
                if !open {
                    break;
                }
                if seen.insert(path.clone()) {
                    out.push(Row::Group(path.clone()));
                }
                open = searching || self.expanded.contains(&path);
            }
            if open {
                out.push(Row::Item(i));
            }
        }
        out
    }

    fn refresh(&mut self, tree: &mut WidgetTree) {
        let rows = self.rows();
        let n = rows.len();
        let sel = self
            .selected
            .and_then(|i| rows.iter().position(|r| *r == Row::Item(i)));
        self.shown.borrow_mut().rows = rows;
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.set_rows(n);
            l.selected = sel;
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        self.build_pane(tree);
    }

    /// The draft gets the profiles as they are now.
    fn save(&self) {
        let s = self.shown.borrow();
        s.store.write(&mut self.draft.borrow_mut());
    }

    fn build_pane(&mut self, tree: &mut WidgetTree) {
        for c in tree.children(self.pane).to_vec() {
            tree.remove(c);
        }
        let s = self.shown.borrow();
        let Some(d) = self.selected.and_then(|i| s.defs.get(i)) else {
            tree.add_child(
                self.pane,
                Label::new("Select an inspection to see its description and severity.")
                    .color(theme::UI_TEXT_MUTED),
            );
            return;
        };
        tree.add_child(self.pane, Label::new(d.title.clone()).bold());
        tree.add_child(
            self.pane,
            Label::new(d.group.join(" ▸ ")).color(theme::UI_TEXT_MUTED),
        );
        let scoped = s.store.profile().scoped(&d.id).to_vec();
        let levels = s.store.levels();
        let titles: Vec<String> = levels.iter().map(|l| l.title().to_string()).collect();
        // Its settings in scopes, in order (D-724).
        if !scoped.is_empty() {
            tree.add_child(
                self.pane,
                Label::new("In scopes (the first holding a file decides):")
                    .color(theme::UI_TEXT_MUTED),
            );
        }
        let n = scoped.len();
        for (i, sc) in scoped.iter().enumerate() {
            let row = tree.add_child(self.pane, Panel::new(row_style(6.0)));
            let r = self.reqs.clone();
            tree.add_child(
                row,
                Toggle::new(&sc.scope, sc.enabled)
                    .on_change(move |_, on| r.borrow_mut().push(Req::ScopeOn(i, on))),
            );
            let r = self.reqs.clone();
            let at = levels.iter().position(|l| *l == sc.level).unwrap_or(0);
            tree.add_child(
                row,
                PopUpButton::new(titles.clone(), at)
                    .on_change(move |_, k| r.borrow_mut().push(Req::ScopeLevel(i, k))),
            );
            for (title, req, on) in [
                ("↑", Req::ScopeUp(i), i > 0),
                ("↓", Req::ScopeDown(i), i + 1 < n),
                ("Remove", Req::RemoveScope(i), true),
            ] {
                let r = self.reqs.clone();
                let b = tree.add_child(
                    row,
                    Button::new(title).on_click(move |_| r.borrow_mut().push(req.clone())),
                );
                if let Some(b) = tree.get_mut::<Button>(b) {
                    b.set_enabled(on);
                }
            }
        }
        let row = tree.add_child(self.pane, Panel::new(row_style(8.0)));
        tree.add_child(
            row,
            Label::new(if scoped.is_empty() {
                "Severity:"
            } else {
                "Everywhere else:"
            }),
        );
        let at = levels.iter().position(|l| *l == s.level(d)).unwrap_or(0);
        let r = self.reqs.clone();
        tree.add_child(
            row,
            PopUpButton::new(titles.clone(), at)
                .on_change(move |_, i| r.borrow_mut().push(Req::Level(i))),
        );
        // A scope to add: those it has no setting for yet.
        let free: Vec<String> = s
            .scopes
            .iter()
            .filter(|n| !scoped.iter().any(|x| &x.scope == *n))
            .cloned()
            .collect();
        if !free.is_empty() {
            let row = tree.add_child(self.pane, Panel::new(row_style(8.0)));
            let r = self.reqs.clone();
            let mut options = vec!["Add scope…".to_string()];
            options.extend(free.iter().cloned());
            tree.add_child(
                row,
                PopUpButton::new(options, 0).on_change(move |_, k| {
                    if k > 0 {
                        r.borrow_mut().push(Req::AddScope(k - 1));
                    }
                }),
            );
        }
        if d.as_reported
            && s.store
                .profile()
                .entries
                .get(&d.id)
                .and_then(|e| e.level.as_ref())
                .is_none()
        {
            tree.add_child(
                self.pane,
                Label::new("Shown as its tool reports it until a severity is chosen here.")
                    .color(theme::UI_TEXT_MUTED),
            );
        }
        if d.cleanup {
            tree.add_child(
                self.pane,
                Label::new("Code Cleanup applies its fixes.").color(theme::UI_TEXT_MUTED),
            );
        }
        let mut text = d.description.clone();
        if text.is_empty() {
            text = d.title.clone();
        }
        text.push_str(&format!("\n\nInspection id: `{}`", d.id));
        tree.add_child(self.pane, Prose::new(&text).max_width(420.0));
    }

    fn build_severities(&mut self, tree: &mut WidgetTree) {
        for c in tree.children(self.severities_box).to_vec() {
            tree.remove(c);
        }
        let Some(_) = self.severities else {
            return;
        };
        tree.add_child(self.severities_box, Label::new("Your severities").bold());
        let list = self.shown.borrow().store.severities.clone();
        for (i, c) in list.iter().enumerate() {
            let row = tree.add_child(self.severities_box, Panel::new(row_style(8.0)));
            let r = self.reqs.clone();
            tree.add_child(
                row,
                field("Name", &c.name)
                    .on_change(move |_, t| r.borrow_mut().push(Req::SevName(i, t.to_string()))),
            );
            let r = self.reqs.clone();
            tree.add_child(
                row,
                field("#RRGGBB", &c.color)
                    .on_change(move |_, t| r.borrow_mut().push(Req::SevColor(i, t.to_string()))),
            );
            let r = self.reqs.clone();
            let at = Effect::ALL
                .iter()
                .position(|e| e.0 == c.effect)
                .unwrap_or(0);
            tree.add_child(
                row,
                PopUpButton::new(Effect::ALL.iter().map(|e| e.2.to_string()).collect(), at)
                    .on_change(move |_, k| r.borrow_mut().push(Req::SevEffect(i, k))),
            );
            let r = self.reqs.clone();
            tree.add_child(
                row,
                Toggle::new("Scrollbar mark", c.stripe)
                    .on_change(move |_, on| r.borrow_mut().push(Req::SevStripe(i, on))),
            );
            let r = self.reqs.clone();
            tree.add_child(
                row,
                Button::new("Remove")
                    .on_click(move |_| r.borrow_mut().push(Req::RemoveSeverity(i))),
            );
        }
        let r = self.reqs.clone();
        tree.add_child(
            self.severities_box,
            Button::new("Add Severity").on_click(move |_| r.borrow_mut().push(Req::AddSeverity)),
        );
        tree.set_needs_layout();
    }

    /// The profile list and name after the profiles changed.
    fn refresh_profiles(&mut self, tree: &mut WidgetTree) {
        let s = self.shown.borrow();
        let labels = profile_labels(&s.store);
        let at = s
            .store
            .names()
            .iter()
            .position(|n| *n == s.store.current)
            .unwrap_or(0);
        let fixed = s.store.current == PROJECT_DEFAULT || s.store.current == DEFAULT;
        let name = s.store.current.clone();
        drop(s);
        if let Some(p) = tree.get_mut::<PopUpButton>(self.profiles) {
            p.set_options(labels);
            p.set_selected(at);
        }
        if let Some(f) = tree.get_mut::<TextField>(self.name) {
            f.set_text(&name);
        }
        if let Some(b) = tree.get_mut::<Button>(self.delete) {
            b.set_enabled(!fixed);
        }
    }

    /// Each frame while it's shown: what its controls asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let chosen = self.chosen.borrow_mut().take();
        if let Some((export, path)) = chosen {
            self.file_chosen(tree, export, path);
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
    }

    fn file_chosen(&mut self, tree: &mut WidgetTree, export: bool, path: PathBuf) {
        if export {
            let s = self.shown.borrow();
            let mut text = s.store.profile().to_toml();
            text.push_str(&format!("\nname = {:?}\n", s.store.current));
            self.note = Some(match std::fs::write(&path, text) {
                Ok(()) => format!("Exported to {}", path.display()),
                Err(e) => format!("Can't export: {e}"),
            });
            return;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(mut p) = Profile::from_toml(&text) else {
            self.note = Some(format!("{} isn't an inspection profile", path.display()));
            return;
        };
        let named = toml::from_str::<toml::Table>(&text)
            .ok()
            .and_then(|t| t.get("name").and_then(|n| n.as_str().map(str::to_string)));
        let base = named.unwrap_or_else(|| {
            path.file_stem()
                .map_or("Imported".into(), |s| s.to_string_lossy().into_owned())
        });
        {
            let mut s = self.shown.borrow_mut();
            p.name = unique(&s.store, &base);
            s.store.current = p.name.clone();
            s.store.ide.push(p);
        }
        self.save();
        self.refresh_profiles(tree);
        self.refresh(tree);
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Profile(i) => {
                let mut s = self.shown.borrow_mut();
                if let Some(n) = s.store.names().get(i).cloned() {
                    s.store.current = n;
                }
                drop(s);
                self.save();
                self.refresh_profiles(tree);
                self.refresh(tree);
            }
            Req::Duplicate => {
                let mut s = self.shown.borrow_mut();
                let mut p = s.store.profile().clone();
                p.name = unique(&s.store, &format!("{} copy", s.store.current));
                s.store.current = p.name.clone();
                s.store.ide.push(p);
                drop(s);
                self.save();
                self.refresh_profiles(tree);
            }
            Req::Delete => {
                let mut s = self.shown.borrow_mut();
                let cur = s.store.current.clone();
                if cur == PROJECT_DEFAULT || cur == DEFAULT {
                    return;
                }
                s.store.ide.retain(|p| p.name != cur);
                s.store.current = PROJECT_DEFAULT.into();
                drop(s);
                self.save();
                self.refresh_profiles(tree);
                self.refresh(tree);
            }
            Req::Name(name) => {
                let name = name.trim().to_string();
                let mut s = self.shown.borrow_mut();
                let cur = s.store.current.clone();
                if name.is_empty()
                    || cur == PROJECT_DEFAULT
                    || cur == DEFAULT
                    || s.store.names().contains(&name)
                {
                    return;
                }
                if let Some(p) = s.store.profile_named_mut(&cur) {
                    p.name = name.clone();
                }
                s.store.current = name;
                drop(s);
                self.save();
                let labels = profile_labels(&self.shown.borrow().store);
                if let Some(p) = tree.get_mut::<PopUpButton>(self.profiles) {
                    let at = p.selected();
                    p.set_options(labels);
                    p.set_selected(at);
                }
            }
            Req::Export | Req::Import => {
                let export = r == Req::Export;
                let chosen = self.chosen.clone();
                let name = format!("{}.toml", self.shown.borrow().store.current);
                if let Some(w) = tree.native_window() {
                    if export {
                        oxide_ui::choose_save_file(w, "Export", &name, move |p| {
                            if let Some(p) = p {
                                *chosen.borrow_mut() = Some((true, p));
                            }
                        });
                    } else {
                        oxide_ui::choose_files(w, "Import", &["toml"], move |files| {
                            if let Some(p) = files.into_iter().next() {
                                *chosen.borrow_mut() = Some((false, p));
                            }
                        });
                    }
                }
            }
            Req::Restore => {
                self.shown.borrow_mut().store.profile_mut().entries.clear();
                self.save();
                self.refresh(tree);
            }
            Req::Filter(f) => {
                self.filter = f;
                self.refresh(tree);
            }
            Req::Select(row) => {
                let r = self.shown.borrow().rows.get(row).cloned();
                match r {
                    Some(Row::Item(i)) => {
                        self.selected = Some(i);
                        self.build_pane(tree);
                    }
                    Some(Row::Group(path)) => {
                        if !self.expanded.remove(&path) {
                            self.expanded.insert(path);
                        }
                        self.refresh(tree);
                        if let Some(l) = tree.get_mut::<ListView>(self.list) {
                            l.selected = Some(row);
                        }
                    }
                    None => {}
                }
            }
            Req::Check(row) => {
                let r = self.shown.borrow().rows.get(row).cloned();
                let mut s = self.shown.borrow_mut();
                match r {
                    Some(Row::Item(i)) => {
                        let d = s.defs[i].clone();
                        let on = !s.enabled(&d);
                        let value = (on != d.enabled).then_some(on);
                        s.store.profile_mut().set_enabled(&d.id, value);
                    }
                    Some(Row::Group(path)) => {
                        let defs: Vec<InspectionDef> = s.under(&path).cloned().collect();
                        let on = !defs.iter().all(|d| s.enabled(d));
                        for d in defs {
                            let value = (on != d.enabled).then_some(on);
                            s.store.profile_mut().set_enabled(&d.id, value);
                        }
                    }
                    None => return,
                }
                drop(s);
                self.save();
                if let Some(l) = tree.get_mut::<ListView>(self.list) {
                    l.refresh();
                }
                let f = tree.frame(self.list);
                tree.invalidate(f);
            }
            Req::Level(k) => {
                let Some(i) = self.selected else { return };
                let mut s = self.shown.borrow_mut();
                let Some(level) = s.store.levels().get(k).cloned() else {
                    return;
                };
                let d = s.defs[i].clone();
                let value = (level != d.level || d.as_reported).then_some(level);
                s.store.profile_mut().set_level(&d.id, value);
                drop(s);
                self.save();
                self.build_pane(tree);
            }
            Req::Severities => {
                self.severities = match self.severities {
                    Some(_) => None,
                    None => Some(self.severities_box),
                };
                self.build_severities(tree);
            }
            Req::AddSeverity => {
                let mut s = self.shown.borrow_mut();
                let mut n = 1;
                while s
                    .store
                    .severities
                    .iter()
                    .any(|c| c.name == format!("Severity {n}"))
                {
                    n += 1;
                }
                s.store.severities.push(CustomSeverity {
                    name: format!("Severity {n}"),
                    color: "#3d8beb".into(),
                    effect: Effect::Wave,
                    stripe: true,
                });
                drop(s);
                self.save();
                self.build_severities(tree);
                self.build_pane(tree);
            }
            Req::RemoveSeverity(i) => {
                let mut s = self.shown.borrow_mut();
                if i < s.store.severities.len() {
                    s.store.severities.remove(i);
                }
                drop(s);
                self.save();
                self.build_severities(tree);
                self.build_pane(tree);
            }
            Req::SevName(i, name) => {
                let name = name.trim().to_string();
                let mut s = self.shown.borrow_mut();
                let taken = Level::STANDARD
                    .iter()
                    .any(|l| l.id() == name || l.title() == name)
                    || s.store.severities.iter().any(|c| c.name == name);
                if name.is_empty() || taken || i >= s.store.severities.len() {
                    return;
                }
                let old = std::mem::replace(&mut s.store.severities[i].name, name.clone());
                // Inspections at the old name follow it.
                let profiles: Vec<String> = s.store.names();
                for p in profiles {
                    if let Some(p) = s.store.profile_named_mut(&p) {
                        for e in p.entries.values_mut() {
                            if e.level == Some(Level::Custom(old.clone())) {
                                e.level = Some(Level::Custom(name.clone()));
                            }
                            for sc in &mut e.scopes {
                                if sc.level == Level::Custom(old.clone()) {
                                    sc.level = Level::Custom(name.clone());
                                }
                            }
                        }
                    }
                }
                drop(s);
                self.save();
            }
            Req::SevColor(i, color) => {
                if let Some(c) = self.shown.borrow_mut().store.severities.get_mut(i) {
                    c.color = color.trim().to_string();
                }
                self.save();
            }
            Req::SevEffect(i, k) => {
                if let (Some(c), Some(e)) = (
                    self.shown.borrow_mut().store.severities.get_mut(i),
                    Effect::ALL.get(k),
                ) {
                    c.effect = e.0;
                }
                self.save();
            }
            Req::SevStripe(i, on) => {
                if let Some(c) = self.shown.borrow_mut().store.severities.get_mut(i) {
                    c.stripe = on;
                }
                self.save();
            }
            r @ (Req::AddScope(_)
            | Req::ScopeOn(..)
            | Req::ScopeLevel(..)
            | Req::ScopeUp(_)
            | Req::ScopeDown(_)
            | Req::RemoveScope(_)) => self.scope_req(tree, r),
        }
    }

    /// The selected inspection's settings in scopes changed (D-724).
    fn edit_scopes(
        &mut self,
        tree: &mut WidgetTree,
        f: impl FnOnce(&Shown, &mut Vec<ScopedEntry>),
    ) {
        let Some(i) = self.selected else { return };
        let mut s = self.shown.borrow_mut();
        let id = s.defs[i].id.clone();
        let mut list = s.store.profile().scoped(&id).to_vec();
        f(&s, &mut list);
        s.store.profile_mut().edit_scopes(&id, |l| *l = list);
        drop(s);
        self.save();
        self.build_pane(tree);
    }

    fn scope_req(&mut self, tree: &mut WidgetTree, r: Req) {
        let sel = self.selected.unwrap_or(0);
        match r {
            Req::AddScope(k) => self.edit_scopes(tree, |s, list| {
                let d = &s.defs[sel];
                let free: Vec<&String> = s
                    .scopes
                    .iter()
                    .filter(|n| !list.iter().any(|x| &x.scope == *n))
                    .collect();
                if let Some(name) = free.get(k) {
                    // As the inspection is everywhere else, to start with.
                    list.push(ScopedEntry {
                        scope: (*name).clone(),
                        enabled: s.enabled(d),
                        level: s.level(d),
                    });
                }
            }),
            Req::ScopeOn(k, on) => self.edit_scopes(tree, |_, list| {
                if let Some(x) = list.get_mut(k) {
                    x.enabled = on;
                }
            }),
            Req::ScopeLevel(k, l) => self.edit_scopes(tree, |s, list| {
                if let (Some(x), Some(level)) = (list.get_mut(k), s.store.levels().get(l)) {
                    x.level = level.clone();
                }
            }),
            Req::ScopeUp(k) => self.edit_scopes(tree, |_, list| {
                if k > 0 && k < list.len() {
                    list.swap(k - 1, k);
                }
            }),
            Req::ScopeDown(k) => self.edit_scopes(tree, |_, list| {
                if k + 1 < list.len() {
                    list.swap(k, k + 1);
                }
            }),
            Req::RemoveScope(k) => self.edit_scopes(tree, |_, list| {
                if k < list.len() {
                    list.remove(k);
                }
            }),
            _ => {}
        }
    }

    /// The list's rows as shown (tests).
    #[cfg(test)]
    pub(crate) fn row_texts(&self) -> Vec<String> {
        let s = self.shown.borrow();
        (0..s.rows.len()).map(|i| row_view(&s, i).text).collect()
    }

    /// The selected inspection's id (tests).
    #[cfg(test)]
    pub(crate) fn selected_id(&self) -> Option<String> {
        let s = self.shown.borrow();
        self.selected.map(|i| s.defs[i].id.clone())
    }
}

/// A text field holding `text`.
fn field(placeholder: &str, text: &str) -> TextField {
    let mut f = TextField::new(placeholder);
    f.set_text(text);
    f
}

/// A name no profile has: `base`, else `base 2`…
fn unique(store: &Store, base: &str) -> String {
    let names = store.names();
    if !names.contains(&base.to_string()) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !names.contains(n))
        .unwrap_or_default()
}

fn row_view(shown: &Shown, i: usize) -> StyledRow {
    match shown.rows.get(i) {
        Some(Row::Group(path)) => {
            let mut all = shown.under(path).peekable();
            let any = all.peek().is_some();
            let (mut on, mut off) = (0, 0);
            for d in shown.under(path) {
                if shown.enabled(d) {
                    on += 1;
                } else {
                    off += 1;
                }
            }
            let text = path.last().cloned().unwrap_or_default();
            StyledRow {
                spans: vec![(
                    0..text.len(),
                    // The text colour, as the intentions page's groups: a
                    // span's default colour is transparent.
                    SpanStyle {
                        bold: true,
                        color: theme::TEXT.get(),
                        ..Default::default()
                    },
                )],
                text,
                indent: (path.len() - 1) as f32 * 16.0,
                check: any.then_some(off == 0),
                mixed: on > 0 && off > 0,
            }
        }
        Some(Row::Item(k)) => {
            let d = &shown.defs[*k];
            StyledRow {
                text: d.title.clone(),
                spans: Vec::new(),
                indent: d.group.len() as f32 * 16.0,
                check: Some(shown.enabled(d)),
                mixed: false,
            }
        }
        None => StyledRow {
            text: String::new(),
            spans: Vec::new(),
            indent: 0.0,
            check: None,
            mixed: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Vec<InspectionDef> {
        let mut a =
            InspectionDef::new("clippy::len_zero", "Len zero", &["Rust", "Clippy", "Style"]);
        a.as_reported = true;
        let mut b = InspectionDef::new(
            "clippy::unwrap_used",
            "Unwrap used",
            &["Rust", "Clippy", "Restriction"],
        );
        b.enabled = false;
        let c = InspectionDef::new("typo", "Typo", &["Proofreading"]);
        vec![a, b, c]
    }

    #[test]
    fn the_page_edits_the_drafts_profile() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        let draft = Rc::new(RefCell::new(Settings::new(crate::settings::platform())));
        select_next(Some("clippy::unwrap_used"));
        let mut page = InspectionsPage::build(
            &mut tree,
            root,
            draft.clone(),
            catalogue(),
            vec!["Project Test Files".into(), "Docs".into()],
        );
        // Opened down to the inspection asked for.
        assert_eq!(page.selected_id().as_deref(), Some("clippy::unwrap_used"));
        assert_eq!(
            page.row_texts(),
            [
                "Rust",
                "Clippy",
                "Style",
                "Restriction",
                "Unwrap used",
                "Proofreading"
            ]
        );
        // Group names are drawn in a color that shows (a span's default
        // is transparent: the names were invisible).
        {
            let shown = page.shown.borrow();
            for i in 0..shown.rows.len() {
                for (_, style) in row_view(&shown, i).spans {
                    assert!(style.color.a > 0.0, "row {i} is drawn transparent");
                }
            }
        }
        // Its checkbox: on, in Project Default.
        page.handle(&mut tree, Req::Check(4));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(
            store.project.entries["clippy::unwrap_used"].enabled,
            Some(true)
        );
        // A group's: all on (Clippy is mixed no more), then all off.
        page.handle(&mut tree, Req::Check(1));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(
            store.project.entries["clippy::len_zero"].enabled,
            Some(false)
        );
        // Off as it is by default: nothing kept.
        assert!(!store.project.entries.contains_key("clippy::unwrap_used"));
        // A severity, then the user's own.
        page.handle(&mut tree, Req::Level(2));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(
            store.project.entries["clippy::unwrap_used"].level,
            Some(Level::WeakWarning)
        );
        page.handle(&mut tree, Req::AddSeverity);
        page.handle(&mut tree, Req::SevName(0, "Style".into()));
        page.handle(&mut tree, Req::Level(7));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(store.severities[0].name, "Style");
        assert_eq!(
            store.project.entries["clippy::unwrap_used"].level,
            Some(Level::Custom("Style".into()))
        );
        // Renaming the severity carries the inspection along.
        page.handle(&mut tree, Req::SevName(0, "Mine".into()));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(
            store.project.entries["clippy::unwrap_used"].level,
            Some(Level::Custom("Mine".into()))
        );
        // Duplicate makes an IDE profile and uses it; Name renames it;
        // Delete goes back to Project Default.
        page.handle(&mut tree, Req::Duplicate);
        page.handle(&mut tree, Req::Name("Strict".into()));
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(store.current, "Strict");
        assert_eq!(store.ide[1].entries, store.project.entries);
        page.handle(&mut tree, Req::Delete);
        let store = Store::from_settings(&draft.borrow());
        assert_eq!(
            (store.current.as_str(), store.ide.len()),
            (PROJECT_DEFAULT, 1)
        );
        // Settings in scopes (D-724): added as the inspection is, then
        // changed, ordered and removed.
        page.handle(&mut tree, Req::AddScope(1));
        page.handle(&mut tree, Req::AddScope(0));
        let scoped = |d: &Rc<RefCell<Settings>>| {
            Store::from_settings(&d.borrow())
                .project
                .scoped("clippy::unwrap_used")
                .iter()
                .map(|s| (s.scope.clone(), s.enabled, s.level.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            scoped(&draft),
            [
                ("Docs".to_string(), false, Level::Custom("Mine".into())),
                (
                    "Project Test Files".to_string(),
                    false,
                    Level::Custom("Mine".into())
                )
            ]
        );
        page.handle(&mut tree, Req::ScopeOn(1, true));
        page.handle(&mut tree, Req::ScopeLevel(1, 0));
        page.handle(&mut tree, Req::ScopeUp(1));
        assert_eq!(
            scoped(&draft)[0],
            ("Project Test Files".to_string(), true, Level::Error)
        );
        page.handle(&mut tree, Req::RemoveScope(1));
        page.handle(&mut tree, Req::RemoveScope(0));
        assert!(scoped(&draft).is_empty());
        // Search: what matches, its groups open.
        page.handle(&mut tree, Req::Filter("typo".into()));
        assert_eq!(page.row_texts(), ["Proofreading", "Typo"]);
        page.handle(&mut tree, Req::Restore);
        assert!(
            Store::from_settings(&draft.borrow())
                .project
                .entries
                .is_empty()
        );
    }
}
