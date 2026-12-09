//! Editing breakpoints (ADR 0009, D-180), IntelliJ's: right-clicking a
//! line number opens a small popup for its breakpoint (Enabled, Condition,
//! Hit count, Log message instead of stopping; More… and Done); View
//! Breakpoints (⇧⌘F8) opens a dialog listing them all (a checkbox each,
//! Remove, Go to Source) beside the same form. Both edit a draft that's
//! applied as it changes, as IntelliJ does.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::view::{
    self, AnyView, Component, Hosted, State, ViewCx, ViewExt, label, text_field, toggle,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, Popup, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::debug::{Breakpoint, Breakpoints};
use crate::settings_dialog::{Outcome, Scrim};

/// The breakpoint being edited (a copy; applied when it differs).
#[derive(Clone, Default)]
struct Draft(Rc<RefCell<Option<Breakpoint>>>);

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

const LABEL_W: f32 = 110.0;
const FIELD_W: f32 = 300.0;

/// Enabled, Condition, Hit count, and Log message (instead of stopping).
#[derive(Clone, PartialEq)]
struct Form {
    draft: Draft,
    /// Which breakpoint (the form is rebuilt for another).
    id: u64,
    /// The dialog's form (S19): Suspend, what's logged, Remove once
    /// hit, Disable until hitting another (`others`: their ids and
    /// places) and Use file name only.
    more: Option<Vec<(u64, String)>>,
}

fn row(title: &str, control: AnyView) -> AnyView {
    oxide_ui::hstack![label(title.to_string()).width(LABEL_W), control]
        .spacing(10.0)
        .alignment(view::Alignment::Center)
        .boxed()
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl view::View {
        let b = self
            .draft
            .0
            .borrow()
            .clone()
            .unwrap_or_else(|| Breakpoint::new(0, Path::new(""), 0));
        let enabled: State<bool> = cx.state(|| b.enabled);
        let condition: State<String> = cx.state(|| b.condition.clone().unwrap_or_default());
        let hit: State<String> = cx.state(|| b.hit.clone().unwrap_or_default());
        let logs: State<bool> = cx.state(|| b.log.is_some());
        let log: State<String> = cx.state(|| b.log.clone().unwrap_or_default());
        let suspend: State<bool> = cx.state(|| b.suspend);
        let log_hit: State<bool> = cx.state(|| b.log_hit);
        let log_stack: State<bool> = cx.state(|| b.log_stack);
        let remove: State<bool> = cx.state(|| b.remove_once_hit);
        let after: State<String> = cx.state(|| b.after.map(|a| a.to_string()).unwrap_or_default());
        let by_name: State<bool> = cx.state(|| b.file_name_only);
        let description: State<String> = cx.state(|| b.description.clone());
        let group: State<String> = cx.state(|| b.group.clone());
        // Into the draft as they change.
        if let Some(d) = self.draft.0.borrow_mut().as_mut() {
            let some = |s: String| (!s.trim().is_empty()).then(|| s.trim().to_string());
            d.enabled = enabled.get();
            d.condition = some(condition.get());
            d.hit = some(hit.get());
            d.log = logs.get().then(|| log.get());
            if self.more.is_some() {
                d.suspend = suspend.get();
                d.log_hit = log_hit.get();
                d.log_stack = log_stack.get();
                d.remove_once_hit = remove.get();
                d.after = after.get().parse().ok();
                d.file_name_only = by_name.get();
                d.description = description.get().trim().to_string();
                d.group = group.get().trim().to_string();
            } else if logs.get() != b.log.is_some() {
                // The popup's: logging instead of stopping, or stopping.
                d.suspend = !logs.get();
            }
        }
        let Some(others) = &self.more else {
            return oxide_ui::vstack![
                toggle("Enabled", enabled),
                row(
                    "Condition",
                    text_field("An expression, e.g. count > 3", condition)
                        .width(FIELD_W)
                        .boxed()
                ),
                row(
                    "Hit count",
                    text_field("Stop on these hits, e.g. 3 or >= 5", hit)
                        .width(FIELD_W)
                        .boxed()
                ),
                toggle("Log a message instead of stopping", logs),
                logs.get().then(|| row(
                    "Message",
                    text_field("Text; {expressions} are evaluated", log)
                        .width(FIELD_W)
                        .boxed()
                )),
            ]
            .spacing(10.0)
            .boxed();
        };
        let mut options = vec![(String::new(), "None".to_string())];
        options.extend(
            others
                .iter()
                .filter(|(id, _)| *id != self.id)
                .map(|(id, place)| (id.to_string(), place.clone())),
        );
        oxide_ui::vstack![
            toggle("Enabled", enabled),
            // IntelliJ's description and group (S22).
            row(
                "Description",
                text_field("What it's for", description)
                    .width(FIELD_W)
                    .boxed()
            ),
            row(
                "Group",
                text_field("None: listed with its file", group)
                    .width(FIELD_W)
                    .boxed()
            ),
            toggle("Suspend", suspend),
            row(
                "Condition",
                text_field("An expression, e.g. count > 3", condition)
                    .width(FIELD_W)
                    .boxed()
            ),
            row(
                "Hit count",
                text_field("Stop on these hits, e.g. 3 or >= 5", hit)
                    .width(FIELD_W)
                    .boxed()
            ),
            label("Log:"),
            toggle("\"Breakpoint hit\" message", log_hit),
            toggle("Stack trace", log_stack),
            toggle("Evaluate and log", logs),
            logs.get().then(|| row(
                "Message",
                text_field("Text; {expressions} are evaluated", log)
                    .width(FIELD_W)
                    .boxed()
            )),
            toggle("Remove once hit", remove),
            row(
                "Disable until hitting",
                oxide_ui::kit::view::picker(options, after)
                    .width(FIELD_W)
                    .boxed()
            ),
            toggle("Use file name only", by_name),
        ]
        .spacing(10.0)
        .boxed()
    }
}

/// What the form edits, to compare a draft with its breakpoint.
#[allow(clippy::type_complexity)]
fn form_fields(
    b: &Breakpoint,
) -> (
    bool,
    &Option<String>,
    &Option<String>,
    &Option<String>,
    [bool; 5],
    Option<u64>,
    (&String, &String),
) {
    (
        b.enabled,
        &b.condition,
        &b.hit,
        &b.log,
        [
            b.suspend,
            b.log_hit,
            b.log_stack,
            b.remove_once_hit,
            b.file_name_only,
        ],
        b.after,
        (&b.description, &b.group),
    )
}

/// The draft's breakpoint.
fn b_id(d: &Draft) -> u64 {
    d.0.borrow().as_ref().map_or(0, |b| b.id)
}

/// The files to send again when breakpoint `id` changes (S19): its own,
/// the one it waits for (now and before) and those waiting for it, whose
/// handling depends on each other.
fn related(bps: &Breakpoints, id: u64, old_after: Option<u64>) -> Vec<Ask> {
    let mut files: Vec<PathBuf> = Vec::new();
    let Some(b) = bps.list.iter().find(|b| b.id == id) else {
        return Vec::new();
    };
    files.push(b.path.clone());
    for m in [b.after, old_after].into_iter().flatten() {
        if let Some(m) = bps.list.iter().find(|x| x.id == m) {
            files.push(m.path.clone());
        }
    }
    files.extend(
        bps.list
            .iter()
            .filter(|d| d.after == Some(id))
            .map(|d| d.path.clone()),
    );
    let mut seen = Vec::new();
    files.retain(|f| {
        let new = !seen.contains(f);
        seen.push(f.clone());
        new
    });
    files.into_iter().map(Ask::Changed).collect()
}

/// What the popup and dialog ask the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Send this file's breakpoints again (one changed or went).
    Changed(PathBuf),
    /// Send the exception breakpoints again (D-476).
    Exceptions,
    /// Show this place (Go to Source).
    GoTo(PathBuf, usize),
}

// ── The dialog's list ───────────────────────────────────────────────────

const ROW: f32 = 24.0;
const CHECK: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum ListEvent {
    Select(u64),
    Toggle(u64),
    Open(u64),
    Remove(u64),
}

/// The breakpoints: a checkbox, the file and line, the folder muted.
struct List {
    /// (id, enabled, label, detail).
    rows: Vec<(u64, bool, String, String)>,
    selected: Option<u64>,
    events: Rc<RefCell<Vec<ListEvent>>>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
}

impl List {
    fn set_rows(&mut self, rows: Vec<(u64, bool, String, String)>) {
        self.shaped = vec![None; rows.len()];
        self.rows = rows;
    }

    fn index(&self) -> Option<usize> {
        self.rows.iter().position(|r| Some(r.0) == self.selected)
    }
}

impl Widget for List {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        self.index()
            .map(|i| oxide_render::Rect::new(0.0, i as f32 * ROW, 1.0, ROW))
    }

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
        (100.0, self.rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused();
        if self.rows.is_empty() {
            let l = cx.text.shape_line(
                "No breakpoints: click a line number to add one",
                &[],
                theme::TEXT_MUTED.get(),
                &ui_style(12.0),
                s,
            );
            cx.text.paint_line(cx.scene, &l, (b.x + 8.0, b.y + 6.0));
            return;
        }
        for (i, (id, on, text, detail)) in self.rows.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if Some(*id) == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c.get())
                        .rounded(4.0),
                );
            }
            // The checkbox.
            let c = Rect::new(b.x + 10.0, y + (ROW - CHECK) / 2.0, CHECK, CHECK);
            if *on {
                cx.scene
                    .quad(Quad::fill(c, oxide_ui::theme::CHECKED.get()).rounded(3.0));
                let tick = cx.text.shape_line(
                    "✓",
                    &[],
                    oxide_ui::theme::TEXT_ON_ACCENT.get(),
                    &ui_style(11.0),
                    s,
                );
                cx.text.paint_line(
                    cx.scene,
                    &tick,
                    (
                        c.x + (CHECK - tick.width / s) / 2.0,
                        c.y + (CHECK - tick.height / s) / 2.0,
                    ),
                );
            } else {
                cx.scene.quad(
                    Quad::fill(c, oxide_ui::theme::CHECKBOX_LIST.get())
                        .rounded(3.0)
                        .border(1.0, oxide_ui::theme::CHECKBOX_LIST_BORDER.get()),
                );
            }
            // The red dot, then the file and line, the folder muted.
            let dot = Rect::new(c.x + CHECK + 8.0, y + (ROW - 10.0) / 2.0, 10.0, 10.0);
            let dot_color = if *on {
                oxide_ui::theme::BREAKPOINT
            } else {
                oxide_ui::theme::CHECKBOX_LIST_BORDER
            };
            cx.scene.quad(Quad::fill(dot, dot_color.get()).rounded(5.0));
            let line = match &self.shaped[i] {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let full = format!("{text}  {detail}");
                    let l = cx.text.shape_line_styled(
                        &full,
                        &[(
                            text.len()..full.len(),
                            oxide_render::SpanStyle {
                                color: theme::TEXT_MUTED.get(),
                                ..Default::default()
                            },
                        )],
                        theme::UI_TEXT.get(),
                        &ui_style(13.0),
                        s,
                    );
                    self.shaped[i] = Some((s, l.clone()));
                    l
                }
            };
            cx.scene.push_clip(Rect::new(b.x, y, b.w - 6.0, ROW));
            cx.text.paint_line(
                cx.scene,
                &line,
                (dot.x + 18.0, y + (ROW - line.height / s) / 2.0),
            );
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos, click_count, ..
            } => {
                let me = cx.id();
                cx.focus(me);
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                if i >= 0.0
                    && let Some(&(id, ..)) = self.rows.get(i as usize)
                {
                    let mut e = self.events.borrow_mut();
                    if pos.0 < b.x + 10.0 + CHECK + 4.0 {
                        e.push(ListEvent::Toggle(id));
                    } else if *click_count == 2 {
                        e.push(ListEvent::Open(id));
                    }
                    self.selected = Some(id);
                    e.push(ListEvent::Select(id));
                }
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                false
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        let i = self.index();
        let e = if *action == actions::MOVE_DOWN {
            let to = i.map_or(0, |i| (i + 1).min(n - 1));
            ListEvent::Select(self.rows[to].0)
        } else if *action == actions::MOVE_UP {
            let to = i.map_or(0, |i| i.saturating_sub(1));
            ListEvent::Select(self.rows[to].0)
        } else if *action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD {
            match self.selected {
                Some(id) => ListEvent::Remove(id),
                None => return false,
            }
        } else {
            return false;
        };
        if let ListEvent::Select(id) = e {
            self.selected = Some(id);
        }
        self.events.borrow_mut().push(e);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::DELETE_BACKWARD,
            actions::DELETE_FORWARD,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Breakpoints");
    }

    oxide_ui::impl_as_any!();
}

/// A breakpoint's row: its file and line, the folder it's in (relative to
/// the project).
fn row_of(b: &Breakpoint, root: &Path) -> (u64, bool, String, String) {
    let file = b
        .path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let dir = b
        .path
        .parent()
        .map(|d| {
            d.strip_prefix(root)
                .unwrap_or(d)
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    // Its description before its folder (S22); a grouped one indented.
    let detail = if b.description.is_empty() {
        dir
    } else {
        format!("{} · {dir}", b.description)
    };
    let indent = if b.group.is_empty() { "" } else { "    " };
    (
        b.id,
        b.enabled,
        format!("{indent}{file}:{}", b.line + 1),
        detail,
    )
}

/// Exception breakpoints' rows' ids: from here, by index (D-476).
const EXCEPTION_ROW: u64 = 1 << 62;
/// Groups' header rows' ids (S22): from here, by index in `groups_of`.
const GROUP_ROW: u64 = 1 << 61;

/// The breakpoints' groups, by name.
fn groups_of(bps: &Breakpoints) -> Vec<String> {
    let mut g: Vec<String> = bps
        .list
        .iter()
        .filter(|b| !b.group.is_empty())
        .map(|b| b.group.clone())
        .collect();
    g.sort();
    g.dedup();
    g
}

/// The group a header row is, if it is one.
fn group_of_row(id: u64) -> Option<usize> {
    (GROUP_ROW..EXCEPTION_ROW)
        .contains(&id)
        .then(|| (id - GROUP_ROW) as usize)
}

/// The exception breakpoint a row is, if it is one.
fn exception_of(id: u64) -> Option<usize> {
    id.checked_sub(EXCEPTION_ROW).map(|i| i as usize)
}

/// The rows: line breakpoints by file then line, then the adapters'
/// exception breakpoints.
fn rows(bps: &Breakpoints, root: &Path) -> Vec<(u64, bool, String, String)> {
    let mut v: Vec<&Breakpoint> = bps.list.iter().filter(|b| !b.temporary).collect();
    // Grouped ones first, each group under its header (S22), then the
    // rest by file and line.
    v.sort_by(|a, b| {
        (a.group.is_empty(), &a.group, &a.path, a.line).cmp(&(
            b.group.is_empty(),
            &b.group,
            &b.path,
            b.line,
        ))
    });
    let groups = groups_of(bps);
    let mut out: Vec<_> = Vec::new();
    let mut last: Option<&str> = None;
    for b in v {
        if !b.group.is_empty() && last != Some(b.group.as_str()) {
            let i = groups.iter().position(|g| *g == b.group).unwrap_or(0);
            let on = bps
                .list
                .iter()
                .filter(|x| x.group == b.group)
                .any(|x| x.enabled);
            out.push((
                GROUP_ROW + i as u64,
                on,
                format!("▾ {}", b.group),
                String::new(),
            ));
        }
        last = Some(b.group.as_str());
        out.push(row_of(b, root));
    }
    // Those a setting turns on and off are on its page instead (D-635).
    out.extend(
        bps.exceptions
            .iter()
            .enumerate()
            .filter(|(_, e)| e.setting.is_none())
            .map(|(i, e)| {
                (
                    EXCEPTION_ROW + i as u64,
                    e.enabled,
                    e.label.to_string(),
                    String::new(),
                )
            }),
    );
    out
}

// ── Popup and dialog ────────────────────────────────────────────────────

struct PopupOpen {
    overlay: WidgetId,
    form: Hosted<Form>,
}

struct DialogOpen {
    overlay: WidgetId,
    list: WidgetId,
    doc: WidgetId,
    title: WidgetId,
    form: Option<Hosted<Form>>,
    shown: Option<u64>,
    rows: Vec<(u64, bool, String, String)>,
    outcome: Rc<Cell<Option<Outcome>>>,
}

/// The dialog's buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Button_ {
    Remove,
    GoTo,
    Done,
    More,
}

#[derive(Default)]
pub struct BreakpointsUi {
    draft: Draft,
    popup: Option<PopupOpen>,
    dialog: Option<DialogOpen>,
    events: Rc<RefCell<Vec<ListEvent>>>,
    buttons: Rc<RefCell<Vec<Button_>>>,
}

impl BreakpointsUi {
    /// The popup for breakpoint `id`, below `anchor` (its line).
    pub fn show_popup(&mut self, tree: &mut WidgetTree, anchor: Rect, b: &Breakpoint) {
        self.close_popup(tree);
        *self.draft.0.borrow_mut() = Some(b.clone());
        let overlay = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let pad = LengthPercentage::length(10.0);
        let column = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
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
                ..Default::default()
            }),
        );
        let file = b
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        tree.add_child(
            column,
            Label::new(format!("Line {} in {file}", b.line + 1))
                .color(theme::UI_TEXT)
                .text_style(oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(13.0)
                }),
        );
        let host = tree.add_child(column, Panel::new(Style::default()));
        let form = view::host(
            tree,
            host,
            Form {
                draft: self.draft.clone(),
                id: b.id,
                more: None,
            },
        );
        let footer = tree.add_child(
            column,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SPACE_BETWEEN,
                align_items: AlignItems::CENTER,
                ..Default::default()
            }),
        );
        let (m, d) = (self.buttons.clone(), self.buttons.clone());
        tree.add_child(
            footer,
            Button::new("More (⇧⌘F8)").on_click(move |_| m.borrow_mut().push(Button_::More)),
        );
        tree.add_child(
            footer,
            Button::new("Done")
                .default_button()
                .on_click(move |_| d.borrow_mut().push(Button_::Done)),
        );
        self.popup = Some(PopupOpen { overlay, form });
    }

    fn close_popup(&mut self, tree: &mut WidgetTree) {
        if let Some(p) = self.popup.take() {
            p.form.remove(tree);
            tree.close_overlay(p.overlay);
        }
    }

    /// View Breakpoints (⇧⌘F8): every breakpoint, `selected` first shown.
    pub fn show_dialog(&mut self, tree: &mut WidgetTree, selected: Option<u64>) {
        self.close_popup(tree);
        self.close_dialog(tree);
        let outcome: Rc<Cell<Option<Outcome>>> = Rc::default();
        let overlay = tree.show_overlay(
            Scrim {
                outcome: outcome.clone(),
                label: "Breakpoints",
            },
            Rect::default(),
            OverlayOptions {
                placement: Placement::Fill,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
                window: Default::default(),
            },
        );
        let boxed = tree.add_child(overlay, Popup { padding: 0.0 });
        let frame = tree.add_child(
            boxed,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(820.0),
                    height: Dimension::length(480.0),
                },
                ..Default::default()
            }),
        );
        let fill = |dir: FlexDirection| Style {
            flex_direction: dir,
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        };
        let hairline = |tree: &mut WidgetTree, parent: WidgetId, vertical: bool| {
            let (w, h) = if vertical {
                (Dimension::length(1.0), Dimension::percent(1.0))
            } else {
                (Dimension::percent(1.0), Dimension::length(1.0))
            };
            tree.add_child(
                parent,
                Panel::new(Style {
                    flex_shrink: 0.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: w,
                        height: h,
                    },
                    ..Default::default()
                })
                .background(oxide_ui::theme::FILL),
            );
        };
        let title_row = tree.add_child(
            frame,
            Panel::new(Style {
                flex_shrink: 0.0,
                justify_content: JustifyContent::CENTER,
                align_items: AlignItems::CENTER,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(36.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(
            title_row,
            Label::new("Breakpoints")
                .color(theme::UI_TEXT)
                .text_style(oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(13.0)
                }),
        );
        hairline(tree, frame, false);
        let body = tree.add_child(frame, Panel::new(fill(FlexDirection::Row)));
        let left = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(320.0),
                    height: Dimension::percent(1.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(4.0),
                    right: LengthPercentage::length(4.0),
                    top: LengthPercentage::length(6.0),
                    bottom: LengthPercentage::length(6.0),
                },
                ..Default::default()
            }),
        );
        let (_, list_doc) = scroll_view(tree, left, fill(FlexDirection::Column));
        let list = tree.add_child(
            list_doc,
            List {
                rows: Vec::new(),
                selected,
                events: self.events.clone(),
                shaped: Vec::new(),
            },
        );
        hairline(tree, body, true);
        let right = tree.add_child(
            body,
            Panel::new(Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(20.0),
                    right: LengthPercentage::length(20.0),
                    top: LengthPercentage::length(16.0),
                    bottom: LengthPercentage::length(16.0),
                },
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(14.0),
                },
                ..fill(FlexDirection::Column)
            }),
        );
        let title = tree.add_child(
            right,
            Label::new("")
                .color(theme::UI_TEXT)
                .text_style(oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(13.0)
                }),
        );
        let doc = tree.add_child(right, Panel::new(Style::default()));
        hairline(tree, frame, false);
        let pad = LengthPercentage::length(12.0);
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
        for (title, which) in [("Remove", Button_::Remove), ("Go to Source", Button_::GoTo)] {
            let b = self.buttons.clone();
            tree.add_child(
                footer,
                Button::new(title).on_click(move |_| b.borrow_mut().push(which)),
            );
        }
        tree.add_child(
            footer,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let b = self.buttons.clone();
        tree.add_child(
            footer,
            Button::new("Done")
                .default_button()
                .on_click(move |_| b.borrow_mut().push(Button_::Done)),
        );
        tree.set_focus(Some(list));
        self.dialog = Some(DialogOpen {
            overlay,
            list,
            doc,
            title,
            form: None,
            shown: None,
            rows: Vec::new(),
            outcome,
        });
    }

    fn close_dialog(&mut self, tree: &mut WidgetTree) {
        if let Some(d) = self.dialog.take() {
            if let Some(f) = d.form {
                f.remove(tree);
            }
            tree.close_overlay(d.overlay);
        }
    }

    #[cfg(test)]
    fn is_open(&self) -> bool {
        self.popup.is_some() || self.dialog.is_some()
    }

    /// Each frame: apply the draft, the list's and buttons' requests, keep
    /// the dialog's list and form current. Returns what the workbench
    /// should do.
    pub fn poll(&mut self, tree: &mut WidgetTree, bps: &mut Breakpoints, root: &Path) -> Vec<Ask> {
        let mut out = Vec::new();
        if let Some(p) = &self.popup
            && !tree.is_overlay(p.overlay)
        {
            let p = self.popup.take().expect("open");
            p.form.remove(tree);
        }
        // A breakpoint the draft waits for that's gone (removed, or hit
        // once): not waited for (S19).
        if let Some(d) = self.draft.0.borrow_mut().as_mut()
            && let Some(m) = d.after
            && (m == d.id || !bps.list.iter().any(|x| x.id == m))
        {
            d.after = None;
        }
        // The draft, applied as it changes.
        if let Some(d) = self.draft.0.borrow().clone()
            && let Some(b) = bps.get_mut(d.id)
            && form_fields(b) != form_fields(&d)
        {
            let old_after = b.after;
            b.enabled = d.enabled;
            b.condition = d.condition.clone();
            b.hit = d.hit.clone();
            b.log = d.log.clone();
            b.suspend = d.suspend;
            b.log_hit = d.log_hit;
            b.log_stack = d.log_stack;
            b.remove_once_hit = d.remove_once_hit;
            b.after = d.after;
            b.file_name_only = d.file_name_only;
            // The adapter re-checks it.
            b.verified = None;
            out.extend(related(bps, b_id(&self.draft), old_after));
        }
        let selected = self
            .dialog
            .as_ref()
            .and_then(|d| tree.get_mut_quiet::<List>(d.list).and_then(|l| l.selected));
        let buttons: Vec<Button_> = self.buttons.borrow_mut().drain(..).collect();
        let events: Vec<ListEvent> = self.events.borrow_mut().drain(..).collect();
        let mut remove = Vec::new();
        let mut goto = None;
        for b in buttons {
            match b {
                Button_::Done => {
                    self.close_popup(tree);
                    self.close_dialog(tree);
                }
                Button_::More => {
                    let id = self.draft.0.borrow().as_ref().map(|d| d.id);
                    self.show_dialog(tree, id);
                }
                Button_::Remove => remove.extend(selected),
                Button_::GoTo => goto = selected,
            }
        }
        for e in events {
            match e {
                // A group's header (S22): its breakpoints on, or all off.
                ListEvent::Toggle(id) if group_of_row(id).is_some() => {
                    let groups = groups_of(bps);
                    if let Some(g) = group_of_row(id).and_then(|i| groups.get(i)).cloned() {
                        let on = !bps.list.iter().filter(|b| b.group == g).any(|b| b.enabled);
                        let ids: Vec<u64> = bps
                            .list
                            .iter()
                            .filter(|b| b.group == g)
                            .map(|b| b.id)
                            .collect();
                        for id in ids {
                            let files = related(bps, id, None);
                            if let Some(b) = bps.get_mut(id) {
                                b.enabled = on;
                                b.verified = None;
                            }
                            out.extend(files);
                        }
                        if let Some(d) = &mut self.dialog {
                            d.shown = None;
                        }
                    }
                }
                ListEvent::Toggle(id) if exception_of(id).is_some() => {
                    let i = exception_of(id).unwrap_or(0);
                    let on = bps.exceptions.get(i).is_some_and(|e| !e.enabled);
                    bps.set_exception(i, on);
                    out.push(Ask::Exceptions);
                }
                ListEvent::Toggle(id) => {
                    let files = related(bps, id, None);
                    if let Some(b) = bps.get_mut(id) {
                        b.enabled = !b.enabled;
                        b.verified = None;
                        out.extend(files);
                        // The form shows it too.
                        if let Some(d) = self.draft.0.borrow_mut().as_mut()
                            && d.id == id
                        {
                            d.enabled = b.enabled;
                        }
                        if let Some(d) = &mut self.dialog {
                            d.shown = None;
                        }
                    }
                }
                ListEvent::Remove(id) => remove.push(id),
                ListEvent::Open(id) => goto = Some(id),
                ListEvent::Select(_) => {}
            }
        }
        for id in remove {
            if let Some(i) = bps.list.iter().position(|b| b.id == id) {
                let mut files = related(bps, id, None);
                let b = bps.list.remove(i);
                // Those waiting for it don't any more (S19).
                for d in &mut bps.list {
                    if d.after == Some(b.id) {
                        d.after = None;
                    }
                }
                files.dedup();
                out.extend(files);
            }
        }
        if let Some(b) = goto.and_then(|id| bps.list.iter().find(|b| b.id == id)) {
            out.push(Ask::GoTo(b.path.clone(), b.line));
            self.close_dialog(tree);
        }
        // Escape or Enter in the dialog: done.
        if let Some(d) = &self.dialog
            && d.outcome.take().is_some()
        {
            self.close_dialog(tree);
        }
        if let Some(d) = &mut self.dialog {
            let now = rows(bps, root);
            if now != d.rows {
                d.rows = now.clone();
                if let Some(l) = tree.get_mut::<List>(d.list) {
                    if l.selected.is_none_or(|s| !now.iter().any(|r| r.0 == s)) {
                        l.selected = now.first().map(|r| r.0);
                    }
                    l.set_rows(now);
                }
                tree.set_needs_layout();
            }
            let selected = tree.get_mut_quiet::<List>(d.list).and_then(|l| l.selected);
            if selected != d.shown {
                d.shown = selected;
                if let Some(f) = d.form.take() {
                    f.remove(tree);
                }
                let b = selected.and_then(|id| bps.list.iter().find(|b| b.id == id));
                let exception = selected
                    .and_then(exception_of)
                    .and_then(|i| bps.exceptions.get(i));
                let heading = b.map_or_else(
                    || match exception {
                        Some(e) => e.label.to_string(),
                        None => "No breakpoint selected".to_string(),
                    },
                    |b| {
                        let r = row_of(b, root);
                        format!("{}  {}", r.2, r.3)
                    },
                );
                if let Some(l) = tree.get_mut::<Label>(d.title) {
                    l.set_text(heading);
                }
                *self.draft.0.borrow_mut() = b.cloned();
                if let Some(b) = b {
                    d.form = Some(view::host(
                        tree,
                        d.doc,
                        Form {
                            draft: self.draft.clone(),
                            id: b.id,
                            more: Some(
                                bps.list
                                    .iter()
                                    .filter(|o| !o.temporary)
                                    .map(|o| (o.id, o.place()))
                                    .collect(),
                            ),
                        },
                    ));
                }
                tree.set_needs_layout();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popups_form_edits_the_breakpoint_and_the_dialog_lists_toggles_and_removes() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let dir = Path::new("/p");
        let mut bps = Breakpoints::default();
        let a = bps.add(&dir.join("src/b.rs"), 9, false);
        let b = bps.add(&dir.join("src/a.rs"), 4, false);
        bps.add(&dir.join("src/a.rs"), 6, true);
        let mut ui = BreakpointsUi::default();
        let bp = bps.list[0].clone();
        ui.show_popup(&mut tree, Rect::new(10.0, 10.0, 10.0, 10.0), &bp);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        view::flush(&mut tree);
        assert!(
            ui.poll(&mut tree, &mut bps, dir).is_empty(),
            "nothing changed yet"
        );
        // An edit in the form's draft is applied and resent.
        if let Some(d) = ui.draft.0.borrow_mut().as_mut() {
            d.condition = Some("count > 3".into());
        }
        assert_eq!(
            ui.poll(&mut tree, &mut bps, dir),
            [Ask::Changed(dir.join("src/b.rs"))]
        );
        assert_eq!(
            bps.get_mut(a).unwrap().condition.as_deref(),
            Some("count > 3")
        );
        // More: the dialog, by file then line, temporary ones left out.
        ui.buttons.borrow_mut().push(Button_::More);
        ui.poll(&mut tree, &mut bps, dir);
        let d = ui.dialog.as_ref().unwrap();
        let labels: Vec<&str> = d.rows.iter().map(|r| r.2.as_str()).collect();
        assert_eq!(labels, ["a.rs:5", "b.rs:10"]);
        assert!(ui.popup.is_none(), "the popup gave way");
        // Its checkbox disables; Remove removes.
        ui.events.borrow_mut().push(ListEvent::Toggle(b));
        assert_eq!(
            ui.poll(&mut tree, &mut bps, dir),
            [Ask::Changed(dir.join("src/a.rs"))]
        );
        assert!(!bps.get_mut(b).unwrap().enabled);
        ui.events.borrow_mut().push(ListEvent::Remove(b));
        ui.poll(&mut tree, &mut bps, dir);
        assert!(bps.get_mut(b).is_none());
        ui.events.borrow_mut().push(ListEvent::Open(a));
        assert_eq!(
            ui.poll(&mut tree, &mut bps, dir),
            [Ask::GoTo(dir.join("src/b.rs"), 9)]
        );
        assert!(!ui.is_open(), "Go to Source closes it");
    }

    /// An adapter's exception breakpoints are rows after the line ones;
    /// their checkbox turns them on and asks for them to be sent (D-476).
    #[test]
    fn exception_breakpoints_are_rows_to_turn_on() {
        let mut bps = Breakpoints::default();
        bps.add(Path::new("/p/a.java"), 3, false);
        bps.set_exception_filters(&[crate::language::DebugAdapter {
            force_step_into: None,
            jump: None,
            continue_threads: None,
            tune: None,
            language: "jvm",
            extensions: vec!["java"],
            adapter_id: "x",
            command: |_| String::new(),
            args: Vec::new(),
            transport: crate::language::DebugTransport::Stdio,
            exception_filters: vec![
                crate::language::ExceptionFilter {
                    id: "uncaught",
                    label: "Uncaught",
                    default: true,
                    function: None,
                    setting: None,
                },
                crate::language::ExceptionFilter {
                    id: "caught",
                    label: "Caught",
                    default: false,
                    function: None,
                    setting: None,
                },
            ],
            launch: |_| serde_json::Value::Null,
            console: None,
            attach: None,
        }]);
        let r = rows(&bps, Path::new("/p"));
        assert_eq!(
            r.iter().map(|r| (r.1, r.2.as_str())).collect::<Vec<_>>(),
            [(true, "a.java:4"), (true, "Uncaught"), (false, "Caught")]
        );
        assert_eq!(bps.exception_filters("x"), ["uncaught"]);
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut ui = BreakpointsUi::default();
        ui.show_dialog(&mut tree, None);
        ui.events.borrow_mut().push(ListEvent::Toggle(r[2].0));
        let asks = ui.poll(&mut tree, &mut bps, Path::new("/p"));
        assert!(asks.iter().any(|a| matches!(a, Ask::Exceptions)));
        assert_eq!(bps.exception_filters("x"), ["uncaught", "caught"]);
        // Saved, and kept for the adapter when it's contributed again.
        let saved = bps.exceptions_json();
        let mut again = Breakpoints::default();
        again.load_exceptions(&saved);
        again.set_exception_filters(&[]);
        assert!(again.exceptions.is_empty());
        assert_eq!(again.exceptions_json(), saved, "not forgotten");
    }

    /// An exception breakpoint standing for a function (D-613: Rust's
    /// panics) is a function breakpoint, not a filter, and turns off as
    /// the others do.
    #[test]
    fn a_function_exception_breakpoint_is_sent_as_a_function() {
        let mut bps = Breakpoints::default();
        bps.set_exception_filters(&[crate::language::DebugAdapter {
            force_step_into: None,
            jump: None,
            continue_threads: None,
            tune: None,
            language: "native",
            extensions: vec!["rs"],
            adapter_id: "lldb",
            command: |_| String::new(),
            args: Vec::new(),
            transport: crate::language::DebugTransport::Stdio,
            exception_filters: vec![crate::language::ExceptionFilter {
                id: "panic",
                label: "Break on panic",
                default: true,
                function: Some("rust_panic"),
                setting: None,
            }],
            launch: |_| serde_json::Value::Null,
            console: None,
            attach: None,
        }]);
        assert!(bps.exception_filters("lldb").is_empty());
        assert_eq!(bps.function_breakpoints("lldb"), ["rust_panic"]);
        assert_eq!(
            Breakpoints::function_breakpoints_args(&bps.function_breakpoints("lldb")),
            serde_json::json!({ "breakpoints": [{ "name": "rust_panic" }] })
        );
        bps.set_exception(0, false);
        assert!(bps.function_breakpoints("lldb").is_empty());
    }

    /// An exception breakpoint a setting turns on and off (D-635: Break
    /// on panic) has no row in View Breakpoints and follows the setting.
    #[test]
    fn a_setting_turns_an_exception_breakpoint_on_and_off() {
        let mut bps = Breakpoints::default();
        bps.set_exception_filters(&[crate::language::DebugAdapter {
            force_step_into: None,
            jump: None,
            continue_threads: None,
            tune: None,
            language: "native",
            extensions: vec!["rs"],
            adapter_id: "lldb",
            command: |_| String::new(),
            args: Vec::new(),
            transport: crate::language::DebugTransport::Stdio,
            exception_filters: vec![crate::language::ExceptionFilter {
                id: "panic",
                label: "Break on panic",
                default: true,
                function: Some("rust_panic"),
                setting: Some("x.break_on_panic"),
            }],
            launch: |_| serde_json::Value::Null,
            console: None,
            attach: None,
        }]);
        assert!(rows(&bps, Path::new("/p")).is_empty(), "no row");
        let mut s = crate::settings::Settings::new(vec![crate::settings::SettingDef::bool(
            "x.break_on_panic",
            "Break on panic",
            "Build, Execution, Deployment/Debugger/X",
            true,
        )]);
        assert!(!bps.apply_settings(&s), "on already");
        assert_eq!(bps.function_breakpoints("lldb"), ["rust_panic"]);
        s.set(
            "x.break_on_panic",
            Some(serde_json::json!(false)),
            crate::settings::Scope::Global,
        );
        assert!(bps.apply_settings(&s), "changed: sent again");
        assert!(bps.function_breakpoints("lldb").is_empty());
        assert_eq!(bps.exceptions_json(), serde_json::json!({}), "not saved");
    }
}
