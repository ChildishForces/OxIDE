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
    Button, Label, ListView, Panel, ScrollView, StyledRow, TextField, Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::live_templates::{
    ContextType, EVERYWHERE, LiveTemplate, UserEntry, Variable, diff, effective, enabled_in,
    from_json, to_json, variable_names,
};
use crate::settings::Settings;

/// The list's and the form's height.
const BODY_H: f32 = 480.0;

/// The group a new template goes in when none is selected (IntelliJ's
/// "user").
pub const USER_GROUP: &str = "User";

#[derive(Clone, Debug, PartialEq)]
enum Req {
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
    Default(String, String),
    Skip(String, bool),
    Context(&'static str, bool),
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
                .on_select(move |_, i| p(Req::Select(i))),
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
        };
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
        tree.add_child(self.pane, Label::new("Variables:").bold());
        self.vars = Some(tree.add_child(self.pane, Panel::new(column(4.0))));
        self.build_vars(tree);
        tree.add_child(self.pane, Label::new("Applicable in:").bold());
        self.contexts = Some(tree.add_child(self.pane, Panel::new(column(2.0))));
        self.build_contexts(tree);
        tree.set_needs_layout();
    }

    /// The variables' rows: name, expression, default value, Skip if
    /// defined.
    fn build_vars(&mut self, tree: &mut WidgetTree) {
        let (Some(boxed), Some(t)) = (self.vars, self.selected()) else {
            return;
        };
        for c in tree.children(boxed).to_vec() {
            tree.remove(c);
        }
        self.vars_for = variable_names(&t);
        if self.vars_for.is_empty() {
            tree.add_child(
                boxed,
                Label::new("No variables: write $NAME$ in the text.").color(theme::TEXT_MUTED),
            );
            tree.set_needs_layout();
            return;
        }
        for name in self.vars_for.clone() {
            let v = t
                .variables
                .iter()
                .find(|v| v.name == name)
                .cloned()
                .unwrap_or(Variable {
                    name: name.clone(),
                    always_stop: true,
                    ..Default::default()
                });
            // Its name, then its expression, default value and Skip if
            // defined.
            tree.add_child(boxed, Label::new(name.clone()).bold());
            let row = tree.add_child(boxed, Panel::new(row_style(8.0)));
            let r = self.reqs.clone();
            let n = name.clone();
            let mut e = TextField::new("Expression")
                .width(170.0)
                .on_change(move |_, s| {
                    r.borrow_mut()
                        .push(Req::Expression(n.clone(), s.to_string()))
                });
            e.set_text(v.expression.clone());
            tree.add_child(row, e);
            let r = self.reqs.clone();
            let n = name.clone();
            let mut d = TextField::new("Default value")
                .width(110.0)
                .on_change(move |_, s| r.borrow_mut().push(Req::Default(n.clone(), s.to_string())));
            d.set_text(v.default.clone());
            tree.add_child(row, d);
            let r = self.reqs.clone();
            let n = name.clone();
            tree.add_child(
                row,
                Toggle::new("Skip if defined", !v.always_stop)
                    .on_change(move |_, on| r.borrow_mut().push(Req::Skip(n.clone(), on))),
            );
        }
        tree.set_needs_layout();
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
            if self
                .selected()
                .map(|t| variable_names(&t))
                .unwrap_or_default()
                != self.vars_for
            {
                self.build_vars(tree);
            }
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
    }

    fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Select(row) => {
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
            Req::Default(n, d) => self.edit(tree, |t| var(t, &n).default = d),
            Req::Skip(n, on) => self.edit(tree, |t| var(t, &n).always_stop = !on),
            Req::Context(id, on) => {
                let types = self.types.clone();
                self.edit(tree, |t| set_context(t, id, on, &types));
                self.build_contexts(tree);
            }
        }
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
