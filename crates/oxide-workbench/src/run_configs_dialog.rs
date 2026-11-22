//! Edit Configurations (ADR 0010, D-172), IntelliJ's dialog: the
//! configurations on the left, grouped by type, with Add (a type to
//! choose), Remove and Copy above them; the selected one's form on the
//! right (declarative, ADR 0003): its name, whether it's stored in the
//! project, its type's fields and its environment variables. Edits go to
//! a draft; Apply and OK hand it back, Cancel drops it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::view::{
    self, AnyView, Component, Hosted, State, ViewCx, ViewExt, button, label, text_field, toggle,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, Popup, PopupItem, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;

use crate::run_configs::{ConfigField, ConfigType, FieldKind, RunConfiguration};
use crate::settings_dialog::{Outcome, Scrim};
use crate::status::Choices;

/// The dialog's edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub list: Vec<RunConfiguration>,
    /// Each entry's name before the dialog (`None`: added in it), to follow
    /// renames.
    pub original: Vec<Option<String>>,
    pub selected: Option<usize>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Draft>>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

// ── The form (declarative) ──────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct Form {
    draft: Shared,
    index: usize,
    fields: Vec<ConfigField>,
    type_name: &'static str,
}

fn titled(title: &str, control: AnyView) -> AnyView {
    oxide_ui::hstack![label(title.to_string()).width(150.0), control]
        .spacing(10.0)
        .alignment(view::Alignment::Center)
        .boxed()
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl view::View {
        let c = self.draft.0.borrow().list[self.index].clone();
        let name: State<String> = cx.state(|| c.name.clone());
        let shared: State<bool> = cx.state(|| c.shared);
        let temporary: State<bool> = cx.state(|| c.temporary);
        let env: State<String> = cx.state(|| c.env.clone());
        let texts: Vec<State<String>> = self
            .fields
            .iter()
            .map(|f| {
                let v = c
                    .values
                    .get(f.key)
                    .cloned()
                    .unwrap_or_else(|| f.default.to_string());
                cx.state(move || v)
            })
            .collect();
        let flags: Vec<State<bool>> = self
            .fields
            .iter()
            .map(|f| {
                let on = c.values.get(f.key).map_or(f.default, |v| v.as_str()) == "true";
                cx.state(move || on)
            })
            .collect();
        // The controls' values go into the draft as they change.
        {
            let mut d = self.draft.0.borrow_mut();
            let e = &mut d.list[self.index];
            e.name = name.get();
            e.shared = shared.get();
            e.temporary = temporary.get();
            e.env = env.get();
            for (i, f) in self.fields.iter().enumerate() {
                let v = match f.kind {
                    FieldKind::Toggle => flags[i].get().to_string(),
                    _ => texts[i].get(),
                };
                e.values.insert(f.key.to_string(), v);
            }
        }
        let mut items: Vec<AnyView> = vec![
            titled("Name", text_field("", name).width(380.0).boxed()),
            label(format!("Type: {}", self.type_name))
                .secondary()
                .size(12.0)
                .boxed(),
        ];
        if temporary.get() {
            items.push(
                oxide_ui::hstack![
                    label("Temporary: made by a ▶, kept until saved").secondary(),
                    button("Save").on_click(move || temporary.set(false)),
                ]
                .spacing(10.0)
                .alignment(view::Alignment::Center)
                .boxed(),
            );
        }
        items.push(
            oxide_ui::vstack![
                toggle("Store as project file", shared),
                label("In .oxide/run.toml, to share it with the project")
                    .secondary()
                    .size(12.0),
            ]
            .spacing(4.0)
            .boxed(),
        );
        for (i, f) in self.fields.iter().enumerate() {
            let control: AnyView = match &f.kind {
                FieldKind::Text => titled(f.title, text_field("", texts[i]).width(380.0).boxed()),
                FieldKind::Toggle => toggle(f.title, flags[i]).boxed(),
                FieldKind::Choice(options) => {
                    let text = texts[i];
                    let buttons: Vec<view::ButtonView> = options
                        .iter()
                        .map(|&(value, title)| {
                            let b = button(title).on_click(move || text.set(value.to_string()));
                            if text.get() == value {
                                b.default_button()
                            } else {
                                b
                            }
                        })
                        .collect();
                    titled(f.title, view::hstack(buttons).spacing(4.0).boxed())
                }
            };
            items.push(
                oxide_ui::vstack![
                    control,
                    (!f.help.is_empty()).then(|| label(f.help).secondary().size(12.0)),
                ]
                .spacing(4.0)
                .boxed(),
            );
        }
        items.push(
            oxide_ui::vstack![
                titled(
                    "Environment variables",
                    text_field("NAME=value;OTHER=value", env)
                        .width(380.0)
                        .boxed()
                ),
                label("Separated by semicolons").secondary().size(12.0),
            ]
            .spacing(4.0)
            .boxed(),
        );
        view::vstack(items).spacing(14.0).padding(16.0)
    }
}

// ── The list (imperative) ───────────────────────────────────────────────

const ROW: f32 = 24.0;

/// A list row: a type's heading, or a configuration (its draft index).
#[derive(Clone, Debug, PartialEq)]
struct ListRow {
    label: String,
    icon: Option<Icon>,
    index: Option<usize>,
    muted: bool,
}

struct ConfigList {
    rows: Vec<ListRow>,
    /// The selected configuration (draft index).
    selected: Option<usize>,
    chosen: Rc<Cell<Option<usize>>>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
}

impl ConfigList {
    fn set_rows(&mut self, rows: Vec<ListRow>) {
        self.shaped = vec![None; rows.len()];
        self.rows = rows;
    }

    fn row_of(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|r| r.index == Some(index))
    }

    fn step(&mut self, down: bool) -> Option<usize> {
        let at = self.selected.and_then(|s| self.row_of(s));
        let picks: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.rows[i].index.is_some())
            .collect();
        let next = match at {
            None => picks.first().copied(),
            Some(r) if down => picks.iter().copied().find(|&p| p > r).or(Some(r)),
            Some(r) => picks.iter().rev().copied().find(|&p| p < r).or(Some(r)),
        }?;
        self.rows[next].index
    }
}

impl Widget for ConfigList {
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
        for (i, row) in self.rows.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if y > b.y + b.h {
                break;
            }
            if row.index.is_some() && row.index == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    Color::hex(0x393b40)
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c).rounded(4.0),
                );
            }
            let indent = if row.index.is_some() { 28.0 } else { 8.0 };
            let mut x = b.x + indent;
            if let Some(icon) = &row.icon {
                cx.text
                    .paint_icon(cx.scene, icon, (x, y + (ROW - 16.0) / 2.0), 16.0, 1.0);
                x += 22.0;
            }
            let line = match &self.shaped[i] {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let color = if row.muted {
                        theme::TEXT_MUTED
                    } else {
                        theme::UI_TEXT
                    };
                    let l = cx
                        .text
                        .shape_line(&row.label, &[], color, &ui_style(13.0), s);
                    self.shaped[i] = Some((s, l.clone()));
                    l
                }
            };
            cx.scene.push_clip(Rect::new(b.x, y, b.w - 6.0, ROW));
            cx.text
                .paint_line(cx.scene, &line, (x, y + (ROW - line.height / s) / 2.0));
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                let me = cx.id();
                cx.focus(me);
                let i = ((pos.1 - cx.bounds().y) / ROW).floor();
                if i >= 0.0
                    && let Some(index) = self.rows.get(i as usize).and_then(|r| r.index)
                {
                    self.selected = Some(index);
                    self.chosen.set(Some(index));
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
        let down = if *action == actions::MOVE_DOWN {
            true
        } else if *action == actions::MOVE_UP {
            false
        } else {
            return false;
        };
        if let Some(i) = self.step(down) {
            self.selected = Some(i);
            self.chosen.set(Some(i));
            cx.set_needs_display();
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Run configurations");
    }

    oxide_ui::impl_as_any!();
}

// ── The dialog ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    Add,
    Remove,
    Copy,
}

struct Open {
    overlay: WidgetId,
    list: WidgetId,
    title: WidgetId,
    doc: WidgetId,
    add: WidgetId,
    form: Option<Hosted<Form>>,
    shown: Option<usize>,
    rows: Vec<ListRow>,
    chosen: Rc<Cell<Option<usize>>>,
    tools: Rc<RefCell<Vec<Tool>>>,
    outcome: Rc<Cell<Option<Outcome>>>,
    draft: Shared,
    types: Rc<Vec<ConfigType>>,
    add_menu: Choices<&'static str>,
}

#[derive(Default)]
pub struct RunConfigsDialog {
    open: Option<Open>,
}

/// The list's rows: a heading per type (in the types' order) with its
/// configurations under it.
fn list_rows(types: &[ConfigType], list: &[RunConfiguration]) -> Vec<ListRow> {
    let mut rows = Vec::new();
    for t in types {
        let mine: Vec<usize> = (0..list.len()).filter(|&i| list[i].kind == t.id).collect();
        if mine.is_empty() {
            continue;
        }
        rows.push(ListRow {
            label: t.name.to_string(),
            icon: t.icon.clone(),
            index: None,
            muted: false,
        });
        for i in mine {
            let c = &list[i];
            rows.push(ListRow {
                label: if c.name.is_empty() {
                    "Unnamed".into()
                } else {
                    c.name.clone()
                },
                icon: t.icon.clone(),
                index: Some(i),
                muted: c.temporary,
            });
        }
    }
    // Configurations of types no longer contributed (a profile gone).
    for (i, c) in list.iter().enumerate() {
        if !types.iter().any(|t| t.id == c.kind) {
            rows.push(ListRow {
                label: format!("{} ({}: unknown type)", c.name, c.kind),
                icon: None,
                index: Some(i),
                muted: true,
            });
        }
    }
    rows
}

impl RunConfigsDialog {
    /// Open it with a draft of `list`, `selected` selected.
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        list: &[RunConfiguration],
        selected: Option<&str>,
        types: Rc<Vec<ConfigType>>,
    ) {
        self.close(tree);
        let outcome: Rc<Cell<Option<Outcome>>> = Rc::default();
        let overlay = tree.show_overlay(
            Scrim {
                outcome: outcome.clone(),
                label: "Run/Debug Configurations",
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
        let frame = tree.add_child(
            boxed,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(900.0),
                    height: Dimension::length(580.0),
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
        let body = tree.add_child(frame, Panel::new(fill(FlexDirection::Row)));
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
                    width: Dimension::length(270.0),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .background(theme::POPUP),
        );
        let bar = tree.add_child(
            left,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(4.0),
                    height: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        let tools: Rc<RefCell<Vec<Tool>>> = Rc::default();
        let mut add = None;
        for (title, tool) in [("+", Tool::Add), ("−", Tool::Remove), ("Copy", Tool::Copy)] {
            let t = tools.clone();
            let id = tree.add_child(
                bar,
                Button::new(title).on_click(move |_| t.borrow_mut().push(tool)),
            );
            if tool == Tool::Add {
                add = Some(id);
            }
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let (_, list_doc) = scroll_view(tree, left, fill(FlexDirection::Column));
        let list_id = tree.add_child(
            list_doc,
            ConfigList {
                rows: Vec::new(),
                selected: None,
                chosen: chosen.clone(),
                shaped: Vec::new(),
            },
        );
        let right = tree.add_child(
            body,
            Panel::new(fill(FlexDirection::Column)).background(theme::BG),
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
        let host = tree.add_child(right, Panel::new(fill(FlexDirection::Column)));
        let (_, doc) = scroll_view(tree, host, Style::default());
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
        let draft = Draft {
            list: list.to_vec(),
            original: list.iter().map(|c| Some(c.name.clone())).collect(),
            selected: selected
                .and_then(|n| list.iter().position(|c| c.name == n))
                .or((!list.is_empty()).then_some(0)),
        };
        tree.set_focus(Some(list_id));
        self.open = Some(Open {
            overlay,
            list: list_id,
            title,
            doc,
            add: add.expect("an Add button"),
            form: None,
            shown: None,
            rows: Vec::new(),
            chosen,
            tools,
            outcome,
            draft: Shared(Rc::new(RefCell::new(draft))),
            types,
            add_menu: Choices::default(),
        });
        // The list and the form straight away.
        self.poll(tree);
    }

    /// The draft (for the workbench to apply).
    pub fn draft(&self) -> Option<Draft> {
        self.open.as_ref().map(|o| o.draft.0.borrow().clone())
    }

    /// Each frame: Add/Remove/Copy, the list and the form; returns how it
    /// ended (once).
    pub fn poll(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let o = self.open.as_mut()?;
        // Add, Remove, Copy.
        let tools: Vec<Tool> = o.tools.borrow_mut().drain(..).collect();
        for t in tools {
            let mut d = o.draft.0.borrow_mut();
            match t {
                Tool::Add => {
                    let anchor = tree.frame(o.add);
                    let rows = o
                        .types
                        .iter()
                        .map(|t| {
                            (
                                PopupItem {
                                    label: t.name.to_string(),
                                    icon: t.icon.clone(),
                                    ..Default::default()
                                },
                                t.id,
                            )
                        })
                        .collect();
                    drop(d);
                    o.add_menu
                        .show_items(tree, anchor, rows, Some(0), Placement::Below);
                }
                Tool::Remove => {
                    if let Some(i) = d.selected.filter(|&i| i < d.list.len()) {
                        d.list.remove(i);
                        d.original.remove(i);
                        d.selected = if d.list.is_empty() {
                            None
                        } else {
                            Some(i.min(d.list.len() - 1))
                        };
                        o.shown = None;
                    }
                }
                Tool::Copy => {
                    if let Some(i) = d.selected.filter(|&i| i < d.list.len()) {
                        let mut c = d.list[i].clone();
                        c.name = unique(&d.list, &c.name);
                        c.temporary = false;
                        d.list.insert(i + 1, c);
                        d.original.insert(i + 1, None);
                        d.selected = Some(i + 1);
                    }
                }
            }
        }
        if let Some(id) = o.add_menu.chosen(tree)
            && let Some(t) = o.types.iter().find(|t| t.id == id)
        {
            let mut d = o.draft.0.borrow_mut();
            let name = unique(&d.list, "Unnamed");
            d.list.push(RunConfiguration {
                name,
                kind: t.id.to_string(),
                values: t.defaults(),
                env: String::new(),
                shared: false,
                temporary: false,
            });
            d.original.push(None);
            d.selected = Some(d.list.len() - 1);
        }
        if let Some(i) = o.chosen.take() {
            o.draft.0.borrow_mut().selected = Some(i);
        }
        // The list follows the draft (names, order, temporary ones).
        let (rows, selected) = {
            let d = o.draft.0.borrow();
            (list_rows(&o.types, &d.list), d.selected)
        };
        if rows != o.rows {
            o.rows = rows.clone();
            if let Some(l) = tree.get_mut::<ConfigList>(o.list) {
                l.set_rows(rows);
            }
            tree.set_needs_layout();
        }
        if let Some(l) = tree.get_mut_quiet::<ConfigList>(o.list)
            && l.selected != selected
        {
            l.selected = selected;
            let f = tree.frame(o.list);
            tree.invalidate(f);
        }
        // The form, rebuilt when another configuration is selected.
        if selected != o.shown {
            o.shown = selected;
            if let Some(f) = o.form.take() {
                f.remove(tree);
            }
            let kind = selected.and_then(|i| {
                let d = o.draft.0.borrow();
                let k = d.list.get(i)?.kind.clone();
                o.types.iter().find(|t| t.id == k)
            });
            if let (Some(i), Some(t)) = (selected, kind) {
                o.form = Some(view::host(
                    tree,
                    o.doc,
                    Form {
                        draft: o.draft.clone(),
                        index: i,
                        fields: t.fields.clone(),
                        type_name: t.name,
                    },
                ));
            }
            tree.set_needs_layout();
        }
        let heading = {
            let d = o.draft.0.borrow();
            match selected.and_then(|i| d.list.get(i)) {
                Some(c) if c.name.is_empty() => "Unnamed".to_string(),
                Some(c) => c.name.clone(),
                None if d.list.is_empty() => {
                    "No configurations: add one with +, or use a ▶ in the gutter".into()
                }
                None => String::new(),
            }
        };
        if tree
            .get_mut_quiet::<Label>(o.title)
            .is_some_and(|l| l.text() != heading)
            && let Some(l) = tree.get_mut::<Label>(o.title)
        {
            l.set_text(heading);
        }
        o.outcome.take()
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(mut o) = self.open.take() {
            o.add_menu.close(tree);
            if let Some(f) = o.form {
                f.remove(tree);
            }
            tree.close_overlay(o.overlay);
        }
    }
}

/// `base`, or `base (2)`… if another in `list` has it.
fn unique(list: &[RunConfiguration], base: &str) -> String {
    let taken = |n: &str| list.iter().any(|c| c.name == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base} ({i})"))
        .find(|n| !taken(n))
        .expect("a free name")
}

/// The draft made consistent for keeping: every name non-empty and
/// unique (later duplicates numbered).
pub fn tidy(list: &mut [RunConfiguration]) {
    for i in 0..list.len() {
        let mut name = list[i].name.trim().to_string();
        if name.is_empty() {
            name = "Unnamed".into();
        }
        list[i].name = unique(&list[..i], &name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_configs::program_type;

    fn config(name: &str, kind: &str, temporary: bool) -> RunConfiguration {
        RunConfiguration {
            name: name.into(),
            kind: kind.into(),
            values: Default::default(),
            env: String::new(),
            shared: false,
            temporary,
        }
    }

    #[test]
    fn the_list_groups_by_type_and_names_are_tidied() {
        let types = vec![program_type()];
        let list = vec![
            config("a", "program", false),
            config("gone", "old", false),
            config("t", "program", true),
        ];
        let rows = list_rows(&types, &list);
        let labels: Vec<(&str, Option<usize>, bool)> = rows
            .iter()
            .map(|r| (r.label.as_str(), r.index, r.muted))
            .collect();
        assert_eq!(
            labels,
            [
                ("Program", None, false),
                ("a", Some(0), false),
                ("t", Some(2), true),
                ("gone (old: unknown type)", Some(1), true),
            ]
        );
        let mut l = vec![
            config("x", "program", false),
            config(" ", "program", false),
            config("x", "program", false),
        ];
        tidy(&mut l);
        let names: Vec<&str> = l.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["x", "Unnamed", "x (2)"]);
    }

    #[test]
    fn the_dialog_adds_copies_removes_and_edits_into_the_draft() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let types = Rc::new(vec![program_type()]);
        let mut d = RunConfigsDialog::default();
        d.show(
            &mut tree,
            &[config("Serve", "program", false)],
            Some("Serve"),
            types,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        view::flush(&mut tree);
        assert_eq!(d.draft().unwrap().selected, Some(0));
        // Copy, then remove the copy.
        d.open.as_ref().unwrap().tools.borrow_mut().push(Tool::Copy);
        d.poll(&mut tree);
        let names = |d: &RunConfigsDialog| -> Vec<String> {
            d.draft()
                .unwrap()
                .list
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        assert_eq!(names(&d), ["Serve", "Serve (2)"]);
        assert_eq!(d.draft().unwrap().original, [Some("Serve".into()), None]);
        d.open
            .as_ref()
            .unwrap()
            .tools
            .borrow_mut()
            .push(Tool::Remove);
        d.poll(&mut tree);
        assert_eq!(names(&d), ["Serve"]);
        // The form writes its defaults (and edits) into the draft.
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        view::flush(&mut tree);
        d.poll(&mut tree);
        let c = &d.draft().unwrap().list[0];
        assert_eq!(c.values.get("program").map(String::as_str), Some(""));
        assert!(c.values.contains_key("args"));
        // Cancel.
        d.open.as_ref().unwrap().outcome.set(Some(Outcome::Cancel));
        assert_eq!(d.poll(&mut tree), Some(Outcome::Cancel));
        d.close(&mut tree);
        assert!(tree.overlays().is_empty());
    }
}
