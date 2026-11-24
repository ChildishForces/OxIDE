//! The Settings dialog (ADR 0008, D-161), IntelliJ's (⌘,): a search field
//! and the tree of pages on the left, the page on the right, Cancel /
//! Apply / OK below. Pages are generated from the settings' declarations
//! (declarative views, ADR 0003): a checkbox, a field or a row of choices
//! per setting, its help under it, and "For this project only" where a
//! project may override it. The Keymap page is its own (`keymap_page`).
//!
//! Edits go to a draft copy; Apply and OK hand it back (saved to
//! `settings.toml` and the project's state), Cancel drops it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::view::{
    self, AnyView, Component, Hosted, State, ViewCx, ViewExt, label, picker, text_field, toggle,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, Popup, TextField, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;
use serde_json::Value;

use crate::settings::{Kind, Scope, SettingDef, Settings};

/// The page that isn't generated from declarations.
pub const KEYMAP_PAGE: &str = "Keymap";

/// The dialog's edits, shared by its pages.
#[derive(Clone)]
pub struct Draft(pub Rc<RefCell<Settings>>);

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// How the dialog ended (or was asked to apply).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Apply,
    Cancel,
    /// Open `settings.toml` in an editor (the dialog closes, applying).
    EditFile,
}

// ── Rows (declarative) ──────────────────────────────────────────────────

/// One setting's row.
#[derive(Clone, PartialEq)]
struct Row {
    draft: Draft,
    def: SettingDef,
    has_project: bool,
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

impl Component for Row {
    fn body(&self, cx: &mut ViewCx) -> impl view::View {
        let d = &self.def;
        let (current, overridden) = {
            let s = self.draft.0.borrow();
            (s.get(d.key), s.get_in(d.key, Scope::Project).is_some())
        };
        let here: State<bool> = cx.state(|| overridden);
        let on: State<bool> = cx.state(|| current.as_bool().unwrap_or(false));
        let text: State<String> = cx.state(|| as_text(&current));
        // The controls' values go into the draft as they change.
        let scope = if here.get() {
            Scope::Project
        } else {
            Scope::Global
        };
        let value = match &d.kind {
            Kind::Bool => Some(Value::Bool(on.get())),
            Kind::Int { .. } => text.get().trim().parse::<i64>().ok().map(Value::from),
            Kind::Text | Kind::Choice(_) => Some(Value::from(text.get())),
        };
        let invalid = value.is_none();
        {
            let mut s = self.draft.0.borrow_mut();
            if !here.get() && s.get_in(d.key, Scope::Project).is_some() {
                s.set(d.key, None, Scope::Project);
            }
            if let Some(v) = value
                && s.get(d.key) != v
            {
                s.set(d.key, Some(v), scope);
            } else if here.get() && s.get_in(d.key, Scope::Project).is_none() {
                let v = s.get(d.key);
                s.set(d.key, Some(v), Scope::Project);
            }
        }
        let control: AnyView = match &d.kind {
            Kind::Bool => toggle(d.title, on).boxed(),
            Kind::Int { min, max } => oxide_ui::hstack![
                label(d.title),
                text_field(format!("{min}–{max}"), text).width(80.0),
                invalid
                    .then(|| label(format!("a number from {min} to {max}"))
                        .color(Color::hex(0xdb5c5c))),
            ]
            .spacing(10.0)
            .alignment(view::Alignment::Center)
            .boxed(),
            Kind::Text => oxide_ui::hstack![label(d.title), text_field("", text).width(320.0)]
                .spacing(10.0)
                .alignment(view::Alignment::Center)
                .boxed(),
            // A pop-up button (D-184), as IntelliJ's combo boxes.
            Kind::Choice(options) => oxide_ui::hstack![
                label(d.title),
                picker(
                    options
                        .iter()
                        .map(|&(value, name)| (value.to_string(), name.to_string()))
                        .collect(),
                    text,
                )
                .width(220.0),
            ]
            .spacing(10.0)
            .alignment(view::Alignment::Center)
            .boxed(),
        };
        oxide_ui::vstack![
            control,
            (!d.help.is_empty()).then(|| label(d.help).secondary().size(12.0)),
            (d.project && self.has_project).then(|| toggle("For this project only", here)),
        ]
        .spacing(4.0)
    }
}

/// A page: its settings, under a heading per page when several show (a
/// group's pages, or search results).
#[derive(Clone, PartialEq)]
struct Page {
    draft: Draft,
    sections: Vec<(String, Vec<SettingDef>)>,
    has_project: bool,
}

impl Component for Page {
    fn body(&self, _cx: &mut ViewCx) -> impl view::View {
        let mut items: Vec<AnyView> = Vec::new();
        let headed = self.sections.len() > 1;
        if self.sections.is_empty() {
            items.push(label("Nothing matches").secondary().boxed());
        }
        for (title, defs) in &self.sections {
            if headed {
                items.push(label(title.clone()).size(14.0).boxed());
            }
            for d in defs {
                items.push(
                    Row {
                        draft: self.draft.clone(),
                        def: d.clone(),
                        has_project: self.has_project,
                    }
                    .boxed(),
                );
            }
        }
        view::vstack(items).spacing(14.0).padding(16.0)
    }
}

// ── The page tree (imperative) ──────────────────────────────────────────

const ROW: f32 = 24.0;

/// The pages, as a tree: each path segment a row, indented.
struct PageList {
    /// (depth, label, path).
    rows: Vec<(usize, String, String)>,
    selected: usize,
    chosen: Rc<Cell<Option<usize>>>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
}

impl PageList {
    fn set_rows(&mut self, rows: Vec<(usize, String, String)>) {
        self.shaped = vec![None; rows.len()];
        self.rows = rows;
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }
}

impl Widget for PageList {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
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
        let focused = cx.is_focused();
        for (i, (depth, text, _)) in self.rows.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if y > b.y + b.h {
                break;
            }
            if i == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    Color::hex(0x393b40)
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c).rounded(4.0),
                );
            }
            let line = match &self.shaped[i] {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let l = cx
                        .text
                        .shape_line(text, &[], theme::UI_TEXT, &ui_style(13.0), s);
                    self.shaped[i] = Some((s, l.clone()));
                    l
                }
            };
            cx.text.paint_line(
                cx.scene,
                &line,
                (
                    b.x + 12.0 + *depth as f32 * 16.0,
                    y + (ROW - line.height / s) / 2.0,
                ),
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.rows.len() {
                    self.selected = i as usize;
                    self.chosen.set(Some(self.selected));
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        let to = if *action == actions::MOVE_DOWN {
            (self.selected + 1).min(n - 1)
        } else if *action == actions::MOVE_UP {
            self.selected.saturating_sub(1)
        } else {
            return false;
        };
        self.selected = to;
        self.chosen.set(Some(to));
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Settings pages");
    }

    oxide_ui::impl_as_any!();
}

// ── The dialog's frame (imperative) ─────────────────────────────────────

/// The window-filling overlay: dims what's behind and swallows input
/// outside the box; Escape cancels, Enter is OK. Shared by the workbench's
/// dialogs (Edit Configurations too).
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
        cx.scene
            .quad(Quad::fill(b, Color::rgba(0.0, 0.0, 0.0, 0.35)));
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

struct Open {
    overlay: WidgetId,
    list: WidgetId,
    title: WidgetId,
    search: WidgetId,
    doc: WidgetId,
    page: Option<Hosted<Page>>,
    /// The Keymap page, when shown (built by the workbench).
    pub keymap: Option<WidgetId>,
    query: String,
    shown: (usize, String),
    chosen: Rc<Cell<Option<usize>>>,
    outcome: Rc<Cell<Option<Outcome>>>,
    draft: Draft,
    has_project: bool,
}

/// What the dialog needs from the workbench on a frame.
pub enum PageEvent {
    /// The Keymap page was selected: build it into this parent.
    ShowKeymap(WidgetId),
    /// The Keymap page was left: it's gone.
    HideKeymap,
}

#[derive(Default)]
pub struct SettingsDialog {
    open: Option<Open>,
}

/// The pages as tree rows: every prefix of every page path, in the order
/// IntelliJ lists its top groups, the Keymap among them.
fn tree_rows(
    defs: &[SettingDef],
    filter: Option<&dyn Fn(&SettingDef) -> bool>,
) -> Vec<(usize, String, String)> {
    const ORDER: [&str; 5] = [
        "Appearance & Behavior",
        "Keymap",
        "Editor",
        "Version Control",
        "Languages & Frameworks",
    ];
    let mut paths: Vec<String> = Vec::new();
    for d in defs.iter().filter(|d| filter.is_none_or(|f| f(d))) {
        let parts: Vec<&str> = d.page.split('/').collect();
        for n in 1..=parts.len() {
            let p = parts[..n].join("/");
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    if filter.is_none() {
        paths.push(KEYMAP_PAGE.to_string());
    }
    let top = |p: &str| {
        let first = p.split('/').next().unwrap_or("");
        ORDER
            .iter()
            .position(|o| *o == first)
            .unwrap_or(ORDER.len())
    };
    paths.sort_by(|a, b| top(a).cmp(&top(b)).then(a.cmp(b)));
    paths
        .into_iter()
        .map(|p| {
            let depth = p.matches('/').count();
            let label = p.rsplit('/').next().unwrap_or("").to_string();
            (depth, label, p)
        })
        .collect()
}

fn matches(d: &SettingDef, q: &str) -> bool {
    let q = q.to_lowercase();
    [d.title, d.help, d.key, d.page]
        .iter()
        .any(|t| t.to_lowercase().contains(&q))
}

impl SettingsDialog {
    /// Open it over the window with a draft of `settings`; `has_project`:
    /// offer per-project values.
    pub fn show(&mut self, tree: &mut WidgetTree, settings: &Settings, has_project: bool) {
        self.close(tree);
        let outcome: Rc<Cell<Option<Outcome>>> = Rc::default();
        let overlay = tree.show_overlay(
            Scrim {
                outcome: outcome.clone(),
                label: "Settings",
            },
            Rect::default(),
            OverlayOptions {
                placement: Placement::Fill,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
            },
        );
        let boxed = tree.add_child(overlay, Popup { padding: 0.0 });
        if let Some(p) = tree.get_mut_quiet::<Popup>(boxed) {
            p.padding = 0.0;
        }
        let frame = tree.add_child(
            boxed,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(940.0),
                    height: Dimension::length(640.0),
                },
                ..Default::default()
            }),
        );
        let body = tree.add_child(
            frame,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let pad = LengthPercentage::length(10.0);
        let left = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad,
                    height: pad,
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad,
                    right: pad,
                    top: pad,
                    bottom: pad,
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(250.0),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .background(theme::POPUP),
        );
        let search = tree.add_child(left, TextField::new("Search settings").width(228.0));
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let list = tree.add_child(
            left,
            PageList {
                rows: Vec::new(),
                selected: 0,
                chosen: chosen.clone(),
                shaped: Vec::new(),
            },
        );
        let right = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::BG),
        );
        let title = tree.add_child(
            right,
            Label::new("")
                .size(15.0)
                .color(theme::UI_TEXT)
                .with_style(Style {
                    margin: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentageAuto::length(16.0),
                        right: LengthPercentageAuto::length(16.0),
                        top: LengthPercentageAuto::length(14.0),
                        bottom: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }),
        );
        let host = tree.add_child(
            right,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let (_, doc) = scroll_view(tree, host, Style::default());
        // The footer: the file on the left, the buttons on the right.
        let footer = tree.add_child(
            frame,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(8.0),
                    height: pad,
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
        let o = outcome.clone();
        tree.add_child(
            footer,
            Button::new("Edit settings.toml").on_click(move |_| o.set(Some(Outcome::EditFile))),
        );
        tree.add_child(
            footer,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        for (name, which, default) in [
            ("Cancel", Outcome::Cancel, false),
            ("Apply", Outcome::Apply, false),
            ("OK", Outcome::Ok, true),
        ] {
            let o = outcome.clone();
            let mut b = Button::new(name).on_click(move |_| o.set(Some(which)));
            if default {
                b = b.default_button();
            }
            tree.add_child(footer, b);
        }
        tree.set_focus(Some(search));
        self.open = Some(Open {
            overlay,
            list,
            title,
            search,
            doc,
            page: None,
            keymap: None,
            query: String::new(),
            shown: (usize::MAX, String::new()),
            chosen,
            outcome,
            draft: Draft(Rc::new(RefCell::new(settings.clone()))),
            has_project,
        });
        self.refresh_list(tree);
    }

    fn refresh_list(&mut self, tree: &mut WidgetTree) {
        let Some(o) = &self.open else { return };
        let draft = o.draft.0.borrow();
        let q = o.query.clone();
        let filter = |d: &SettingDef| matches(d, &q);
        let rows = if q.trim().is_empty() {
            tree_rows(draft.defs(), None)
        } else {
            tree_rows(draft.defs(), Some(&filter))
        };
        if let Some(l) = tree.get_mut::<PageList>(o.list) {
            l.set_rows(rows);
        }
    }

    /// The draft's settings (the Keymap page edits them too).
    pub fn draft(&self) -> Option<Rc<RefCell<Settings>>> {
        self.open.as_ref().map(|o| o.draft.0.clone())
    }

    /// Show the page at `path` (e.g. `Editor/Font`) if the dialog is open
    /// and has it; the next poll builds it.
    pub fn select_page(&mut self, tree: &mut WidgetTree, path: &str) {
        let Some(o) = &self.open else {
            return;
        };
        if let Some(l) = tree.get_mut::<PageList>(o.list)
            && let Some(i) = l.rows.iter().position(|r| r.2 == path)
        {
            l.selected = i;
        }
    }

    /// Each frame: follow the search and the selected page (rebuilding
    /// the page), and report how it ended. Returns the outcome (once) and
    /// a request about the Keymap page.
    pub fn poll(&mut self, tree: &mut WidgetTree) -> (Option<Outcome>, Option<PageEvent>) {
        let Some(o) = &mut self.open else {
            return (None, None);
        };
        let mut event = None;
        // The search.
        let q = tree
            .get_mut_quiet::<TextField>(o.search)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let searched = q != o.query;
        if searched {
            o.query = q;
            if let Some(l) = tree.get_mut_quiet::<PageList>(o.list) {
                l.selected = 0;
            }
        }
        if let Some(i) = o.chosen.take()
            && let Some(l) = tree.get_mut_quiet::<PageList>(o.list)
        {
            l.selected = i;
        }
        if searched {
            self.refresh_list(tree);
        }
        let Some(o) = &mut self.open else {
            return (None, None);
        };
        let (selected, path) = tree
            .get_mut_quiet::<PageList>(o.list)
            .map(|l| {
                (
                    l.selected,
                    l.rows
                        .get(l.selected)
                        .map(|r| r.2.clone())
                        .unwrap_or_default(),
                )
            })
            .unwrap_or((0, String::new()));
        let want = (selected, format!("{path}\u{0}{}", o.query));
        if want != o.shown {
            o.shown = want;
            if let Some(p) = o.page.take() {
                p.remove(tree);
            }
            if o.keymap.take().is_some() {
                event = Some(PageEvent::HideKeymap);
            }
            let title = path.replace('/', " › ");
            if let Some(l) = tree.get_mut::<Label>(o.title) {
                l.set_text(if o.query.trim().is_empty() {
                    title
                } else {
                    format!("Search: {}", o.query.trim())
                });
            }
            if path == KEYMAP_PAGE && o.query.trim().is_empty() {
                let parent = tree.add_child(
                    o.doc,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                o.keymap = Some(parent);
                event = Some(PageEvent::ShowKeymap(parent));
            } else {
                let sections = {
                    let draft = o.draft.0.borrow();
                    let q = o.query.trim().to_string();
                    let mut sections: Vec<(String, Vec<SettingDef>)> = Vec::new();
                    for d in draft.defs() {
                        let wanted = if q.is_empty() {
                            d.page == path || d.page.starts_with(&format!("{path}/"))
                        } else {
                            matches(d, &q)
                        };
                        if !wanted {
                            continue;
                        }
                        let heading = d.page.replace('/', " › ");
                        match sections.iter_mut().find(|(h, _)| *h == heading) {
                            Some((_, v)) => v.push(d.clone()),
                            None => sections.push((heading, vec![d.clone()])),
                        }
                    }
                    sections
                };
                o.page = Some(view::host(
                    tree,
                    o.doc,
                    Page {
                        draft: o.draft.clone(),
                        sections,
                        has_project: o.has_project,
                    },
                ));
            }
            tree.set_needs_layout();
        }
        (o.outcome.take(), event)
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(o) = self.open.take() {
            if let Some(p) = o.page {
                p.remove(tree);
            }
            tree.close_overlay(o.overlay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_form_a_tree_in_intellijs_order() {
        let rows = tree_rows(&crate::settings::platform(), None);
        let paths: Vec<&str> = rows.iter().map(|r| r.2.as_str()).collect();
        assert_eq!(paths[0], "Appearance & Behavior");
        assert_eq!(paths[1], "Appearance & Behavior/Appearance");
        let keymap = paths.iter().position(|p| *p == KEYMAP_PAGE).unwrap();
        let editor = paths.iter().position(|p| *p == "Editor").unwrap();
        assert!(keymap < editor, "{paths:?}");
        assert!(paths.contains(&"Version Control/Git"));
        assert_eq!(rows[1].0, 1, "a page under its group is indented");
        // A search keeps only pages with matches (and no Keymap).
        let f = |d: &SettingDef| matches(d, "minimap");
        let found = tree_rows(&crate::settings::platform(), Some(&f));
        let paths: Vec<&str> = found.iter().map(|r| r.2.as_str()).collect();
        assert_eq!(paths, ["Editor", "Editor/General"]);
    }
}
