//! Settings ▸ Editor ▸ Live Templates (D-628), IntelliJ's: every template
//! by group, searchable; Add, Duplicate, Remove and Restore Defaults; the
//! selected one's abbreviation, description, group and text, its
//! variables (expression, default value, Skip if defined) and the
//! contexts it applies in. Changes go to the Settings window's draft as
//! the user's entries (`live_templates::diff` against the built-in
//! templates), applied with Apply or OK.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect as TRect,
    Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, Dialog, Label, ListView, Panel, PopUpButton, ScrollView, StyledRow, TextField, Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::live_templates::{
    ContextType, EVERYWHERE, EXPAND_WITH_KEY, ExpandWith, LiveTemplate, UserEntry, Variable, diff,
    effective, enabled_in, from_json, parse_pasted, template_xml, to_json, variable_names,
};
use crate::settings::Settings;

/// The list's and the form's height.
const BODY_H: f32 = 480.0;

/// The group a new template goes in when none is selected (IntelliJ's
/// "user").
pub const USER_GROUP: &str = "User";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Select(usize),
    Filter(String),
    Add,
    Duplicate,
    Remove,
    Restore,
    Name(String),
    Description(String),
    Group(String),
    Expression(String, String),
    Skip(String, bool),
    Context(&'static str, bool),
    /// A row's checkbox (D-647): a template on or off, or a group's all.
    Check(usize),
    /// Options (D-647): "Expand with" (IntelliJ's order: the default,
    /// Space, Tab, Enter, None), "Reformat according to style", and the
    /// page's "By default expand with" (Tab, Enter, Space).
    ExpandWith(usize),
    Reformat(bool),
    DefaultExpand(usize),
    /// Edit Variables… and its dialog: a row moved up or down, OK.
    EditVariables,
    /// Export… and Import… (S19): a group as IntelliJ's XML file.
    Export,
    Import,
    MoveVar(usize, bool),
    /// The list's Copy, Paste and Delete (IntelliJ's `LiveTemplateTree`).
    Copy,
    Paste,
}

/// The "Expand with" choices, IntelliJ's order (D-647).
const EXPAND_CHOICES: [ExpandWith; 5] = [
    ExpandWith::Default,
    ExpandWith::Space,
    ExpandWith::Tab,
    ExpandWith::Enter,
    ExpandWith::None,
];

/// "By default expand with"'s choices.
const DEFAULT_CHOICES: [(&str, ExpandWith); 3] = [
    ("Tab", ExpandWith::Tab),
    ("Enter", ExpandWith::Enter),
    ("Space", ExpandWith::Space),
];

fn key_name(k: ExpandWith) -> &'static str {
    match k {
        ExpandWith::Tab | ExpandWith::Default => "Tab",
        ExpandWith::Enter => "Enter",
        ExpandWith::Space => "Space",
        ExpandWith::None => "None",
    }
}

/// A dialog's choice cell.
type Choice = Rc<std::cell::Cell<Option<usize>>>;

/// Edit Template Variables while it's open (D-647): its dialog, the
/// variables as edited (Tab order), and the box its rows are in.
struct VarsDialog {
    overlay: WidgetId,
    choice: Choice,
    vars: Rc<RefCell<Vec<Variable>>>,
    rows: Rc<std::cell::Cell<Option<WidgetId>>>,
}

/// A row of the list: a group's header or a template (its index).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(String),
    Template(usize),
}

#[derive(Default)]
struct Shown {
    rows: Vec<Row>,
    templates: Vec<LiveTemplate>,
}

pub struct LiveTemplatesPage {
    draft: Rc<RefCell<Settings>>,
    built_in: Vec<LiveTemplate>,
    types: Vec<ContextType>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    filter: String,
    selected: Option<usize>,
    list: WidgetId,
    pane: WidgetId,
    duplicate: WidgetId,
    remove: WidgetId,
    /// The selected template's text box and its buffer's version.
    text: Option<(WidgetId, u64)>,
    vars: Option<WidgetId>,
    contexts: Option<WidgetId>,
    /// The variables the box shows.
    vars_for: Vec<String>,
    /// The selected row is to be scrolled into view (once the list has
    /// its size).
    reveal: bool,
    /// Export's or Import's file chosen (S19): whether exporting, and it.
    chosen: Rc<RefCell<Option<(bool, std::path::PathBuf)>>>,
    /// Edit Template Variables, while open.
    vars_dialog: Option<VarsDialog>,
    /// The list's row last selected (a group's row too, for Copy and
    /// Paste).
    group_row: std::cell::Cell<Option<usize>>,
    /// What stops Apply now (D-647), for the Settings window's check: the
    /// working copy may hold what the draft can't (two by one name).
    problem_cell: Rc<RefCell<Option<String>>>,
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

/// A label `w` wide, for a form's left column.
fn caption(tree: &mut WidgetTree, parent: WidgetId, text: &str, w: f32) {
    let b = tree.add_child(
        parent,
        Panel::new(Style {
            size: Size {
                width: Dimension::length(w),
                height: Dimension::auto(),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }),
    );
    tree.add_child(b, Label::new(text));
}

impl LiveTemplatesPage {
    /// The page in `parent`, editing `draft`'s entries over `built_in`;
    /// `new` (Save as Live Template) is added and selected.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Rc<RefCell<Settings>>,
        built_in: Vec<LiveTemplate>,
        types: Vec<ContextType>,
        new: Option<LiveTemplate>,
        problem_cell: Rc<RefCell<Option<String>>>,
    ) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        // What's done to them, and the search.
        let top = tree.add_child(parent, Panel::new(row_style(8.0)));
        let mut buttons = Vec::new();
        for (title, req) in [
            ("Add", Req::Add),
            ("Duplicate", Req::Duplicate),
            ("Remove", Req::Remove),
            ("Restore Defaults", Req::Restore),
            ("Export…", Req::Export),
            ("Import…", Req::Import),
        ] {
            let p = push(&reqs);
            buttons.push(tree.add_child(top, Button::new(title).on_click(move |_| p(req.clone()))));
        }
        let p = push(&reqs);
        tree.add_child(
            parent,
            TextField::new("Search templates").on_change(move |_, t| p(Req::Filter(t.to_string()))),
        );
        let body = tree.add_child(
            parent,
            // As tall as the window shows at its size: the list and the
            // form scroll inside it.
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
                    width: Dimension::length(230.0),
                    height: Dimension::auto(),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let s = shown.clone();
        let p = push(&reqs);
        let list = tree.add_child(
            list_box,
            ListView::styled(0, move |i| row_view(&s.borrow(), i))
                .labeled("Live templates")
                .on_select(move |_, i| p(Req::Select(i)))
                .on_check({
                    let p = push(&reqs);
                    move |_, i| p(Req::Check(i))
                })
                .on_actions(
                    vec![
                        oxide_ui::kit::actions::COPY,
                        oxide_ui::kit::actions::PASTE,
                        oxide_ui::kit::actions::DELETE_BACKWARD,
                        oxide_ui::kit::actions::DELETE_FORWARD,
                    ],
                    {
                        let p = push(&reqs);
                        move |_, a, _| {
                            use oxide_ui::kit::actions::*;
                            p(if *a == COPY {
                                Req::Copy
                            } else if *a == PASTE {
                                Req::Paste
                            } else {
                                Req::Remove
                            })
                        }
                    },
                ),
        );
        // The form scrolls when it's taller than the window.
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
        // "By default expand with" (D-647), under the list as IntelliJ's.
        let foot = tree.add_child(parent, Panel::new(row_style(8.0)));
        tree.add_child(foot, Label::new("By default expand with"));
        let current = ExpandWith::from_setting(&draft.borrow().text(EXPAND_WITH_KEY));
        let p = push(&reqs);
        tree.add_child(
            foot,
            PopUpButton::new(
                DEFAULT_CHOICES.iter().map(|(n, _)| n.to_string()).collect(),
                DEFAULT_CHOICES
                    .iter()
                    .position(|(_, k)| *k == current)
                    .unwrap_or(0),
            )
            .on_change(move |_, i| p(Req::DefaultExpand(i))),
        );
        let templates = effective(&built_in, &from_json(&draft.borrow().live_templates()));
        shown.borrow_mut().templates = templates;
        let mut page = Self {
            draft,
            built_in,
            types,
            reqs,
            shown,
            filter: String::new(),
            selected: None,
            list,
            pane,
            duplicate: buttons[1],
            remove: buttons[2],
            text: None,
            vars: None,
            contexts: None,
            vars_for: Vec::new(),
            reveal: false,
            chosen: Rc::default(),
            vars_dialog: None,
            group_row: std::cell::Cell::new(None),
            problem_cell,
        };
        page.publish_problem();
        if let Some(t) = new {
            let mut t = t;
            t.name = page.unique_name(&t.group, &t.name);
            page.shown.borrow_mut().templates.push(t);
            let i = page.shown.borrow().templates.len() - 1;
            page.selected = Some(i);
            page.reveal = true;
            page.save();
        }
        page.refresh_list(tree);
        page.build_pane(tree);
        page
    }

    /// The templates as the page has them (tests).
    pub fn templates(&self) -> Vec<LiveTemplate> {
        self.shown.borrow().templates.clone()
    }

    /// The selected template (tests).
    pub fn selected(&self) -> Option<LiveTemplate> {
        let i = self.selected?;
        self.shown.borrow().templates.get(i).cloned()
    }

    /// `name`, or with a number after it, not yet used in `group`.
    fn unique_name(&self, group: &str, name: &str) -> String {
        let taken = |n: &str| {
            self.shown
                .borrow()
                .templates
                .iter()
                .any(|t| t.group == group && t.name == n)
        };
        let base = if name.is_empty() {
            "abbreviation"
        } else {
            name
        };
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base}{i}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    /// The draft gets the user's entries for what the page has.
    fn save(&self) {
        let entries: Vec<UserEntry> = diff(&self.built_in, &self.shown.borrow().templates);
        self.draft
            .borrow_mut()
            .set_live_templates(to_json(&entries));
        self.publish_problem();
    }

    fn publish_problem(&self) {
        *self.problem_cell.borrow_mut() = problem(&self.shown.borrow().templates);
    }

    /// The list's rows again: groups in order, each one's templates by
    /// abbreviation, those the search finds.
    fn refresh_list(&mut self, tree: &mut WidgetTree) {
        let words: Vec<String> = self
            .filter
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        {
            let mut s = self.shown.borrow_mut();
            let mut order: Vec<usize> = (0..s.templates.len())
                .filter(|&i| {
                    let t = &s.templates[i];
                    let hay = format!("{} {} {} {}", t.group, t.name, t.description, t.text)
                        .to_lowercase();
                    words.iter().all(|w| hay.contains(w.as_str()))
                })
                .collect();
            order.sort_by(|&a, &b| {
                let (x, y) = (&s.templates[a], &s.templates[b]);
                (x.group.to_lowercase(), &x.name).cmp(&(y.group.to_lowercase(), &y.name))
            });
            let mut rows = Vec::new();
            for i in order {
                let g = &s.templates[i].group;
                if !matches!(rows.last(), Some(Row::Template(j)) if s.templates[*j].group == *g)
                    && !matches!(rows.last(), Some(Row::Group(h)) if h == g)
                {
                    rows.push(Row::Group(g.clone()));
                }
                rows.push(Row::Template(i));
            }
            s.rows = rows;
        }
        let at = self.selected.and_then(|i| {
            self.shown
                .borrow()
                .rows
                .iter()
                .position(|r| *r == Row::Template(i))
        });
        let n = self.shown.borrow().rows.len();
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            // Rows the same in number (an edit): where it was scrolled.
            if l.rows() == n {
                l.refresh();
            } else {
                l.set_rows(n);
            }
            l.selected = at;
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        for b in [self.duplicate, self.remove] {
            if let Some(b) = tree.get_mut::<Button>(b) {
                b.set_enabled(self.selected.is_some());
            }
        }
    }

    /// The selected template's form, built again.
    fn build_pane(&mut self, tree: &mut WidgetTree) {
        for c in tree.children(self.pane).to_vec() {
            tree.remove(c);
        }
        self.text = None;
        self.vars = None;
        self.contexts = None;
        self.vars_for.clear();
        let Some(t) = self.selected() else {
            tree.add_child(
                self.pane,
                Label::new("Choose a template to change it, or Add one.").color(theme::TEXT_MUTED),
            );
            tree.set_needs_layout();
            return;
        };
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        for (title, value, make) in [
            (
                "Abbreviation:",
                t.name.clone(),
                Req::Name as fn(String) -> Req,
            ),
            ("Description:", t.description.clone(), Req::Description),
            ("Group:", t.group.clone(), Req::Group),
        ] {
            let row = tree.add_child(self.pane, Panel::new(row_style(8.0)));
            caption(tree, row, title, 96.0);
            let p = push(&self.reqs);
            let mut f = TextField::new(title.trim_end_matches(':'))
                .on_change(move |_, v| p(make(v.to_string())));
            f.set_text(value);
            let f = tree.add_child(row, f);
            if let Some(p) = tree.get_mut_quiet::<Panel>(row) {
                p.style.size.width = Dimension::percent(1.0);
            }
            let _ = f;
        }
        tree.add_child(self.pane, Label::new("Template text:"));
        let text_box = tree.add_child(
            self.pane,
            Panel::new(Style {
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(120.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .focus_frame(),
        );
        let editor = tree.add_child(
            text_box,
            EditorView::new(&t.text, None, Box::new(|_| Vec::new())).plain("$NAME$ … $END$"),
        );
        let version = tree
            .get_mut_quiet::<EditorView>(editor)
            .map_or(0, |e| e.buffer.version());
        self.text = Some((editor, version));
        tree.add_child(
            self.pane,
            Label::new("$NAME$ a variable · $END$ the end · $SELECTION$ · $$ for $")
                .color(theme::TEXT_MUTED),
        );
        // Edit Variables… (D-647), IntelliJ's: a dialog of them.
        let p = push(&self.reqs);
        let row = tree.add_child(self.pane, Panel::new(row_style(0.0)));
        let edit_vars = tree.add_child(
            row,
            Button::new("Edit Variables…").on_click(move |_| p(Req::EditVariables)),
        );
        self.vars = Some(edit_vars);
        self.vars_for = variable_names(&t);
        if let Some(b) = tree.get_mut::<Button>(edit_vars) {
            b.set_enabled(!self.vars_for.is_empty());
        }
        // Options (D-647): Expand with, Reformat according to style.
        tree.add_child(self.pane, Label::new("Options").bold());
        let row = tree.add_child(self.pane, Panel::new(row_style(8.0)));
        caption(tree, row, "Expand with", 96.0);
        let default = ExpandWith::from_setting(&self.draft.borrow().text(EXPAND_WITH_KEY));
        let p = push(&self.reqs);
        tree.add_child(
            row,
            PopUpButton::new(
                EXPAND_CHOICES
                    .iter()
                    .map(|k| match k {
                        ExpandWith::Default => format!("Default ({})", key_name(default)),
                        k => key_name(*k).to_string(),
                    })
                    .collect(),
                EXPAND_CHOICES
                    .iter()
                    .position(|k| *k == t.expand_with)
                    .unwrap_or(0),
            )
            .on_change(move |_, i| p(Req::ExpandWith(i))),
        );
        let p = push(&self.reqs);
        tree.add_child(
            self.pane,
            Toggle::new("Reformat according to style", t.reformat)
                .on_change(move |_, on| p(Req::Reformat(on))),
        );
        tree.add_child(self.pane, Label::new("Applicable in:").bold());
        self.contexts = Some(tree.add_child(self.pane, Panel::new(column(2.0))));
        self.build_contexts(tree);
        tree.set_needs_layout();
    }

    /// Edit Template Variables (D-647), IntelliJ's `EditVariableDialog`:
    /// a row per variable in Tab order (Name, Expression, Default value,
    /// Skip if defined) with ↑ and ↓ to reorder; OK keeps the changes.
    fn open_vars_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(t) = self.selected() else { return };
        let vars: Vec<Variable> = variable_names(&t)
            .into_iter()
            .map(|n| {
                t.variables
                    .iter()
                    .find(|v| v.name == n)
                    .cloned()
                    .unwrap_or(Variable {
                        name: n,
                        always_stop: true,
                        ..Default::default()
                    })
            })
            .collect();
        if vars.is_empty() {
            return;
        }
        let vars = Rc::new(RefCell::new(vars));
        let rows: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
        let r = rows.clone();
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            r.set(Some(tree.add_child(body, Panel::new(column(4.0)))));
        });
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Edit Template Variables",
            &[],
            Some(content),
            &["OK", "Cancel"],
            0,
            1,
        );
        self.vars_dialog = Some(VarsDialog {
            overlay,
            choice,
            vars,
            rows,
        });
        self.build_var_rows(tree);
    }

    /// The dialog's rows again (after a move).
    fn build_var_rows(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &self.vars_dialog else { return };
        let Some(boxed) = d.rows.get() else { return };
        for c in tree.children(boxed).to_vec() {
            tree.remove(c);
        }
        let head = tree.add_child(boxed, Panel::new(row_style(8.0)));
        for (title, w) in [
            ("Name", 90.0),
            ("Expression", 200.0),
            ("Default value", 120.0),
            ("Skip if defined", 110.0),
        ] {
            caption(tree, head, title, w);
        }
        let n = d.vars.borrow().len();
        for i in 0..n {
            let v = d.vars.borrow()[i].clone();
            let row = tree.add_child(boxed, Panel::new(row_style(8.0)));
            caption(tree, row, &v.name, 90.0);
            let vs = d.vars.clone();
            let mut e = TextField::new("Expression")
                .width(200.0)
                .on_change(move |_, s| vs.borrow_mut()[i].expression = s.to_string());
            e.set_text(v.expression.clone());
            tree.add_child(row, e);
            let vs = d.vars.clone();
            let mut f = TextField::new("Default value")
                .width(120.0)
                .on_change(move |_, s| vs.borrow_mut()[i].default = s.to_string());
            f.set_text(v.default.clone());
            tree.add_child(row, f);
            let vs = d.vars.clone();
            tree.add_child(
                row,
                Toggle::new("", !v.always_stop)
                    .on_change(move |_, on| vs.borrow_mut()[i].always_stop = !on),
            );
            for (up, title) in [(true, "↑"), (false, "↓")] {
                let r = self.reqs.clone();
                let b = tree.add_child(
                    row,
                    Button::new(title).on_click(move |_| r.borrow_mut().push(Req::MoveVar(i, up))),
                );
                let can = if up { i > 0 } else { i + 1 < n };
                if let Some(b) = tree.get_mut::<Button>(b) {
                    b.set_enabled(can);
                }
            }
        }
        tree.set_needs_layout();
    }

    /// The dialog's OK or Cancel, each frame while it's open.
    fn poll_vars_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &self.vars_dialog else { return };
        let Some(c) = d.choice.get() else {
            if !tree.is_overlay(d.overlay) {
                self.vars_dialog = None;
            }
            return;
        };
        let d = self.vars_dialog.take().expect("open");
        tree.close_overlay(d.overlay);
        if c == 0 {
            let vars = d.vars.borrow().clone();
            self.edit(tree, |t| t.variables = vars);
        }
    }

    /// A toggle per context kind, under its parent; on where the
    /// template applies.
    fn build_contexts(&mut self, tree: &mut WidgetTree) {
        let (Some(boxed), Some(t)) = (self.contexts, self.selected()) else {
            return;
        };
        for c in tree.children(boxed).to_vec() {
            tree.remove(c);
        }
        for ty in &self.types {
            let depth = depth(&self.types, ty.id);
            let row = tree.add_child(
                boxed,
                Panel::new(Style {
                    padding: TRect {
                        left: LengthPercentage::length(depth as f32 * 20.0),
                        right: LengthPercentage::length(0.0),
                        top: LengthPercentage::length(0.0),
                        bottom: LengthPercentage::length(0.0),
                    },
                    ..row_style(0.0)
                }),
            );
            let r = self.reqs.clone();
            let id = ty.id;
            tree.add_child(
                row,
                Toggle::new(ty.title, enabled_in(&t, ty.id, &self.types))
                    .on_change(move |_, on| r.borrow_mut().push(Req::Context(id, on))),
            );
        }
        tree.set_needs_layout();
    }

    /// Change the selected template; the list, the draft and (if
    /// `rebuild`) the form follow.
    fn edit(&mut self, tree: &mut WidgetTree, f: impl FnOnce(&mut LiveTemplate)) {
        let Some(i) = self.selected else { return };
        {
            let mut s = self.shown.borrow_mut();
            let Some(t) = s.templates.get_mut(i) else {
                return;
            };
            f(t);
        }
        self.save();
        self.refresh_list(tree);
    }

    /// Each frame: what the controls asked, and the text box's edits.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let chosen = self.chosen.borrow_mut().take();
        if let Some((export, path)) = chosen {
            self.file_chosen(tree, export, &path);
        }
        let f = tree.frame(self.list);
        if self.reveal && f.h > 0.0 {
            self.reveal = false;
            if let Some(l) = tree.get_mut::<ListView>(self.list)
                && let Some(row) = l.selected
            {
                use oxide_ui::kit::widgets::ROW_HEIGHT;
                let top = row as f32 * ROW_HEIGHT;
                if top < l.scroll || top + ROW_HEIGHT > l.scroll + f.h {
                    let max = (l.rows() as f32 * ROW_HEIGHT - f.h).max(0.0);
                    l.scroll = (top + ROW_HEIGHT - f.h / 2.0).clamp(0.0, max).round();
                }
            }
            tree.invalidate(f);
        }
        if let Some((editor, version)) = self.text
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && e.buffer.version() != version
        {
            let text = e.buffer.text();
            self.text = Some((editor, e.buffer.version()));
            self.edit(tree, |t| {
                t.text = text;
                // The variables follow the text: those it uses, in their
                // order, the new ones stopped at.
                let names = variable_names(t);
                let mut vars: Vec<Variable> = names
                    .iter()
                    .map(|n| {
                        t.variables
                            .iter()
                            .find(|v| v.name == *n)
                            .cloned()
                            .unwrap_or(Variable {
                                name: n.clone(),
                                always_stop: true,
                                ..Default::default()
                            })
                    })
                    .collect();
                // Keep the declared order.
                vars.sort_by_key(|v| names.iter().position(|n| *n == v.name));
                t.variables = vars;
            });
            // Edit Variables… while the text has some.
            let names = self
                .selected()
                .map(|t| variable_names(&t))
                .unwrap_or_default();
            if names != self.vars_for {
                if let Some(b) = self.vars.and_then(|b| tree.get_mut::<Button>(b)) {
                    b.set_enabled(!names.is_empty());
                }
                self.vars_for = names;
            }
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
        self.poll_vars_dialog(tree);
    }

    /// The templates Copy takes: the selected one, or a group's all.
    fn picked(&self) -> Vec<LiveTemplate> {
        let s = self.shown.borrow();
        let row = tree_row(&s, self.list_selected_row());
        match row {
            Some(Row::Group(g)) => s
                .templates
                .iter()
                .filter(|t| t.group == g)
                .cloned()
                .collect(),
            _ => self.selected().into_iter().collect(),
        }
    }

    /// The group of the selection (Paste's).
    fn selected_group(&self) -> Option<String> {
        let s = self.shown.borrow();
        match tree_row(&s, self.list_selected_row()) {
            Some(Row::Group(g)) => Some(g),
            _ => self.selected().map(|t| t.group),
        }
    }

    fn list_selected_row(&self) -> Option<usize> {
        self.group_row.get()
    }

    fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Select(row) => {
                self.group_row.set(Some(row));
                let i = match self.shown.borrow().rows.get(row) {
                    Some(Row::Template(i)) => Some(*i),
                    _ => None,
                };
                if i.is_some() && i != self.selected {
                    self.selected = i;
                    self.refresh_list(tree);
                    self.build_pane(tree);
                }
            }
            Req::Filter(f) => {
                self.filter = f;
                self.refresh_list(tree);
            }
            Req::Add | Req::Duplicate => {
                let current = self.selected();
                if r == Req::Duplicate && current.is_none() {
                    return;
                }
                let mut t = match (&r, current) {
                    (Req::Duplicate, Some(t)) => t,
                    (_, cur) => LiveTemplate {
                        group: cur.map_or_else(|| USER_GROUP.to_string(), |c| c.group),
                        contexts: [(EVERYWHERE.to_string(), true)].into(),
                        ..LiveTemplate::new_user()
                    },
                };
                t.name = self.unique_name(&t.group, &t.name);
                self.shown.borrow_mut().templates.push(t);
                self.selected = Some(self.shown.borrow().templates.len() - 1);
                self.reveal = true;
                self.save();
                self.refresh_list(tree);
                self.build_pane(tree);
            }
            Req::Remove => {
                let Some(i) = self.selected.take() else {
                    return;
                };
                self.shown.borrow_mut().templates.remove(i);
                self.save();
                self.refresh_list(tree);
                self.build_pane(tree);
            }
            Req::Restore => {
                // The built-in ones as they ship; the user's own stay.
                let own: Vec<UserEntry> = from_json(&self.draft.borrow().live_templates())
                    .into_iter()
                    .filter(|e| match e {
                        UserEntry::Template(t) => !self
                            .built_in
                            .iter()
                            .any(|b| b.group == t.group && b.name == t.name),
                        UserEntry::Removed(..) => false,
                    })
                    .collect();
                self.shown.borrow_mut().templates = effective(&self.built_in, &own);
                self.selected = None;
                self.save();
                self.refresh_list(tree);
                self.build_pane(tree);
            }
            Req::Name(n) => self.edit(tree, |t| t.name = n.trim().to_string()),
            Req::Description(d) => self.edit(tree, |t| t.description = d),
            Req::Group(g) => self.edit(tree, |t| t.group = g.trim().to_string()),
            Req::Expression(n, e) => self.edit(tree, |t| var(t, &n).expression = e),
            Req::Skip(n, on) => self.edit(tree, |t| var(t, &n).always_stop = !on),
            Req::Context(id, on) => {
                let types = self.types.clone();
                self.edit(tree, |t| set_context(t, id, on, &types));
                self.build_contexts(tree);
            }
            Req::Check(row) => {
                let target = self.shown.borrow().rows.get(row).cloned();
                {
                    let mut s = self.shown.borrow_mut();
                    match target {
                        Some(Row::Template(i)) => {
                            if let Some(t) = s.templates.get_mut(i) {
                                t.deactivated = !t.deactivated;
                            }
                        }
                        // A group's box: all on, else all off when all are.
                        Some(Row::Group(g)) => {
                            let all_on = s
                                .templates
                                .iter()
                                .filter(|t| t.group == g)
                                .all(|t| !t.deactivated);
                            for t in s.templates.iter_mut().filter(|t| t.group == g) {
                                t.deactivated = all_on;
                            }
                        }
                        None => return,
                    }
                }
                self.save();
                self.refresh_list(tree);
            }
            Req::ExpandWith(i) => {
                let k = EXPAND_CHOICES.get(i).copied().unwrap_or_default();
                self.edit(tree, |t| t.expand_with = k);
            }
            Req::Reformat(on) => self.edit(tree, |t| t.reformat = on),
            Req::DefaultExpand(i) => {
                let k = DEFAULT_CHOICES.get(i).map_or("Tab", |(n, _)| *n);
                self.draft.borrow_mut().set(
                    EXPAND_WITH_KEY,
                    Some(serde_json::Value::String(k.into())),
                    crate::settings::Scope::Global,
                );
                // "Default (…)" in the form follows.
                self.build_pane(tree);
            }
            Req::EditVariables => self.open_vars_dialog(tree),
            Req::MoveVar(i, up) => {
                if let Some(d) = &self.vars_dialog {
                    let mut v = d.vars.borrow_mut();
                    let j = if up { i.checked_sub(1) } else { Some(i + 1) };
                    if let Some(j) = j.filter(|&j| j < v.len()) {
                        v.swap(i, j);
                    }
                }
                self.build_var_rows(tree);
            }
            Req::Export | Req::Import => {
                let export = r == Req::Export;
                let chosen = self.chosen.clone();
                let name = format!(
                    "{}.xml",
                    self.selected_group()
                        .unwrap_or_else(|| USER_GROUP.to_string())
                );
                if let Some(w) = tree.native_window() {
                    if export {
                        oxide_ui::choose_save_file(w, "Export", &name, move |p| {
                            if let Some(p) = p {
                                *chosen.borrow_mut() = Some((true, p));
                            }
                        });
                    } else {
                        oxide_ui::choose_files(w, "Import", &["xml"], move |files| {
                            if let Some(p) = files.into_iter().next() {
                                *chosen.borrow_mut() = Some((false, p));
                            }
                        });
                    }
                }
            }
            Req::Copy => {
                let picked: Vec<LiveTemplate> = self.picked();
                if !picked.is_empty() {
                    let xml: Vec<String> = picked.iter().map(|t| template_xml(t, "")).collect();
                    oxide_ui::clipboard::set(xml.join("\n").trim_end());
                }
            }
            Req::Paste => {
                // Into the group selected, as IntelliJ's.
                let Some(group) = self.selected_group() else {
                    return;
                };
                let text = oxide_ui::clipboard::get().unwrap_or_default();
                let mut last = None;
                for mut t in parse_pasted(&text, &group) {
                    while self
                        .shown
                        .borrow()
                        .templates
                        .iter()
                        .any(|o| o.group == group && o.name == t.name)
                    {
                        t.name.push('1');
                    }
                    self.shown.borrow_mut().templates.push(t);
                    last = Some(self.shown.borrow().templates.len() - 1);
                }
                if last.is_some() {
                    self.selected = last;
                    self.reveal = true;
                    self.save();
                    self.refresh_list(tree);
                    self.build_pane(tree);
                }
            }
        }
    }

    /// Export… or Import…'s file (S19): the templates picked (or the
    /// selected group's) written as IntelliJ's `<templateSet>`; or a set
    /// read and added, renamed where a name's taken.
    fn file_chosen(&mut self, tree: &mut WidgetTree, export: bool, path: &std::path::Path) {
        if export {
            let mut picked = self.picked();
            if picked.is_empty()
                && let Some(g) = self.selected_group()
            {
                picked = self
                    .shown
                    .borrow()
                    .templates
                    .iter()
                    .filter(|t| t.group == g)
                    .cloned()
                    .collect();
            }
            if picked.is_empty() {
                return;
            }
            if let Err(e) = std::fs::write(path, crate::live_templates::to_xml(&picked)) {
                *self.problem_cell.borrow_mut() = Some(format!("Can't export: {e}"));
            }
            return;
        }
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let Ok(found) = crate::live_templates::parse_xml(&text) else {
            *self.problem_cell.borrow_mut() =
                Some(format!("{} isn't a live template set", path.display()));
            return;
        };
        let mut last = None;
        for mut t in found {
            while self
                .shown
                .borrow()
                .templates
                .iter()
                .any(|o| o.group == t.group && o.name == t.name)
            {
                t.name.push('1');
            }
            self.shown.borrow_mut().templates.push(t);
            last = Some(self.shown.borrow().templates.len() - 1);
        }
        if last.is_some() {
            self.selected = last;
            self.reveal = true;
            self.save();
            self.refresh_list(tree);
            self.build_pane(tree);
        }
    }

    /// What a control would ask (tests), then a frame.
    #[cfg(test)]
    pub(crate) fn ask_for_tests(&mut self, tree: &mut WidgetTree, r: Req) {
        self.reqs.borrow_mut().push(r);
        self.sync(tree);
    }

    /// How row `row` shows (tests).
    #[cfg(test)]
    pub(crate) fn row_view_for_tests(&self, row: usize) -> StyledRow {
        row_view(&self.shown.borrow(), row)
    }

    /// The list's row of a group or a template (tests).
    #[cfg(test)]
    pub(crate) fn row_for_tests(&self, group: Option<&str>, name: Option<&str>) -> Option<usize> {
        let s = self.shown.borrow();
        s.rows.iter().position(|r| match r {
            Row::Group(g) => name.is_none() && Some(g.as_str()) == group,
            Row::Template(i) => name == Some(s.templates[*i].name.as_str()),
        })
    }

    /// The Edit Template Variables dialog's choice cell and its
    /// variables (tests).
    #[cfg(test)]
    pub(crate) fn vars_dialog_for_tests(&self) -> Option<(Choice, Vec<Variable>)> {
        let d = self.vars_dialog.as_ref()?;
        Some((d.choice.clone(), d.vars.borrow().clone()))
    }

    /// Export's or Import's file chosen (tests: no native panel).
    #[cfg(test)]
    pub fn file_chosen_for_tests(
        &mut self,
        tree: &mut WidgetTree,
        export: bool,
        path: &std::path::Path,
    ) {
        self.file_chosen(tree, export, path);
    }

    /// What a control would ask (tests): the list's row, a field's text.
    pub fn select_for_tests(&mut self, tree: &mut WidgetTree, name: &str) {
        let row = {
            let s = self.shown.borrow();
            s.rows
                .iter()
                .position(|r| matches!(r, Row::Template(i) if s.templates[*i].name == name))
        };
        if let Some(row) = row {
            self.handle(tree, Req::Select(row));
        }
    }

    /// The selected template's text box (tests).
    pub fn text_box(&self) -> Option<WidgetId> {
        self.text.map(|(e, _)| e)
    }

    pub fn add_for_tests(&mut self, tree: &mut WidgetTree) {
        self.handle(tree, Req::Add);
    }

    pub fn duplicate_for_tests(&mut self, tree: &mut WidgetTree) {
        self.handle(tree, Req::Duplicate);
    }

    pub fn remove_for_tests(&mut self, tree: &mut WidgetTree) {
        self.handle(tree, Req::Remove);
    }

    pub fn restore_for_tests(&mut self, tree: &mut WidgetTree) {
        self.handle(tree, Req::Restore);
    }

    pub fn name_for_tests(&mut self, tree: &mut WidgetTree, name: &str) {
        self.handle(tree, Req::Name(name.into()));
    }

    pub fn skip_for_tests(&mut self, tree: &mut WidgetTree, var: &str, on: bool) {
        self.handle(tree, Req::Skip(var.into(), on));
    }

    pub fn expression_for_tests(&mut self, tree: &mut WidgetTree, var: &str, e: &str) {
        self.handle(tree, Req::Expression(var.into(), e.into()));
    }

    pub fn context_for_tests(&mut self, tree: &mut WidgetTree, id: &'static str, on: bool) {
        self.handle(tree, Req::Context(id, on));
    }
}

/// Row `row` of the list, if it's there.
fn tree_row(s: &Shown, row: Option<usize>) -> Option<Row> {
    s.rows.get(row?).cloned()
}

/// What stops Apply and OK on this page (D-647), IntelliJ's
/// `TemplateListPanel.apply`: in each group, an empty abbreviation, an
/// empty text, or two templates by one abbreviation.
pub fn problem(templates: &[LiveTemplate]) -> Option<String> {
    let mut groups: Vec<&str> = templates.iter().map(|t| t.group.as_str()).collect();
    groups.sort();
    groups.dedup();
    for g in groups {
        let mut names: Vec<&str> = Vec::new();
        for t in templates.iter().filter(|t| t.group == g) {
            if t.name.trim().is_empty() {
                return Some(format!(
                    "A live template with an empty abbreviation has been found in \u{2018}{g}\u{2019} group, such live templates are not allowed"
                ));
            }
            if t.text.trim().is_empty() {
                return Some(format!(
                    "A live template \u{2018}{}\u{2019} with an empty text has been found in \u{2018}{g}\u{2019} group, such live templates make no sense",
                    t.name
                ));
            }
            if names.contains(&t.name.as_str()) {
                return Some(format!(
                    "Duplicate `{}` live templates in {g} group",
                    t.name
                ));
            }
            names.push(&t.name);
        }
    }
    None
}

/// The variable `name` of `t`, made if it's missing.
fn var<'a>(t: &'a mut LiveTemplate, name: &str) -> &'a mut Variable {
    if let Some(i) = t.variables.iter().position(|v| v.name == name) {
        return &mut t.variables[i];
    }
    t.variables.push(Variable {
        name: name.to_string(),
        always_stop: true,
        ..Default::default()
    });
    t.variables.last_mut().unwrap()
}

/// How deep `id` is under `EVERYWHERE`.
fn depth(types: &[ContextType], id: &str) -> usize {
    let mut d = 0;
    let mut id = id;
    while id != EVERYWHERE && d < 16 {
        match types.iter().find(|t| t.id == id) {
            Some(t) => id = t.parent,
            None => break,
        }
        d += 1;
    }
    d
}

/// Turn kind `id` on or off for `t` (IntelliJ's tree of checkboxes): the
/// kinds under it follow it, and a setting that its parent's already
/// gives is dropped.
pub fn set_context(t: &mut LiveTemplate, id: &str, on: bool, types: &[ContextType]) {
    let under = |k: &str| {
        let mut k = k;
        for _ in 0..16 {
            match types.iter().find(|t| t.id == k) {
                Some(x) if x.id != EVERYWHERE => {
                    if x.parent == id {
                        return true;
                    }
                    k = x.parent;
                }
                _ => return false,
            }
        }
        false
    };
    t.contexts.retain(|k, _| !under(k));
    t.contexts.insert(id.to_string(), on);
    // Deepest first, so each compares with what's above it.
    let mut kinds: Vec<&ContextType> = types.iter().collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(depth(types, k.id)));
    for k in kinds {
        let Some(&v) = t.contexts.get(k.id) else {
            continue;
        };
        let above = if k.id == EVERYWHERE {
            false
        } else {
            enabled_in(t, k.parent, types)
        };
        if v == above {
            t.contexts.remove(k.id);
        }
    }
}

/// A row in the list: a group in bold, a template's abbreviation then its
/// description, muted.
fn row_view(shown: &Shown, i: usize) -> StyledRow {
    match shown.rows.get(i) {
        Some(Row::Group(g)) => StyledRow {
            check: Some(
                shown
                    .templates
                    .iter()
                    .filter(|t| t.group == *g)
                    .all(|t| !t.deactivated),
            ),
            // Some on, some off: IntelliJ's mixed box.
            mixed: {
                let on = shown
                    .templates
                    .iter()
                    .filter(|t| t.group == *g)
                    .map(|t| !t.deactivated);
                let (mut any_on, mut any_off) = (false, false);
                for o in on {
                    any_on |= o;
                    any_off |= !o;
                }
                any_on && any_off
            },
            spans: vec![(
                0..g.len(),
                SpanStyle {
                    color: theme::UI_TEXT.get(),
                    bold: true,
                    ..Default::default()
                },
            )],
            text: g.clone(),
            indent: 4.0,
        },
        Some(Row::Template(t)) => {
            let Some(t) = shown.templates.get(*t) else {
                return StyledRow::default();
            };
            let name = if t.name.is_empty() { "(none)" } else { &t.name };
            let text = format!("{name}  {}", t.description);
            StyledRow {
                spans: vec![(
                    name.len()..text.len(),
                    SpanStyle {
                        color: theme::TEXT_MUTED.get(),
                        ..Default::default()
                    },
                )],
                text,
                indent: 20.0,
                check: Some(!t.deactivated),
                mixed: false,
            }
        }
        None => StyledRow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types() -> Vec<ContextType> {
        vec![
            crate::live_templates::everywhere(),
            ContextType {
                id: "L",
                title: "L",
                parent: EVERYWHERE,
            },
            ContextType {
                id: "L_A",
                title: "A",
                parent: "L",
            },
            ContextType {
                id: "L_B",
                title: "B",
                parent: "L",
            },
        ]
    }

    /// Ticking a kind turns its children with it; unticking a child of a
    /// ticked one sets it off; a setting the parent gives is dropped.
    #[test]
    fn contexts_tick_as_a_tree() {
        let ty = types();
        let mut t = LiveTemplate::default();
        set_context(&mut t, "L_A", true, &ty);
        assert_eq!(t.contexts, [("L_A".to_string(), true)].into());
        set_context(&mut t, "L", true, &ty);
        assert_eq!(t.contexts, [("L".to_string(), true)].into(), "A follows L");
        set_context(&mut t, "L_B", false, &ty);
        assert!(enabled_in(&t, "L_A", &ty) && !enabled_in(&t, "L_B", &ty));
        set_context(&mut t, "L_B", true, &ty);
        assert_eq!(t.contexts, [("L".to_string(), true)].into());
    }
}
