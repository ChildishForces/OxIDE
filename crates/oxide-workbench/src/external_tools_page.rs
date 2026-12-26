//! Settings ▸ Tools ▸ External Tools (D-818), IntelliJ's page: the tools
//! by group, each with a checkbox (cleared: kept, but not in menus);
//! Add, Remove, Edit, Move Up, Move Down and Copy; the Create Tool and
//! Edit Tool dialog (a declarative form: name, group, description,
//! program, arguments, working directory, the advanced options and the
//! output filters), and its Insert Macro picker with the macro's value
//! where the tool would run now. Changes go to a working copy, saved by
//! Apply or OK.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::view::{
    self, Component, State, View, ViewCx, ViewExt, button, label, list_editor, text_field, toggle,
};
use oxide_ui::kit::widgets::{
    Button, Dialog, Label, ListItems, ListView, Panel, StyledRow, TextField,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, theme, vstack};

use crate::external_tools::{self, Context, DEFAULT_GROUP, Filter, MACROS, Tool};

const BODY_H: f32 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Req {
    Select(usize),
    Check(usize),
    Activate(usize),
    Add,
    Remove,
    Edit,
    Up,
    Down,
    Copy,
}

/// A row: a group's header, or a tool (its index in the working copy).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(String),
    Tool(usize),
}

#[derive(Default)]
struct Shown {
    rows: Vec<Row>,
    tools: Vec<Tool>,
}

/// The rows of `tools`: each group (by name, none first) and its tools
/// in their order.
fn rows_of(tools: &[Tool]) -> Vec<Row> {
    let mut groups = external_tools::groups(tools);
    groups.sort();
    let mut out = Vec::new();
    for g in groups {
        out.push(Row::Group(g.clone()));
        for (i, t) in tools.iter().enumerate() {
            if t.group == g {
                out.push(Row::Tool(i));
            }
        }
    }
    out
}

fn row_view(shown: &Shown, i: usize) -> StyledRow {
    match shown.rows.get(i) {
        Some(Row::Group(g)) => {
            let mine: Vec<bool> = shown
                .tools
                .iter()
                .filter(|t| t.group == *g)
                .map(|t| t.enabled)
                .collect();
            let text = if g.is_empty() {
                "(no group)".to_string()
            } else {
                g.clone()
            };
            StyledRow {
                check: Some(mine.iter().all(|e| *e)),
                mixed: mine.iter().any(|e| *e) && mine.iter().any(|e| !*e),
                spans: vec![(
                    0..text.len(),
                    SpanStyle {
                        color: theme::UI_TEXT.get(),
                        bold: true,
                        ..Default::default()
                    },
                )],
                text,
                indent: 4.0,
            }
        }
        Some(Row::Tool(t)) => {
            let Some(t) = shown.tools.get(*t) else {
                return StyledRow::default();
            };
            let text = if t.description.is_empty() {
                t.name.clone()
            } else {
                format!("{}  {}", t.name, t.description)
            };
            let name = t.name.len();
            StyledRow {
                check: Some(t.enabled),
                spans: vec![(
                    name..text.len(),
                    SpanStyle {
                        color: theme::UI_TEXT_SECONDARY.get(),
                        ..Default::default()
                    },
                )],
                text,
                indent: 24.0,
                ..Default::default()
            }
        }
        None => StyledRow::default(),
    }
}

/// The page, its working copy and the dialogs over it.
pub struct ToolsPage {
    pub working: Rc<RefCell<Vec<Tool>>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Rc<RefCell<Shown>>,
    list: WidgetId,
    buttons: Vec<WidgetId>,
    selected: Option<usize>,
    /// Where macros' values come from for the preview.
    context: Context,
    /// The Create or Edit Tool dialog: and which tool it edits (`None`:
    /// a new one).
    edit: Option<(EditTool, Option<usize>)>,
    /// The working copy differs from what's saved.
    pub changed: bool,
}

fn row(gap: f32) -> Style {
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

impl ToolsPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        working: Rc<RefCell<Vec<Tool>>>,
        context: Context,
        changed: bool,
    ) -> Self {
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        let top = tree.add_child(parent, Panel::new(row(8.0)));
        let mut buttons = Vec::new();
        for (title, req) in [
            ("Add", Req::Add),
            ("Remove", Req::Remove),
            ("Edit", Req::Edit),
            ("Move Up", Req::Up),
            ("Move Down", Req::Down),
            ("Copy", Req::Copy),
        ] {
            let p = push(&reqs);
            buttons.push(tree.add_child(top, Button::new(title).on_click(move |_| p(req))));
        }
        let body = tree.add_child(
            parent,
            Panel::new(Style {
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(BODY_H),
                },
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(1.0),
                    right: LengthPercentage::length(1.0),
                    top: LengthPercentage::length(1.0),
                    bottom: LengthPercentage::length(1.0),
                },
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .border(1.0, theme::CONTROL_BORDER)
            .clipping(),
        );
        let s = shown.clone();
        let (p, pc, pa) = (push(&reqs), push(&reqs), push(&reqs));
        let list = tree.add_child(
            body,
            ListView::styled(0, move |i| row_view(&s.borrow(), i))
                .labeled("External tools")
                .on_select(move |_, i| p(Req::Select(i)))
                .on_check(move |_, i| pc(Req::Check(i)))
                .on_activate(move |_, i| pa(Req::Activate(i)))
                .on_actions(
                    vec![
                        oxide_ui::kit::actions::DELETE_BACKWARD,
                        oxide_ui::kit::actions::DELETE_FORWARD,
                        oxide_ui::kit::actions::GENERATE,
                    ],
                    {
                        let p = push(&reqs);
                        move |_, a, _| {
                            p(if *a == oxide_ui::kit::actions::GENERATE {
                                Req::Add
                            } else {
                                Req::Remove
                            })
                        }
                    },
                ),
        );
        tree.add_child(
            parent,
            Label::new(
                "Clear a tool's checkbox to keep it without showing it in menus. Each tool is an action: give it keys in Keymap.",
            )
            .color(theme::UI_TEXT_SECONDARY),
        );
        let mut page = Self {
            working,
            reqs,
            shown,
            list,
            buttons,
            selected: None,
            context,
            edit: None,
            changed,
        };
        page.refresh(tree);
        let first_tool = page
            .shown
            .borrow()
            .rows
            .iter()
            .position(|r| matches!(r, Row::Tool(_)));
        page.select(tree, first_tool);
        page
    }

    fn refresh(&mut self, tree: &mut WidgetTree) {
        let tools = self.working.borrow().clone();
        let rows = rows_of(&tools);
        let n = rows.len();
        *self.shown.borrow_mut() = Shown { rows, tools };
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            if l.rows() != n {
                l.set_rows(n);
            }
            l.refresh();
            l.selected = self.selected.filter(|s| *s < n);
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        self.enable(tree);
    }

    fn select(&mut self, tree: &mut WidgetTree, row: Option<usize>) {
        self.selected = row;
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.selected = row;
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        self.enable(tree);
    }

    fn selected_row(&self) -> Option<Row> {
        self.shown.borrow().rows.get(self.selected?).cloned()
    }

    fn selected_tool(&self) -> Option<usize> {
        match self.selected_row()? {
            Row::Tool(i) => Some(i),
            Row::Group(_) => None,
        }
    }

    /// Remove with anything; Edit, Copy and the moves with a tool.
    fn enable(&self, tree: &mut WidgetTree) {
        let any = self.selected_row().is_some();
        let tool = self.selected_tool();
        let movable = |up: bool| {
            tool.is_some_and(|i| {
                let w = self.working.borrow();
                let g = &w[i].group;
                if up {
                    w[..i].iter().any(|t| t.group == *g)
                } else {
                    w[i + 1..].iter().any(|t| t.group == *g)
                }
            })
        };
        let on = [
            true,
            any,
            tool.is_some(),
            movable(true),
            movable(false),
            tool.is_some(),
        ];
        for (b, on) in self.buttons.iter().zip(on) {
            if let Some(w) = tree.get_mut::<Button>(*b)
                && w.set_enabled(on)
            {
                let f = tree.frame(*b);
                tree.invalidate(f);
            }
        }
    }

    fn row_of_tool(&self, i: usize) -> Option<usize> {
        self.shown
            .borrow()
            .rows
            .iter()
            .position(|r| *r == Row::Tool(i))
    }

    /// Each frame: the page's requests, and its dialog's answer.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
        let Some((d, which)) = &mut self.edit else {
            return;
        };
        let which = *which;
        let Some(answer) = d.sync(tree) else { return };
        self.edit = None;
        let Some(tool) = answer else { return };
        let at = match which {
            Some(i) => {
                self.working.borrow_mut()[i] = tool;
                i
            }
            None => {
                // After the last of its group, or at the end.
                let mut w = self.working.borrow_mut();
                let at = w
                    .iter()
                    .rposition(|t| t.group == tool.group)
                    .map_or(w.len(), |i| i + 1);
                w.insert(at, tool);
                at
            }
        };
        self.changed = true;
        self.refresh(tree);
        let r = self.row_of_tool(at);
        self.select(tree, r);
    }

    fn open_editor(&mut self, tree: &mut WidgetTree, tool: Tool, which: Option<usize>) {
        let title = if which.is_some() {
            "Edit Tool"
        } else {
            "Create Tool"
        };
        let others: Vec<(String, String)> = self
            .working
            .borrow()
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != which)
            .map(|(_, t)| (t.group.clone(), t.name.clone()))
            .collect();
        let groups = external_tools::groups(&self.working.borrow());
        self.edit = Some((
            EditTool::show(tree, title, tool, others, groups, self.context.clone()),
            which,
        ));
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        match r {
            Req::Select(i) => self.select(tree, Some(i)),
            Req::Check(i) => {
                let row = self.shown.borrow().rows.get(i).cloned();
                {
                    let mut w = self.working.borrow_mut();
                    match row {
                        Some(Row::Tool(t)) => w[t].enabled = !w[t].enabled,
                        Some(Row::Group(g)) => {
                            let all = w.iter().filter(|t| t.group == g).all(|t| t.enabled);
                            for t in w.iter_mut().filter(|t| t.group == g) {
                                t.enabled = !all;
                            }
                        }
                        None => return,
                    }
                }
                self.changed = true;
                self.refresh(tree);
            }
            Req::Activate(i) => {
                self.select(tree, Some(i));
                if self.selected_tool().is_some() {
                    self.handle(tree, Req::Edit);
                }
            }
            Req::Add => {
                let group = match self.selected_row() {
                    Some(Row::Group(g)) => g,
                    Some(Row::Tool(i)) => self.working.borrow()[i].group.clone(),
                    None => DEFAULT_GROUP.to_string(),
                };
                let tool = Tool {
                    group,
                    ..Default::default()
                };
                self.open_editor(tree, tool, None);
            }
            Req::Edit => {
                if let Some(i) = self.selected_tool() {
                    let t = self.working.borrow()[i].clone();
                    self.open_editor(tree, t, Some(i));
                }
            }
            Req::Copy => {
                // IntelliJ's: a copy, in the dialog to name it.
                if let Some(i) = self.selected_tool() {
                    let mut t = self.working.borrow()[i].clone();
                    t.name = free_name(&self.working.borrow(), &t.group, &t.name);
                    self.open_editor(tree, t, None);
                }
            }
            Req::Remove => {
                let Some(row) = self.selected_row() else {
                    return;
                };
                match row {
                    Row::Tool(i) => {
                        self.working.borrow_mut().remove(i);
                    }
                    Row::Group(g) => self.working.borrow_mut().retain(|t| t.group != g),
                }
                self.changed = true;
                let at = self.selected.unwrap_or(0);
                self.refresh(tree);
                let n = self.shown.borrow().rows.len();
                self.select(tree, (n > 0).then(|| at.min(n - 1)));
            }
            Req::Up | Req::Down => {
                let Some(i) = self.selected_tool() else {
                    return;
                };
                let j = {
                    let w = self.working.borrow();
                    let g = w[i].group.clone();
                    if r == Req::Up {
                        w[..i].iter().rposition(|t| t.group == g)
                    } else {
                        w[i + 1..]
                            .iter()
                            .position(|t| t.group == g)
                            .map(|k| i + 1 + k)
                    }
                };
                let Some(j) = j else { return };
                self.working.borrow_mut().swap(i, j);
                self.changed = true;
                self.refresh(tree);
                let r = self.row_of_tool(j);
                self.select(tree, r);
            }
        }
    }

    /// The rows as shown (tests).
    #[cfg(test)]
    pub(crate) fn rows_for_tests(&self) -> Vec<String> {
        let s = self.shown.borrow();
        (0..s.rows.len())
            .map(|i| {
                let r = row_view(&s, i);
                format!(
                    "{}{} {}",
                    if matches!(s.rows[i], Row::Tool(_)) {
                        "  "
                    } else {
                        ""
                    },
                    if r.check == Some(true) { "[x]" } else { "[ ]" },
                    r.text
                )
            })
            .collect()
    }

    /// The dialog open (tests).
    #[cfg(test)]
    pub(crate) fn dialog_for_tests(&mut self) -> Option<&mut EditTool> {
        self.edit.as_mut().map(|(d, _)| d)
    }
}

/// `name`, or with a number after it, not taken in `group`.
fn free_name(tools: &[Tool], group: &str, name: &str) -> String {
    let taken = |n: &str| tools.iter().any(|t| t.group == group && t.name == n);
    if !taken(name) {
        return name.to_string();
    }
    (1..)
        .map(|i| format!("{name} ({i})"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

// ── Create Tool / Edit Tool ─────────────────────────────────────────────

/// Which field a button acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Program,
    Arguments,
    WorkingDir,
}

impl Field {
    /// Its field's placeholder (how the dialog finds it).
    fn placeholder(self) -> &'static str {
        match self {
            Field::Program => "Program",
            Field::Arguments => "Arguments",
            Field::WorkingDir => "Working directory",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Macro(Field),
    Browse(Field),
}

/// The form's state, shared with the dialog.
#[derive(Default)]
struct FormStates {
    name: Option<State<String>>,
    group: Option<State<String>>,
    description: Option<State<String>>,
    program: Option<State<String>>,
    arguments: Option<State<String>>,
    working_dir: Option<State<String>>,
    synchronize: Option<State<bool>>,
    use_console: Option<State<bool>>,
    on_out: Option<State<bool>>,
    on_err: Option<State<bool>>,
    filters: Option<State<Vec<String>>>,
    error: Option<State<String>>,
}

#[derive(Clone)]
struct ToolForm {
    initial: Tool,
    groups: Vec<String>,
    states: Rc<RefCell<FormStates>>,
    asks: Rc<RefCell<Vec<Ask>>>,
}

impl PartialEq for ToolForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.states, &o.states)
    }
}

const LABEL_W: f32 = 130.0;
/// A field with buttons beside it; a plain one as wide as it and them.
const FIELD_W: f32 = 340.0;
const WIDE_W: f32 = 404.0;

fn caption(text: &str) -> impl View + use<> {
    label(text.to_string()).width(LABEL_W)
}

impl Component for ToolForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let t = &self.initial;
        let name = cx.state(|| t.name.clone());
        let group = cx.state(|| t.group.clone());
        let description = cx.state(|| t.description.clone());
        let program = cx.state(|| t.program.clone());
        let arguments = cx.state(|| t.arguments.clone());
        let working_dir = cx.state(|| t.working_dir.clone());
        let synchronize = cx.state(|| t.synchronize);
        let use_console = cx.state(|| t.use_console);
        let on_out = cx.state(|| t.show_on_stdout);
        let on_err = cx.state(|| t.show_on_stderr);
        let filters = cx.state(|| t.filters.iter().map(|f| f.regexp.clone()).collect());
        let error = cx.state(String::new);
        *self.states.borrow_mut() = FormStates {
            name: Some(name),
            group: Some(group),
            description: Some(description),
            program: Some(program),
            arguments: Some(arguments),
            working_dir: Some(working_dir),
            synchronize: Some(synchronize),
            use_console: Some(use_console),
            on_out: Some(on_out),
            on_err: Some(on_err),
            filters: Some(filters),
            error: Some(error),
        };
        let groups = Rc::new(self.groups.clone());
        let complete: oxide_ui::kit::widgets::Completions = Rc::new(move |word: &str| {
            groups
                .iter()
                .filter(|g| !g.is_empty() && g.to_lowercase().starts_with(&word.to_lowercase()))
                .map(|g| oxide_ui::kit::widgets::Completion {
                    item: oxide_ui::kit::widgets::PopupItem {
                        label: g.clone(),
                        ..Default::default()
                    },
                    insert: g.clone(),
                    on_pick: None,
                })
                .collect()
        });
        let ask = |a: Ask| {
            let q = self.asks.clone();
            move || q.borrow_mut().push(a)
        };
        let macro_field = |title: &'static str, f: Field, state: State<String>, browse: bool| {
            hstack![
                caption(title),
                text_field(f.placeholder(), state).width(FIELD_W),
                button("+").compact().on_click(ask(Ask::Macro(f))),
                browse.then(|| button("…").compact().on_click(ask(Ask::Browse(f)))),
            ]
            .spacing(6.0)
            .alignment(view::Alignment::Center)
        };
        let err = error.get();
        vstack![
            hstack![caption("Name:"), text_field("Name", name).width(WIDE_W)]
                .spacing(6.0)
                .alignment(view::Alignment::Center),
            hstack![
                caption("Group:"),
                text_field("Group", group)
                    .width(WIDE_W)
                    .completions(complete),
            ]
            .spacing(6.0)
            .alignment(view::Alignment::Center),
            hstack![
                caption("Description:"),
                text_field("Description", description).width(WIDE_W)
            ]
            .spacing(6.0)
            .alignment(view::Alignment::Center),
            label("Tool Settings").bold(),
            macro_field("Program:", Field::Program, program, true),
            macro_field("Arguments:", Field::Arguments, arguments, false),
            macro_field("Working directory:", Field::WorkingDir, working_dir, true),
            label("Advanced Options").bold(),
            toggle("Synchronize files after execution", synchronize),
            toggle("Open console for tool output", use_console),
            toggle("Make console active on message in stdout", on_out),
            toggle("Make console active on message in stderr", on_err),
            label("Output filters:"),
            list_editor(filters, ListItems::Text)
                .label("Output filters")
                .empty_text("No filters")
                .min_rows(2),
            vstack![
                label("Regular expressions: $FILE_PATH$, $LINE$ and $COLUMN$ in one mark a file")
                    .size(11.0)
                    .secondary(),
                label("and where in it, as in $FILE_PATH$:$LINE$:$COLUMN$.*")
                    .size(11.0)
                    .secondary(),
            ]
            .spacing(2.0),
            (!err.is_empty()).then(|| label(err).color(theme::ERROR_TEXT).wrap()),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(560.0), None)
    }
}

/// The Create Tool or Edit Tool dialog, with its Insert Macro picker.
pub struct EditTool {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: ToolForm,
    initial: Tool,
    /// Other tools' (group, name): a tool's must be its own.
    others: Vec<(String, String)>,
    context: Context,
    picker: Option<MacroPicker>,
    /// A file or folder asked for with the system's panel, and for which
    /// field.
    chosen: Rc<RefCell<Option<(Field, std::path::PathBuf)>>>,
}

impl EditTool {
    fn show(
        tree: &mut WidgetTree,
        title: &str,
        tool: Tool,
        others: Vec<(String, String)>,
        groups: Vec<String>,
        context: Context,
    ) -> Self {
        let form = ToolForm {
            initial: tool.clone(),
            groups,
            states: Rc::default(),
            asks: Rc::default(),
        };
        let f = form.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                view::hosting(tree, body, f);
                view::flush(tree);
                // The name first, as IntelliJ's (OK may be off until then).
                let mut stack = vec![body];
                while let Some(id) = stack.pop() {
                    if tree
                        .get_mut_quiet::<TextField>(id)
                        .is_some_and(|t| t.placeholder == "Name")
                    {
                        tree.set_focus(Some(id));
                        break;
                    }
                    stack.extend(tree.children(id).iter().copied());
                }
            })),
            &["OK", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            form,
            initial: tool,
            others,
            context,
            picker: None,
            chosen: Rc::default(),
        }
    }

    /// The tool as the form has it.
    fn tool(&self) -> Tool {
        let s = self.form.states.borrow();
        let text = |v: &Option<State<String>>| v.map(|v| v.get()).unwrap_or_default();
        let flag = |v: &Option<State<bool>>| v.is_some_and(|v| v.get());
        let regexps: Vec<String> = s.filters.map(|f| f.get()).unwrap_or_default();
        // Filters keep their names and descriptions where the expression
        // is the same.
        let filters = regexps
            .into_iter()
            .map(|r| {
                self.initial
                    .filters
                    .iter()
                    .find(|f| f.regexp == r)
                    .cloned()
                    .unwrap_or(Filter {
                        regexp: r,
                        ..Default::default()
                    })
            })
            .collect();
        Tool {
            name: text(&s.name).trim().to_string(),
            group: text(&s.group).trim().to_string(),
            description: text(&s.description),
            program: text(&s.program),
            arguments: text(&s.arguments),
            working_dir: text(&s.working_dir),
            synchronize: flag(&s.synchronize),
            use_console: flag(&s.use_console),
            show_on_stdout: flag(&s.on_out),
            show_on_stderr: flag(&s.on_err),
            filters,
            ..self.initial.clone()
        }
    }

    /// Why OK can't be pressed, if it can't.
    fn problem(&self, t: &Tool) -> Option<String> {
        if t.name.is_empty() {
            return Some("Specify the tool's name".into());
        }
        if t.program.trim().is_empty() {
            return Some("Specify the program to run".into());
        }
        if self
            .others
            .iter()
            .any(|(g, n)| *g == t.group && *n == t.name)
        {
            return Some(format!(
                "A tool named '{}' is already in this group",
                t.name
            ));
        }
        if let Some(bad) = t
            .filters
            .iter()
            .find(|f| external_tools::OutputFilter::compile(&f.regexp).is_none())
        {
            return Some(format!(
                "The output filter '{}' needs $FILE_PATH$ and must be a valid regular expression",
                bad.regexp
            ));
        }
        None
    }

    /// The text field for `f` in the dialog.
    fn field(&self, tree: &mut WidgetTree, f: Field) -> Option<WidgetId> {
        let mut stack = vec![self.overlay];
        while let Some(id) = stack.pop() {
            if tree
                .get_mut_quiet::<TextField>(id)
                .is_some_and(|t| t.placeholder == f.placeholder())
            {
                return Some(id);
            }
            stack.extend(tree.children(id).iter().copied());
        }
        None
    }

    /// Put `text` in field `f` at its caret (replacing its selection),
    /// as Insert Macro does; `replace`: the whole field (a chosen file).
    fn insert(&self, tree: &mut WidgetTree, f: Field, text: &str, replace: bool) {
        let Some(id) = self.field(tree, f) else {
            return;
        };
        let new = {
            let Some(w) = tree.get_mut::<TextField>(id) else {
                return;
            };
            if replace {
                w.set_text(text.to_string());
            } else {
                w.input.insert(text);
            }
            w.text().to_string()
        };
        let s = self.form.states.borrow();
        let state = match f {
            Field::Program => s.program,
            Field::Arguments => s.arguments,
            Field::WorkingDir => s.working_dir,
        };
        if let Some(st) = state {
            st.set(new);
        }
        tree.set_focus(Some(id));
    }

    /// Each frame: the tool once OK'd (`Some(None)`: cancelled).
    fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Tool>> {
        if let Some(p) = &mut self.picker
            && let Some(answer) = p.sync(tree)
        {
            let field = p.field;
            self.picker = None;
            if let Some(m) = answer {
                self.insert(tree, field, &m, false);
            }
        }
        if let Some((field, path)) = self.chosen.borrow_mut().take() {
            self.insert(tree, field, &path.display().to_string(), true);
        }
        let asks: Vec<Ask> = self.form.asks.borrow_mut().drain(..).collect();
        for a in asks {
            match a {
                Ask::Macro(f) => {
                    self.picker = Some(MacroPicker::show(tree, f, &self.context));
                }
                Ask::Browse(f) => {
                    if let Some(w) = tree.native_window() {
                        let chosen = self.chosen.clone();
                        if f == Field::Program {
                            oxide_ui::choose_files(w, "Choose", &[], move |files| {
                                if let Some(p) = files.into_iter().next() {
                                    *chosen.borrow_mut() = Some((f, p));
                                }
                            });
                        } else {
                            oxide_ui::choose_folder(w, "Choose", move |dir| {
                                if let Some(p) = dir {
                                    *chosen.borrow_mut() = Some((f, p));
                                }
                            });
                        }
                    }
                }
            }
        }
        if self.picker.is_some() {
            return None;
        }
        let tool = self.tool();
        let problem = self.problem(&tool);
        Dialog::set_default_enabled(tree, self.overlay, problem.is_none());
        let c = self.choice.take()?;
        if c == 0
            && let Some(p) = problem
        {
            if let Some(e) = self.form.states.borrow().error {
                e.set(p);
            }
            return None;
        }
        tree.close_overlay(self.overlay);
        Some((c == 0).then_some(tool))
    }

    /// Fill the form and press OK (tests).
    #[cfg(test)]
    pub(crate) fn answer_for_tests(&self, edit: impl FnOnce(&mut Tool)) {
        let mut t = self.tool();
        edit(&mut t);
        let s = self.form.states.borrow();
        let set = |v: &Option<State<String>>, x: &str| {
            if let Some(v) = v {
                v.set(x.to_string());
            }
        };
        set(&s.name, &t.name);
        set(&s.group, &t.group);
        set(&s.description, &t.description);
        set(&s.program, &t.program);
        set(&s.arguments, &t.arguments);
        set(&s.working_dir, &t.working_dir);
        if let Some(f) = s.filters {
            f.set(t.filters.iter().map(|f| f.regexp.clone()).collect());
        }
        if let Some(v) = s.synchronize {
            v.set(t.synchronize);
        }
        self.choice.set(Some(0));
    }

    /// Insert Macro… on a field, a macro chosen (tests).
    #[cfg(test)]
    pub(crate) fn insert_macro_for_tests(
        &mut self,
        tree: &mut WidgetTree,
        f: Field,
        name: &str,
    ) -> String {
        self.form.asks.borrow_mut().push(Ask::Macro(f));
        self.sync(tree);
        let p = self.picker.as_mut().expect("the picker");
        let i = MACROS.iter().position(|m| m.name == name).unwrap();
        p.select(tree, i);
        let preview = p.preview_text(tree);
        p.choice.set(Some(0));
        self.sync(tree);
        preview
    }

    /// A field's text (tests).
    #[cfg(test)]
    pub(crate) fn field_text(&self, tree: &mut WidgetTree, f: Field) -> String {
        self.field(tree, f)
            .and_then(|id| {
                tree.get_mut_quiet::<TextField>(id)
                    .map(|t| t.text().to_string())
            })
            .unwrap_or_default()
    }
}

// ── Insert Macro ────────────────────────────────────────────────────────

/// IntelliJ's Macros dialog: the macros and what they stand for, and the
/// selected one's value where the tool would run now ("Macro preview").
struct MacroPicker {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    field: Field,
    list: WidgetId,
    preview: WidgetId,
    picked: Rc<Cell<Option<usize>>>,
    activated: Rc<Cell<bool>>,
    selected: usize,
    context: Context,
}

/// A macro's preview: its value now (asking ones say they ask).
fn preview(i: usize, cx: &Context) -> String {
    let Some(m) = MACROS.get(i) else {
        return String::new();
    };
    let name = m.name.split('(').next().unwrap_or(m.name);
    if external_tools::PROMPTS.contains(&name) {
        return "(asked when the tool runs)".into();
    }
    let arg = m.name.contains('(').then_some("dir");
    external_tools::value(name, arg, cx).unwrap_or_default()
}

impl MacroPicker {
    fn show(tree: &mut WidgetTree, field: Field, context: &Context) -> Self {
        let picked: Rc<Cell<Option<usize>>> = Rc::default();
        let activated: Rc<Cell<bool>> = Rc::default();
        let ids: Rc<Cell<Option<(WidgetId, WidgetId)>>> = Rc::default();
        let (p, a, i) = (picked.clone(), activated.clone(), ids.clone());
        let first = preview(0, context);
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Macros",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: Size {
                            width: Dimension::length(680.0),
                            height: Dimension::length(300.0),
                        },
                        flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column,
                        // Inside the border, so the list doesn't paint
                        // over it.
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(1.0),
                            right: LengthPercentage::length(1.0),
                            top: LengthPercentage::length(1.0),
                            bottom: LengthPercentage::length(1.0),
                        },
                        margin: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentageAuto::length(0.0),
                            right: LengthPercentageAuto::length(0.0),
                            top: LengthPercentageAuto::length(0.0),
                            bottom: LengthPercentageAuto::length(10.0),
                        },
                        ..Default::default()
                    })
                    .border(1.0, theme::CONTROL_BORDER)
                    .clipping(),
                );
                let a2 = a.clone();
                let list = tree.add_child(
                    frame,
                    // Plain rows: the selection's colour stays readable.
                    ListView::new(MACROS.len(), |k| {
                        let m = MACROS[k];
                        format!("${}$   {}", m.name, m.description)
                    })
                    .labeled("Macros")
                    .on_select(move |_, k| p.set(Some(k)))
                    .on_activate(move |_, _| a2.set(true)),
                );
                if let Some(l) = tree.get_mut_quiet::<ListView>(list) {
                    l.selected = Some(0);
                }
                tree.set_focus(Some(list));
                let row = tree.add_child(body, Panel::new(row(8.0)));
                tree.add_child(row, Label::new("Macro preview:"));
                let preview = tree.add_child(
                    row,
                    Label::new(first.clone()).color(theme::UI_TEXT_SECONDARY),
                );
                i.set(Some((list, preview)));
            })),
            &["Insert", "Cancel"],
            0,
            1,
        );
        let (list, preview) = ids.get().unwrap_or((overlay, overlay));
        Self {
            overlay,
            choice,
            field,
            list,
            preview,
            picked,
            activated,
            selected: 0,
            context: context.clone(),
        }
    }

    fn select(&mut self, tree: &mut WidgetTree, i: usize) {
        self.selected = i;
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.selected = Some(i);
        }
        let text = preview(i, &self.context);
        if let Some(l) = tree.get_mut::<Label>(self.preview) {
            l.set_text(text);
        }
    }

    #[cfg(test)]
    fn preview_text(&self, tree: &mut WidgetTree) -> String {
        tree.get_mut_quiet::<Label>(self.preview)
            .map(|l| l.text().to_string())
            .unwrap_or_default()
    }

    /// Each frame: the macro (`$Name$`) once chosen (`Some(None)`:
    /// cancelled).
    fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<String>> {
        if let Some(i) = self.picked.take()
            && i != self.selected
        {
            self.select(tree, i);
        }
        let c = if self.activated.take() {
            Some(0)
        } else {
            self.choice.take()
        }?;
        tree.close_overlay(self.overlay);
        Some((c == 0).then(|| format!("${}$", MACROS[self.selected].name)))
    }
}
