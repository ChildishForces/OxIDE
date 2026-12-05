//! Run/Debug Configurations (ADR 0010, D-172, D-173), IntelliJ's dialog.
//! On the left, a toolbar (Add, Remove, Copy, Move Up, Move Down) over the
//! configurations in a tree, a group per type. On the right, the selected
//! configuration's form (declarative, ADR 0003) in two columns, labels
//! then fields:
//! - its name with "Store as project file";
//! - a heading with its type, then the type's fields (help under them);
//! - environment variables and, when it can be debugged, the debug
//!   adapter;
//! - the command line it runs.
//!
//! Below: Run and Debug on the left (apply, then run or debug the selected
//! one), Cancel, Apply (once something changed) and OK on the right. Edits
//! go to a draft; Cancel or Escape drop it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::view::{
    self, AnyView, Component, Hosted, State, ViewCx, ViewExt, button, divider, label, picker,
    text_field, toggle,
};
use oxide_ui::kit::widgets::{
    Button, IconBar, Label, Panel, Popup, PopupItem, scroll_view, ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;

use crate::run_configs::{
    ADAPTER, BeforeLaunch, COMPOUND, ConfigField, ConfigType, FieldKind, PIPELINE, RunConfigs,
    RunConfiguration, join_args,
};
use crate::settings_dialog::{self, Scrim};
use crate::status::Choices;

/// How the dialog ended (or was asked to apply).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Apply,
    Cancel,
    /// Apply, close, and run (or debug) the selected configuration.
    Run,
    Debug,
}

/// The dialog's edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub list: Vec<RunConfiguration>,
    /// Each entry's name before the dialog (`None`: added in it), to follow
    /// renames.
    pub original: Vec<Option<String>>,
    pub selected: Option<usize>,
    /// Every type's template (S22, IntelliJ's Edit configuration
    /// templates), and the one shown instead of a configuration.
    pub templates: Vec<RunConfiguration>,
    pub template: Option<usize>,
}

impl Draft {
    /// The configuration, or the template, a form edits.
    fn entry(&mut self, index: usize, template: bool) -> &mut RunConfiguration {
        if template {
            &mut self.templates[index]
        } else {
            &mut self.list[index]
        }
    }
}

/// The tree's group of templates (S22).
const TEMPLATES: &str = "\u{1}templates";

#[derive(Clone)]
struct Shared(Rc<RefCell<Draft>>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the form needs besides the draft: the types (for the command
/// line), the project, and the debug adapters by language.
#[derive(Clone)]
struct Context {
    types: Rc<Vec<ConfigType>>,
    root: PathBuf,
    /// (language, adapter id).
    adapters: Rc<Vec<(&'static str, &'static str)>>,
    /// A profile builds the project: Build Project can be a step (D-637).
    project_builds: bool,
}

impl PartialEq for Context {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.types, &other.types)
            && self.root == other.root
            && Rc::ptr_eq(&self.adapters, &other.adapters)
            && self.project_builds == other.project_builds
    }
}

// ── The form (declarative) ──────────────────────────────────────────────

/// The label column's width, the fields', and the gap between.
const LABEL_W: f32 = 140.0;
const GAP: f32 = 12.0;
const FIELD_W: f32 = 420.0;
const FORM_W: f32 = LABEL_W + GAP + FIELD_W;

#[derive(Clone, PartialEq)]
struct Form {
    draft: Shared,
    index: usize,
    /// A type's template (S22), not a configuration.
    template: bool,
    cx: Context,
}

/// A row: its label in the label column, then the control.
fn row(title: &str, control: AnyView) -> AnyView {
    oxide_ui::hstack![label(title.to_string()).width(LABEL_W), control]
        .spacing(GAP)
        .alignment(view::Alignment::Center)
        .boxed()
}

/// Help under a field, in the field column.
fn help(text: impl Into<String>) -> AnyView {
    oxide_ui::hstack![label("").width(LABEL_W), label(text).secondary().size(12.0)]
        .spacing(GAP)
        .boxed()
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl view::View {
        let c = self
            .draft
            .0
            .borrow_mut()
            .entry(self.index, self.template)
            .clone();
        let kind = self.cx.types.iter().find(|t| t.id == c.kind);
        let fields: Vec<ConfigField> = kind.map(|t| t.fields.clone()).unwrap_or_default();
        let name: State<String> = cx.state(|| c.name.clone());
        let shared: State<bool> = cx.state(|| c.shared);
        let temporary: State<bool> = cx.state(|| c.temporary);
        let env: State<String> = cx.state(|| c.env.clone());
        let adapter: State<String> =
            cx.state(|| c.values.get(ADAPTER).cloned().unwrap_or_default());
        // Its folder in the tree (S19).
        let folder: State<String> = cx.state(|| {
            crate::run_configs::tree_folder(&c)
                .unwrap_or("")
                .to_string()
        });
        // Before launch (D-615): bumped when the list changes (its rows
        // read the draft), the step to add, and a command's text.
        let steps_changed: State<u32> = cx.state(|| 0);
        let add_step: State<String> = cx.state(String::new);
        let add_command: State<String> = cx.state(String::new);
        // A step refused (D-637: a cycle), said under the list.
        let step_warning: State<String> = cx.state(String::new);
        // IntelliJ's launch options (D-637).
        let show_page: State<bool> = cx.state(|| c.options.show_page);
        let activate: State<bool> = cx.state(|| c.options.activate);
        let focus: State<bool> = cx.state(|| c.options.focus);
        let parallel: State<bool> = cx.state(|| c.options.parallel);
        // A compound's configuration to add (D-617).
        let add_member: State<String> = cx.state(String::new);
        let _ = steps_changed.get();
        let compound = c.kind == COMPOUND;
        let texts: Vec<State<String>> = fields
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
        let pipeline = c.kind == PIPELINE;
        let flags: Vec<State<bool>> = fields
            .iter()
            .map(|f| {
                let on = c.values.get(f.key).map_or(f.default, |v| v.as_str()) == "true";
                cx.state(move || on)
            })
            .collect();
        // A pipeline's steps (D-1057, D-1059, D-1061): how many, then each
        // one's fields and whether its section is open, plus a spare that
        // Add Step resets and takes. Made last, so more steps only add
        // hooks at the end; a slot reused after a removal is set before
        // it shows.
        let initial = crate::run_configs::pipeline_steps(&c.values);
        let step_count: State<usize> = {
            let n = initial.len();
            cx.state(move || n)
        };
        let step_rows: Vec<StepFields> = (0..=step_count.get())
            .map(|k| StepFields::new(cx, initial.get(k).cloned().unwrap_or_default()))
            .collect();
        let debuggable = kind.is_some_and(|t| t.debug.is_some());
        // The controls' values go into the draft as they change.
        let now = {
            let mut d = self.draft.0.borrow_mut();
            let e = d.entry(self.index, self.template);
            e.name = name.get();
            e.shared = shared.get();
            e.temporary = temporary.get();
            e.env = env.get();
            e.options = crate::run_configs::LaunchOptions {
                show_page: show_page.get(),
                activate: activate.get(),
                focus: focus.get(),
                parallel: parallel.get(),
            };
            for (i, f) in fields.iter().enumerate() {
                let v = match f.kind {
                    FieldKind::Toggle => flags[i].get().to_string(),
                    // Edited in the draft itself (its rows' buttons).
                    FieldKind::Configurations => continue,
                    FieldKind::Steps => crate::run_configs::steps_value(
                        &step_rows[..step_count.get()]
                            .iter()
                            .map(StepFields::step)
                            .collect::<Vec<_>>(),
                    ),
                    _ => texts[i].get(),
                };
                e.values.insert(f.key.to_string(), v);
            }
            if debuggable {
                e.values.insert(ADAPTER.to_string(), adapter.get());
            }
            let f = folder.get().trim().to_string();
            if f.is_empty() {
                e.values.remove(crate::run_configs::FOLDER);
            } else {
                e.values.insert(crate::run_configs::FOLDER.to_string(), f);
            }
            e.clone()
        };
        let mut items: Vec<AnyView> = Vec::new();
        // A note on where it came from.
        if c.detected {
            items.push(
                label("Detected from the project. Changes are saved as a user configuration that overrides it.")
                    .secondary()
                    .size(12.0)
                    .boxed(),
            );
        }
        if temporary.get() {
            items.push(
                oxide_ui::hstack![
                    label("Made from a ▶ in the gutter; temporary until saved.")
                        .secondary()
                        .size(12.0),
                    button("Save").on_click(move || temporary.set(false)),
                ]
                .spacing(10.0)
                .alignment(view::Alignment::Center)
                .boxed(),
            );
        }
        if self.template {
            // A template (S22): what new configurations of its type
            // start from.
            items.push(
                label(format!(
                    "Template: new {} configurations start from these values, made with + or from a ▶ in the gutter. Existing ones keep theirs.",
                    kind.map_or(c.kind.as_str(), |t| t.name)
                ))
                .secondary()
                .size(12.0)
                .boxed(),
            );
        } else {
            items.push(
                oxide_ui::hstack![
                    label("Name").width(LABEL_W),
                    text_field("", name).width(FIELD_W - 180.0),
                    toggle("Store as project file", shared),
                ]
                .spacing(GAP)
                .alignment(view::Alignment::Center)
                .boxed(),
            );
            items.push(row(
                "Folder",
                text_field("None: directly under its type", folder)
                    .width(FIELD_W - 180.0)
                    .boxed(),
            ));
        }
        items.push(divider().boxed());
        items.push(
            label(kind.map_or(c.kind.as_str(), |t| t.name).to_string())
                .bold()
                .boxed(),
        );
        for (i, f) in fields.iter().enumerate() {
            match &f.kind {
                FieldKind::Text => items.push(row(
                    f.title,
                    text_field(f.placeholder, texts[i]).width(FIELD_W).boxed(),
                )),
                FieldKind::Toggle => items.push(
                    oxide_ui::hstack![label("").width(LABEL_W), toggle(f.title, flags[i])]
                        .spacing(GAP)
                        .boxed(),
                ),
                FieldKind::Configurations => {
                    items.extend(self.members(&c, f, (steps_changed, add_member)))
                }
                FieldKind::Steps => items.extend(steps_editor(f, step_count, &step_rows)),
                FieldKind::Choice(options) => items.push(row(
                    f.title,
                    picker(
                        options
                            .iter()
                            .map(|(v, t)| (v.to_string(), t.to_string()))
                            .collect(),
                        texts[i],
                    )
                    .width(FIELD_W)
                    .boxed(),
                )),
            }
            if !f.help.is_empty() {
                items.push(help(f.help));
            }
        }
        // IntelliJ's Modify options ▸ Operating System (D-637); a
        // pipeline is a build, one at a time.
        if !compound && !pipeline {
            items.push(
                oxide_ui::hstack![
                    label("").width(LABEL_W),
                    toggle("Allow multiple instances", parallel)
                ]
                .spacing(GAP)
                .boxed(),
            );
            items.push(help(
                "Running it while it runs opens another Run tab instead of stopping it.",
            ));
        }
        // A compound has no environment, steps or command of its own.
        if compound {
            return view::vstack(items).spacing(12.0).padding(20.0);
        }
        items.push(row(
            "Environment variables",
            text_field("", env).width(FIELD_W).boxed(),
        ));
        items.push(help(
            "Separate variables with semicolons: VAR=value; VAR1=value1",
        ));
        if debuggable {
            let language = kind.and_then(|t| t.language());
            let mut options: Vec<(String, String)> = self
                .cx
                .adapters
                .iter()
                .filter(|(l, _)| Some(*l) == language)
                .map(|(_, id)| (id.to_string(), id.to_string()))
                .collect();
            if let Some(first) = options.first().cloned() {
                // Empty: the language's first adapter.
                options.insert(0, (String::new(), format!("Default ({})", first.1)));
            } else {
                options.push((String::new(), "None installed".into()));
            }
            items.push(row(
                "Debug adapter",
                picker(options, adapter).width(FIELD_W).boxed(),
            ));
        }
        items.extend(self.before_launch(
            &c,
            kind,
            (steps_changed, add_step, add_command, step_warning),
        ));
        // IntelliJ's Before Launch options (D-637); a pipeline's output
        // goes to the Build window, not the Run window.
        let mut options = vec![
            ("Open run/debug tool window when started", activate),
            ("Focus run/debug tool window when started", focus),
            (
                "Show the run/debug configuration settings before start",
                show_page,
            ),
        ];
        if pipeline {
            options.drain(..2);
        }
        for (title, state) in options {
            items.push(
                oxide_ui::hstack![label("").width(LABEL_W), toggle(title, state)]
                    .spacing(GAP)
                    .boxed(),
            );
        }
        // The command line it runs (or why it can't).
        let configs = RunConfigs {
            types: self.cx.types.clone(),
            root: self.cx.root.clone(),
            ..Default::default()
        };
        // A pipeline's: each step's (D-1057).
        let (heading, shown, ok) = if pipeline {
            match configs.build_command(&self.cx.root, &now) {
                Ok(b) => (
                    "Steps",
                    b.steps
                        .iter()
                        .enumerate()
                        .map(|(k, st)| {
                            let mut all = vec![st.config.program.clone()];
                            all.extend(st.config.args.iter().cloned());
                            format!("{}. {}: {}", k + 1, st.title, join_args(&all))
                        })
                        .collect(),
                    true,
                ),
                Err(e) => ("Steps", vec![e], false),
            }
        } else {
            match configs.command(&self.cx.root, &now) {
                Ok(cmd) => {
                    let mut all = vec![cmd.program.clone()];
                    all.extend(cmd.args.iter().cloned());
                    ("Command line", vec![join_args(&all)], true)
                }
                Err(e) => ("Command line", vec![e], false),
            }
        };
        let mut lines: Vec<AnyView> = vec![label(heading).secondary().size(12.0).boxed()];
        for line in &shown {
            for l in wrap(line, COMMAND_COLUMNS) {
                lines.push(if ok {
                    label(l).mono().size(12.0).boxed()
                } else {
                    label(l).size(12.0).color(oxide_ui::theme::ERROR).boxed()
                });
            }
        }
        items.push(
            view::vstack(lines)
                .spacing(4.0)
                .padding(10.0)
                .frame(Some(FORM_W), None)
                .background(oxide_ui::theme::FILL_CONTROL)
                .rounded(6.0)
                .boxed(),
        );
        view::vstack(items).spacing(12.0).padding(20.0)
    }
}

/// A pipeline step's fields in the form (D-1061), and whether its
/// section is open. `Copy`: the buttons' closures take them.
#[derive(Clone, Copy)]
struct StepFields {
    name: State<String>,
    command: State<String>,
    cwd: State<String>,
    env: State<String>,
    continue_on_failure: State<bool>,
    enabled: State<bool>,
    open: State<bool>,
}

impl StepFields {
    /// Its state hooks, made from `s` the first time.
    fn new(cx: &mut ViewCx, s: crate::run_configs::PipelineStep) -> Self {
        let crate::run_configs::PipelineStep {
            name,
            command,
            cwd,
            env,
            continue_on_failure,
            enabled,
        } = s;
        Self {
            name: cx.state(move || name),
            command: cx.state(move || command),
            cwd: cx.state(move || cwd),
            env: cx.state(move || env),
            continue_on_failure: cx.state(move || continue_on_failure),
            enabled: cx.state(move || enabled),
            open: cx.state(|| false),
        }
    }

    fn step(&self) -> crate::run_configs::PipelineStep {
        crate::run_configs::PipelineStep {
            name: self.name.get().trim().to_string(),
            command: self.command.get().trim().to_string(),
            cwd: self.cwd.get().trim().to_string(),
            env: self.env.get().trim().to_string(),
            continue_on_failure: self.continue_on_failure.get(),
            enabled: self.enabled.get(),
        }
    }

    /// Take `s`'s values, open as `open`.
    fn set(&self, s: &crate::run_configs::PipelineStep, open: bool) {
        self.name.set(s.name.clone());
        self.command.set(s.command.clone());
        self.cwd.set(s.cwd.clone());
        self.env.set(s.env.clone());
        self.continue_on_failure.set(s.continue_on_failure);
        self.enabled.set(s.enabled);
        self.open.set(open);
    }
}

/// A pipeline's steps (D-1061): an accordion, a section a step, each
/// opening on its own. A section's header has its name and command
/// (or that it's off) with ↑ and ↓ to reorder and − to remove; open, its
/// fields. Add Step adds one, open. `rows` has a spare after the `count`
/// shown.
fn steps_editor(f: &ConfigField, count: State<usize>, rows: &[StepFields]) -> Vec<AnyView> {
    const INNER_LABEL_W: f32 = 140.0;
    // Inside a section's box and its content's padding.
    let inner_field_w = FORM_W - 16.0 - INNER_LABEL_W - GAP;
    let n = count.get();
    let rows: Vec<StepFields> = rows.to_vec();
    let mut items: Vec<AnyView> = vec![label(f.title).bold().boxed()];
    if n == 0 {
        items.push(
            label("No steps yet: add the first with Add Step.")
                .secondary()
                .size(12.0)
                .boxed(),
        );
    }
    let inner_row = |title: &str, control: AnyView| -> AnyView {
        oxide_ui::hstack![label(title.to_string()).width(INNER_LABEL_W), control]
            .spacing(GAP)
            .alignment(view::Alignment::Center)
            .boxed()
    };
    for k in 0..n {
        let r = rows[k];
        let (up, down, remove) = (rows.clone(), rows.clone(), rows.clone());
        let accessories = vec![
            button("↑")
                .compact()
                .on_click(move || {
                    if k > 0 {
                        let (a, b) = (up[k], up[k - 1]);
                        let (sa, oa) = (a.step(), a.open.get());
                        a.set(&b.step(), b.open.get());
                        b.set(&sa, oa);
                    }
                })
                .boxed(),
            button("↓")
                .compact()
                .on_click(move || {
                    if k + 1 < count.get() {
                        let (a, b) = (down[k], down[k + 1]);
                        let (sa, oa) = (a.step(), a.open.get());
                        a.set(&b.step(), b.open.get());
                        b.set(&sa, oa);
                    }
                })
                .boxed(),
            button("−")
                .compact()
                .on_click(move || {
                    let n = count.get();
                    for j in k..n.saturating_sub(1) {
                        let next = remove[j + 1];
                        remove[j].set(&next.step(), next.open.get());
                    }
                    count.set(n.saturating_sub(1));
                })
                .boxed(),
        ];
        let command = r.command.get();
        let detail = if r.enabled.get() {
            command
        } else {
            format!("Off · {command}")
        };
        let content = r.open.get().then(|| {
            view::vstack(vec![
                inner_row(
                    "Name",
                    text_field("What the Build window calls it", r.name)
                        .width(inner_field_w)
                        .boxed(),
                ),
                inner_row(
                    "Command line",
                    text_field("A program and its arguments", r.command)
                        .width(inner_field_w)
                        .boxed(),
                ),
                inner_row(
                    "Working directory",
                    text_field("The pipeline's", r.cwd)
                        .width(inner_field_w)
                        .boxed(),
                ),
                inner_row(
                    "Environment variables",
                    text_field("Over the pipeline's: VAR=value; VAR1=value1", r.env)
                        .width(inner_field_w)
                        .boxed(),
                ),
                oxide_ui::hstack![
                    label("").width(INNER_LABEL_W),
                    toggle(
                        "Continue the pipeline if this step fails",
                        r.continue_on_failure
                    )
                ]
                .spacing(GAP)
                .boxed(),
                oxide_ui::hstack![
                    label("").width(INNER_LABEL_W),
                    toggle("Enabled (off: the step is skipped)", r.enabled)
                ]
                .spacing(GAP)
                .boxed(),
            ])
            .spacing(8.0)
            .boxed()
        });
        items.push(view::disclosure_section(
            view::disclosure(r.name.get(), r.open)
                .placeholder("Unnamed step")
                .detail(detail),
            accessories,
            content,
            FORM_W,
        ));
    }
    let spare = rows[n];
    items.push(
        button("Add Step")
            .on_click(move || {
                spare.set(&crate::run_configs::PipelineStep::default(), true);
                count.set(count.get() + 1);
            })
            .boxed(),
    );
    items
}

impl Form {
    /// A compound's configurations (D-617), IntelliJ's list: each with
    /// Remove; under it, another configuration to add and Add.
    fn members(
        &self,
        c: &RunConfiguration,
        f: &ConfigField,
        (changed, add): (State<u32>, State<String>),
    ) -> Vec<AnyView> {
        let names = crate::run_configs::members(&c.values);
        let edit = {
            let (draft, index, key, template) =
                (self.draft.clone(), self.index, f.key, self.template);
            Rc::new(move |f: &dyn Fn(&mut Vec<String>)| {
                {
                    let mut d = draft.0.borrow_mut();
                    let e = d.entry(index, template);
                    let mut v = crate::run_configs::members(&e.values);
                    f(&mut v);
                    e.values.insert(key.to_string(), v.join("\n"));
                }
                changed.set(changed.get().wrapping_add(1));
            })
        };
        let mut items: Vec<AnyView> = Vec::new();
        if names.is_empty() {
            items.push(row(
                f.title,
                label("None yet: add the configurations to run together.")
                    .secondary()
                    .boxed(),
            ));
        }
        for (k, n) in names.iter().enumerate() {
            let remove = edit.clone();
            let known = self.draft.0.borrow().list.iter().any(|o| o.name == *n);
            let text = if known {
                n.clone()
            } else {
                format!("{n} (not found)")
            };
            items.push(row(
                if k == 0 { f.title } else { "" },
                oxide_ui::hstack![
                    label(text).width(FIELD_W - 100.0),
                    button("Remove").on_click(move || remove(&|v| {
                        v.remove(k);
                    })),
                ]
                .spacing(8.0)
                .alignment(view::Alignment::Center)
                .boxed(),
            ));
        }
        let options: Vec<(String, String)> = self
            .draft
            .0
            .borrow()
            .list
            .iter()
            .filter(|o| o.name != c.name && !names.contains(&o.name))
            .map(|o| (o.name.clone(), o.name.clone()))
            .collect();
        if let Some(first) = options.first()
            && !options.iter().any(|(v, _)| *v == add.get())
        {
            add.set(first.0.clone());
        }
        if !options.is_empty() {
            let push = edit.clone();
            items.push(row(
                "Add",
                oxide_ui::hstack![
                    picker(options, add).width(FIELD_W - 100.0),
                    button("Add").on_click(move || {
                        let n = add.get();
                        if !n.is_empty() {
                            push(&|v| v.push(n.clone()));
                        }
                    }),
                ]
                .spacing(8.0)
                .alignment(view::Alignment::Center)
                .boxed(),
            ));
        }
        items.push(help(
            "Each runs in its own Run tab, after its own steps before launch.",
        ));
        items
    }

    /// The Before launch list (D-615), IntelliJ's: each step in order,
    /// with Move Up, Move Down and Remove; under it, a step to add (Build,
    /// another configuration, a command) and Add.
    fn before_launch(
        &self,
        c: &RunConfiguration,
        kind: Option<&ConfigType>,
        (changed, add_step, add_command, warning): (
            State<u32>,
            State<String>,
            State<String>,
            State<String>,
        ),
    ) -> Vec<AnyView> {
        // A pipeline's run is its build (D-1057): no Build step before it.
        let builds = c.kind != PIPELINE && kind.is_some_and(|t| t.build.is_some());
        let defaults = if builds {
            vec![BeforeLaunch::Build]
        } else {
            Vec::new()
        };
        let steps = c.before.clone().unwrap_or_else(|| defaults.clone());
        // Change the draft's steps, then show them again.
        let edit = {
            let (draft, index, defaults, template) = (
                self.draft.clone(),
                self.index,
                defaults.clone(),
                self.template,
            );
            Rc::new(move |f: &dyn Fn(&mut Vec<BeforeLaunch>)| {
                {
                    let mut d = draft.0.borrow_mut();
                    let e = d.entry(index, template);
                    let mut v = e.before.clone().unwrap_or_else(|| defaults.clone());
                    f(&mut v);
                    e.before = Some(v);
                }
                changed.set(changed.get().wrapping_add(1));
            })
        };
        let mut items: Vec<AnyView> = vec![label("Before launch").bold().boxed()];
        if steps.is_empty() {
            items.push(help("Nothing: the configuration launches at once."));
        }
        let n = steps.len();
        for (k, step) in steps.iter().enumerate() {
            let (up, down, remove) = (edit.clone(), edit.clone(), edit.clone());
            let mut row: Vec<AnyView> = vec![
                label(format!("{}. {}", k + 1, step.title()))
                    .width(FIELD_W - 230.0)
                    .boxed(),
            ];
            if k > 0 {
                row.push(
                    button("Move Up")
                        .on_click(move || up(&|v| v.swap(k, k - 1)))
                        .boxed(),
                );
            }
            if k + 1 < n {
                row.push(
                    button("Move Down")
                        .on_click(move || down(&|v| v.swap(k, k + 1)))
                        .boxed(),
                );
            }
            row.push(
                button("Remove")
                    .on_click(move || {
                        remove(&|v| {
                            v.remove(k);
                        })
                    })
                    .boxed(),
            );
            items.push(
                oxide_ui::hstack![
                    label("").width(LABEL_W),
                    view::hstack(row)
                        .spacing(8.0)
                        .alignment(view::Alignment::Center)
                ]
                .spacing(GAP)
                .alignment(view::Alignment::Center)
                .boxed(),
            );
        }
        // What can be added: Build (if it builds), Build Project (if the
        // project builds), another configuration, a command, a web page
        // (D-637).
        let mut options: Vec<(String, String)> = Vec::new();
        if builds {
            options.push(("build".into(), "Build".into()));
        }
        if self.cx.project_builds {
            options.push(("buildProject".into(), "Build Project".into()));
        }
        for other in self.draft.0.borrow().list.iter() {
            if other.name != c.name {
                options.push((
                    format!("run:{}", other.name),
                    format!("Run Another Configuration: {}", other.name),
                ));
            }
        }
        options.push(("command".into(), "Run External Command".into()));
        options.push(("browser".into(), "Launch Web Browser".into()));
        if !options.iter().any(|(v, _)| *v == add_step.get()) {
            add_step.set(options[0].0.clone());
        }
        let add = edit.clone();
        let mut controls: Vec<AnyView> = vec![picker(options, add_step).width(260.0).boxed()];
        let which = add_step.get();
        if which == "command" || which == "browser" {
            controls.push(
                text_field(
                    if which == "command" {
                        "A command line"
                    } else {
                        "A URL"
                    },
                    add_command,
                )
                .width(FIELD_W - 260.0 - 70.0)
                .boxed(),
            );
        }
        // IntelliJ refuses a configuration that already launches this one
        // before it ("Such cyclic dependencies are not allowed").
        let (draft, me) = (self.draft.clone(), c.name.clone());
        controls.push(
            button("Add")
                .on_click(move || {
                    let which = add_step.get();
                    let step = if which == "command" || which == "browser" {
                        let line = add_command.get();
                        if line.trim().is_empty() {
                            return;
                        }
                        add_command.set(String::new());
                        if which == "command" {
                            BeforeLaunch::Command(line.trim().to_string())
                        } else {
                            BeforeLaunch::Browser(line.trim().to_string())
                        }
                    } else {
                        match BeforeLaunch::parse(&which) {
                            Some(s) => s,
                            None => return,
                        }
                    };
                    if let BeforeLaunch::Run(other) = &step {
                        let configs = RunConfigs {
                            list: draft.0.borrow().list.clone(),
                            ..Default::default()
                        };
                        if configs.would_cycle(&me, other) {
                            warning.set(format!(
                                "\u{201c}{other}\u{201d} already launches \u{201c}{me}\u{201d} before it: such cyclic dependencies aren't allowed."
                            ));
                            return;
                        }
                    }
                    warning.set(String::new());
                    add(&|v| v.push(step.clone()));
                })
                .boxed(),
        );
        items.push(row(
            "Add",
            view::hstack(controls)
                .spacing(8.0)
                .alignment(view::Alignment::Center)
                .boxed(),
        ));
        if !warning.get().is_empty() {
            items.push(
                oxide_ui::hstack![
                    label("").width(LABEL_W),
                    label(warning.get())
                        .size(12.0)
                        .color(oxide_ui::theme::ERROR)
                        .width(FIELD_W),
                ]
                .spacing(GAP)
                .boxed(),
            );
        }
        items.push(help(
            "In order, each waited for; if one fails, nothing launches.",
        ));
        items.push(help("A run or command must end with exit code 0."));
        items
    }
}

/// The command line's characters per line (12 px monospace in the box).
const COMMAND_COLUMNS: usize = 72;

/// `text` in lines of at most `width` characters, broken at spaces (a
/// longer word gets a line of its own, unbroken).
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let len = cur.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    lines.push(cur);
    lines
}

// ── The tree (imperative) ───────────────────────────────────────────────

const ROW: f32 = 24.0;

/// A row: a type's group (its id), or a configuration (its draft index).
#[derive(Clone, Debug, PartialEq)]
enum Item {
    Group(&'static str),
    /// A folder in a type's group (S19): its key, `type/folder`.
    Folder(String),
    Config(usize),
    /// A type's template (S22): its index in the draft's templates.
    Template(usize),
}

#[derive(Clone, Debug, PartialEq)]
struct TreeRow {
    item: Item,
    label: String,
    icon: Option<Icon>,
    /// A group: open.
    open: bool,
    /// Temporary (dimmed) or of an unknown type.
    muted: bool,
    /// It can't run as it is (S19): an error mark on its icon.
    error: bool,
    /// In a folder (S19): drawn a step in.
    nested: bool,
}

/// What the tree tells the dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TreeEvent {
    Select(usize),
    /// A template chosen (S22).
    Template(usize),
    /// Open or close a group (its index in `rows`).
    Toggle(usize),
}

struct ConfigTree {
    rows: Vec<TreeRow>,
    /// The selected configuration (draft index).
    selected: Option<usize>,
    /// Or the selected template (S22).
    template: Option<usize>,
    events: Rc<RefCell<Vec<TreeEvent>>>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
}

impl ConfigTree {
    fn set_rows(&mut self, rows: Vec<TreeRow>) {
        self.shaped = vec![None; rows.len()];
        self.rows = rows;
    }

    fn selected_row(&self) -> Option<usize> {
        if let Some(t) = self.template {
            return self.rows.iter().position(|r| r.item == Item::Template(t));
        }
        let s = self.selected?;
        self.rows.iter().position(|r| r.item == Item::Config(s))
    }

    /// The configuration in the row after (or before) the selected one.
    fn step(&self, down: bool) -> Option<usize> {
        let at = self.selected_row();
        let picks: Vec<(usize, usize)> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match r.item {
                Item::Config(c) => Some((i, c)),
                Item::Group(_) | Item::Folder(_) | Item::Template(_) => None,
            })
            .collect();
        match at {
            None => picks.first().map(|p| p.1),
            Some(r) if down => picks.iter().find(|p| p.0 > r).map(|p| p.1),
            Some(r) => picks.iter().rev().find(|p| p.0 < r).map(|p| p.1),
        }
    }
}

impl Widget for ConfigTree {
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

    fn measure(&mut self, _cx: &mut oxide_ui::kit::MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (100.0, self.rows.len() as f32 * ROW)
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
            if Some(i) == self.selected_row() {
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
            let mut x = b.x + 8.0 + if row.nested { 18.0 } else { 0.0 };
            match row.item {
                Item::Group(_) | Item::Folder(_) => {
                    let chevron = if row.open {
                        oxide_ui::icons::chevron_down()
                    } else {
                        oxide_ui::icons::chevron_right()
                    };
                    cx.text
                        .paint_icon(cx.scene, chevron, (x, y + (ROW - 16.0) / 2.0), 16.0, 0.8);
                    x += 18.0;
                }
                Item::Config(_) | Item::Template(_) => x += 36.0,
            }
            if let Some(icon) = &row.icon {
                let o = if row.muted { 0.6 } else { 1.0 };
                cx.text
                    .paint_icon(cx.scene, icon, (x, y + (ROW - 16.0) / 2.0), 16.0, o);
                // Can't run as it is (S19): IntelliJ's red mark on the icon.
                if row.error {
                    let r = Rect::new(x + 9.0, y + (ROW - 16.0) / 2.0 + 9.0, 8.0, 8.0);
                    cx.scene.quad(
                        oxide_render::Quad::fill(r, theme::ERROR.get())
                            .rounded(4.0)
                            .border(1.0, theme::PANEL.get()),
                    );
                }
                x += 22.0;
            } else if matches!(row.item, Item::Config(_) | Item::Template(_)) {
                // Its label where its neighbours' are, without an icon.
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
                        .shape_line(&row.label, &[], color.get(), &ui_style(13.0), s);
                    self.shaped[i] = Some((s, l.clone()));
                    l
                }
            };
            cx.scene.push_clip(Rect::new(b.x, y, b.w - 8.0, ROW));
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
                    && let Some(row) = self.rows.get(i as usize)
                {
                    let e = match row.item {
                        Item::Group(_) | Item::Folder(_) => TreeEvent::Toggle(i as usize),
                        Item::Config(c) => {
                            self.selected = Some(c);
                            self.template = None;
                            TreeEvent::Select(c)
                        }
                        Item::Template(t) => {
                            self.template = Some(t);
                            TreeEvent::Template(t)
                        }
                    };
                    self.events.borrow_mut().push(e);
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
        if let Some(c) = self.step(down) {
            self.selected = Some(c);
            self.template = None;
            self.events.borrow_mut().push(TreeEvent::Select(c));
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

/// The tree's rows: a group per type (in the types' order) with its
/// configurations under it unless closed; configurations of types no
/// longer contributed last.
fn tree_rows(
    types: &[ConfigType],
    list: &[RunConfiguration],
    closed: &BTreeSet<String>,
    errors: &[bool],
    templates: &[RunConfiguration],
) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for t in types {
        let mine: Vec<usize> = (0..list.len()).filter(|&i| list[i].kind == t.id).collect();
        if mine.is_empty() {
            continue;
        }
        let open = !closed.contains(t.id);
        rows.push(TreeRow {
            item: Item::Group(t.id),
            label: t.name.to_string(),
            icon: t.icon.clone(),
            open,
            muted: false,
            error: false,
            nested: false,
        });
        if !open {
            continue;
        }
        let config_row = |i: usize, nested: bool| {
            let c = &list[i];
            TreeRow {
                item: Item::Config(i),
                label: if c.name.is_empty() {
                    "Unnamed".into()
                } else {
                    c.name.clone()
                },
                icon: t.icon.clone(),
                open: false,
                muted: c.temporary,
                error: errors.get(i).copied().unwrap_or(false),
                nested,
            }
        };
        // Its folders first (S19, IntelliJ's), in the order first met,
        // then the configurations in none.
        let mut folders: Vec<&str> = Vec::new();
        for &i in &mine {
            if let Some(f) = crate::run_configs::tree_folder(&list[i])
                && !folders.contains(&f)
            {
                folders.push(f);
            }
        }
        for f in folders {
            let key = format!("{}/{f}", t.id);
            let open = !closed.contains(&key);
            rows.push(TreeRow {
                item: Item::Folder(key),
                label: f.to_string(),
                icon: Some(oxide_ui::icons::folder().clone()),
                open,
                muted: false,
                error: false,
                nested: false,
            });
            if open {
                for &i in &mine {
                    if crate::run_configs::tree_folder(&list[i]) == Some(f) {
                        rows.push(config_row(i, true));
                    }
                }
            }
        }
        for &i in &mine {
            if crate::run_configs::tree_folder(&list[i]).is_none() {
                rows.push(config_row(i, false));
            }
        }
    }
    for (i, c) in list.iter().enumerate() {
        if !types.iter().any(|t| t.id == c.kind) {
            rows.push(TreeRow {
                item: Item::Config(i),
                label: format!("{} ({}: unknown type)", c.name, c.kind),
                icon: None,
                open: false,
                muted: true,
                error: true,
                nested: false,
            });
        }
    }
    // The templates (S22, IntelliJ's Edit configuration templates), a
    // group of their own at the end, closed at first.
    if !templates.is_empty() {
        let open = !closed.contains(TEMPLATES);
        rows.push(TreeRow {
            item: Item::Group(TEMPLATES),
            label: "Templates".into(),
            icon: Some(oxide_ui::icons::general_settings().clone()),
            open,
            muted: false,
            error: false,
            nested: false,
        });
        if open {
            for (i, t) in templates.iter().enumerate() {
                let kind = types.iter().find(|k| k.id == t.kind);
                rows.push(TreeRow {
                    item: Item::Template(i),
                    label: kind.map_or(t.kind.clone(), |k| k.name.to_string()),
                    icon: kind.and_then(|k| k.icon.clone()),
                    open: false,
                    muted: false,
                    error: false,
                    nested: false,
                });
            }
        }
    }
    rows
}

// ── The dialog ──────────────────────────────────────────────────────────

const ADD: usize = 0;
const REMOVE: usize = 1;
const COPY: usize = 2;
const UP: usize = 3;
const DOWN: usize = 4;

struct Open {
    overlay: WidgetId,
    tree: WidgetId,
    bar: WidgetId,
    doc: WidgetId,
    apply: WidgetId,
    debug: WidgetId,
    run: WidgetId,
    form: Option<Hosted<Form>>,
    /// The draft index and type the form shows.
    shown: Option<(usize, String)>,
    rows: Vec<TreeRow>,
    closed: BTreeSet<String>,
    /// The list as last checked, and which of it can't run (S19).
    errors: (Vec<RunConfiguration>, Vec<bool>),
    events: Rc<RefCell<Vec<TreeEvent>>>,
    tools: Rc<RefCell<Vec<usize>>>,
    outcome: Rc<Cell<Option<settings_dialog::Outcome>>>,
    footer: Rc<Cell<Option<Outcome>>>,
    draft: Shared,
    /// The list as last applied (Apply is enabled when it differs).
    applied: Vec<RunConfiguration>,
    /// And the templates (S22).
    applied_templates: Vec<RunConfiguration>,
    cx: Context,
    add_menu: Choices<&'static str>,
}

#[derive(Default)]
pub struct RunConfigsDialog {
    open: Option<Open>,
    /// Whether the project builds (Build Project as a step, D-637), set
    /// before `show`.
    pub project_builds: bool,
}

fn fill(dir: FlexDirection) -> Style {
    Style {
        flex_direction: dir,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

/// A one-pixel line between parts of the dialog.
fn hairline(tree: &mut WidgetTree, parent: WidgetId, vertical: bool) {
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
}

impl RunConfigsDialog {
    /// Open it with a draft of `configs`' list, its selection selected;
    /// `adapters`: (language, adapter id) for the Debug adapter field.
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        configs: &RunConfigs,
        adapters: Vec<(&'static str, &'static str)>,
    ) {
        self.close(tree);
        let outcome: Rc<Cell<Option<settings_dialog::Outcome>>> = Rc::default();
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
                window: Default::default(),
            },
        );
        let boxed = tree.add_child(overlay, Popup { padding: 0.0 });
        let frame = tree.add_child(
            boxed,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(900.0),
                    height: Dimension::length(620.0),
                },
                ..Default::default()
            }),
        );
        // The title.
        let title = tree.add_child(
            frame,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                justify_content: JustifyContent::CENTER,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(36.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(
            title,
            Label::new("Run/Debug Configurations")
                .color(theme::UI_TEXT)
                .text_style(oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(13.0)
                }),
        );
        hairline(tree, frame, false);
        let body = tree.add_child(frame, Panel::new(fill(FlexDirection::Row)));
        // The left: toolbar over the tree.
        let left = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(6.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(6.0),
                    right: LengthPercentage::length(6.0),
                    top: LengthPercentage::length(6.0),
                    bottom: LengthPercentage::length(6.0),
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(270.0),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            }),
        );
        let tools: Rc<RefCell<Vec<usize>>> = Rc::default();
        let t = tools.clone();
        let bar = tree.add_child(
            left,
            IconBar::new(vec![
                (
                    oxide_ui::icons::general_add().clone(),
                    "Add New Configuration".into(),
                ),
                (
                    oxide_ui::icons::general_remove().clone(),
                    "Remove Configuration".into(),
                ),
                (
                    oxide_ui::icons::general_copy().clone(),
                    "Copy Configuration".into(),
                ),
                (oxide_ui::icons::general_move_up().clone(), "Move Up".into()),
                (
                    oxide_ui::icons::general_move_down().clone(),
                    "Move Down".into(),
                ),
            ])
            .on_click(move |_, i| t.borrow_mut().push(i)),
        );
        let events: Rc<RefCell<Vec<TreeEvent>>> = Rc::default();
        let (_, tree_doc) = scroll_view(tree, left, fill(FlexDirection::Column));
        let tree_id = tree.add_child(
            tree_doc,
            ConfigTree {
                rows: Vec::new(),
                selected: None,
                template: None,
                events: events.clone(),
                shaped: Vec::new(),
            },
        );
        hairline(tree, body, true);
        // The right: the form.
        let right = tree.add_child(body, Panel::new(fill(FlexDirection::Column)));
        let (_, doc) = scroll_view(tree, right, Style::default());
        hairline(tree, frame, false);
        // The footer: Run and Debug, then Cancel, Apply, OK.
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
        let footer_cell: Rc<Cell<Option<Outcome>>> = Rc::default();
        let button_to = |tree: &mut WidgetTree, b: Button, o: Outcome| {
            let f = footer_cell.clone();
            tree.add_child(footer, b.on_click(move |_| f.set(Some(o))))
        };
        let run = button_to(
            tree,
            Button::new("Run").icon(oxide_ui::icons::run_run().clone()),
            Outcome::Run,
        );
        let debug = button_to(
            tree,
            Button::new("Debug").icon(oxide_ui::icons::run_debug().clone()),
            Outcome::Debug,
        );
        tree.add_child(
            footer,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        button_to(tree, Button::new("Cancel"), Outcome::Cancel);
        let apply = button_to(tree, Button::new("Apply"), Outcome::Apply);
        button_to(tree, Button::new("OK").default_button(), Outcome::Ok);
        // Every field present, so nothing differs until edited.
        let mut list = configs.list.clone();
        for c in &mut list {
            configs.complete(c);
        }
        let draft = Draft {
            original: list.iter().map(|c| Some(c.name.clone())).collect(),
            selected: configs
                .selected
                .as_ref()
                .and_then(|n| list.iter().position(|c| &c.name == n))
                .or((!list.is_empty()).then_some(0)),
            list: list.clone(),
            // Every type's template (S22), its fields all present.
            templates: configs
                .all_templates()
                .into_iter()
                .map(|mut t| {
                    configs.complete(&mut t);
                    t
                })
                .collect(),
            template: None,
        };
        let templates = draft.templates.clone();
        tree.set_focus(Some(tree_id));
        self.open = Some(Open {
            overlay,
            tree: tree_id,
            bar,
            doc,
            apply,
            debug,
            run,
            form: None,
            shown: None,
            rows: Vec::new(),
            // The templates' group closed at first (S22).
            closed: BTreeSet::from([TEMPLATES.to_string()]),
            applied_templates: templates,
            errors: Default::default(),
            events,
            tools,
            outcome,
            footer: footer_cell,
            draft: Shared(Rc::new(RefCell::new(draft))),
            applied: list,
            cx: Context {
                types: configs.types.clone(),
                root: configs.root.clone(),
                adapters: Rc::new(adapters),
                project_builds: self.project_builds,
            },
            add_menu: Choices::default(),
        });
        self.poll(tree);
    }

    /// The draft (for the workbench to apply).
    pub fn draft(&self) -> Option<Draft> {
        self.open.as_ref().map(|o| o.draft.0.borrow().clone())
    }

    /// Applied: Apply compares with this from now on.
    pub fn applied(&mut self) {
        if let Some(o) = &mut self.open {
            o.applied = o.draft.0.borrow().list.clone();
            o.applied_templates = o.draft.0.borrow().templates.clone();
        }
    }

    /// Each frame: the toolbar, the tree and the form; returns how it ended
    /// (once).
    pub fn poll(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let o = self.open.as_mut()?;
        let tools: Vec<usize> = o.tools.borrow_mut().drain(..).collect();
        for t in tools {
            if t == ADD {
                let anchor = tree.frame(o.bar);
                let rows =
                    o.cx.types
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
                let anchor = Rect::new(anchor.x, anchor.y, 26.0, anchor.h);
                o.add_menu
                    .show_items(tree, anchor, rows, Some(0), Placement::Below);
                continue;
            }
            let mut d = o.draft.0.borrow_mut();
            let Some(i) = d.selected.filter(|&i| i < d.list.len()) else {
                continue;
            };
            match t {
                REMOVE if d.list[i].detected => {}
                REMOVE => {
                    d.list.remove(i);
                    d.original.remove(i);
                    d.selected = (!d.list.is_empty()).then(|| i.min(d.list.len() - 1));
                    o.shown = None;
                }
                COPY => {
                    let mut c = d.list[i].clone();
                    c.name = unique(&d.list, &c.name);
                    c.temporary = false;
                    c.detected = false;
                    d.list.insert(i + 1, c);
                    d.original.insert(i + 1, None);
                    d.selected = Some(i + 1);
                }
                UP | DOWN => {
                    // Within its type's group: past the next one of its type.
                    let kind = d.list[i].kind.clone();
                    let other = if t == UP {
                        (0..i).rev().find(|&j| d.list[j].kind == kind)
                    } else {
                        (i + 1..d.list.len()).find(|&j| d.list[j].kind == kind)
                    };
                    if let Some(j) = other {
                        d.list.swap(i, j);
                        d.original.swap(i, j);
                        d.selected = Some(j);
                        o.shown = None;
                    }
                }
                _ => {}
            }
        }
        if let Some(id) = o.add_menu.chosen(tree)
            && let Some(t) = o.cx.types.iter().find(|t| t.id == id)
        {
            add_config(&mut o.draft.0.borrow_mut(), t);
            o.closed.remove(t.id);
        }
        let events: Vec<TreeEvent> = o.events.borrow_mut().drain(..).collect();
        for e in events {
            match e {
                TreeEvent::Select(i) => {
                    let mut d = o.draft.0.borrow_mut();
                    d.selected = Some(i);
                    d.template = None;
                }
                TreeEvent::Template(i) => o.draft.0.borrow_mut().template = Some(i),
                TreeEvent::Toggle(r) => {
                    let key = match o.rows.get(r).map(|r| r.item.clone()) {
                        Some(Item::Group(id)) => Some(id.to_string()),
                        Some(Item::Folder(k)) => Some(k),
                        _ => None,
                    };
                    if let Some(k) = key
                        && !o.closed.remove(&k)
                    {
                        o.closed.insert(k);
                    }
                }
            }
        }
        // The tree follows the draft (names, order, groups).
        let (rows, selected) = {
            let d = o.draft.0.borrow();
            // Which can't run (S19), worked out again when the list
            // changes.
            if o.errors.0 != d.list {
                let configs = RunConfigs {
                    list: d.list.clone(),
                    selected: None,
                    types: o.cx.types.clone(),
                    root: o.cx.root.clone(),
                    templates: Vec::new(),
                };
                let errors = d
                    .list
                    .iter()
                    .map(|c| configs.command(&o.cx.root, c).is_err())
                    .collect();
                o.errors = (d.list.clone(), errors);
            }
            (
                tree_rows(&o.cx.types, &d.list, &o.closed, &o.errors.1, &d.templates),
                d.selected,
            )
        };
        let template = o.draft.0.borrow().template;
        if rows != o.rows {
            o.rows = rows.clone();
            if let Some(l) = tree.get_mut::<ConfigTree>(o.tree) {
                l.set_rows(rows);
            }
            tree.set_needs_layout();
        }
        if let Some(l) = tree.get_mut_quiet::<ConfigTree>(o.tree)
            && (l.selected != selected || l.template != template)
        {
            l.selected = selected;
            l.template = template;
            let f = tree.frame(o.tree);
            tree.invalidate(f);
        }
        // The form, rebuilt when another configuration is selected.
        let want = {
            let d = o.draft.0.borrow();
            match template {
                Some(i) => d
                    .templates
                    .get(i)
                    .map(|c| (i, format!("template:{}", c.kind))),
                None => selected.and_then(|i| d.list.get(i).map(|c| (i, c.kind.clone()))),
            }
        };
        if want != o.shown {
            o.shown = want.clone();
            if let Some(f) = o.form.take() {
                f.remove(tree);
            }
            if let Some((i, k)) = want {
                o.form = Some(view::host(
                    tree,
                    o.doc,
                    Form {
                        draft: o.draft.clone(),
                        index: i,
                        template: k.starts_with("template:"),
                        cx: o.cx.clone(),
                    },
                ));
            }
            tree.set_needs_layout();
        }
        // The buttons: Apply once something changed; Run and Debug with a
        // configuration selected (Debug when it can be).
        let (changed, can_run, can_debug, any) = {
            let d = o.draft.0.borrow();
            // A template shown (S22): nothing to run, move or remove.
            let current = selected
                .filter(|_| template.is_none())
                .and_then(|i| d.list.get(i));
            let kind = current.and_then(|c| o.cx.types.iter().find(|t| t.id == c.kind));
            (
                d.list != o.applied || d.templates != o.applied_templates,
                kind.is_some(),
                kind.is_some_and(|t| t.debug.is_some()),
                current.map(|c| c.detected),
            )
        };
        for (id, on) in [(o.apply, changed), (o.run, can_run), (o.debug, can_debug)] {
            if tree
                .get_mut_quiet::<Button>(id)
                .is_some_and(|b| b.set_enabled(on))
            {
                let f = tree.frame(id);
                tree.invalidate(f);
            }
        }
        if let Some(b) = tree.get_mut_quiet::<IconBar>(o.bar) {
            let mut rects = Vec::new();
            // A detected configuration can't be removed (it would come back).
            rects.extend(b.set_enabled(REMOVE, any == Some(false)));
            for i in [COPY, UP, DOWN] {
                rects.extend(b.set_enabled(i, any.is_some()));
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
        // Escape and Enter come through the scrim; the buttons directly.
        let scrim = o.outcome.take().map(|s| match s {
            settings_dialog::Outcome::Cancel => Outcome::Cancel,
            _ => Outcome::Ok,
        });
        o.footer.take().or(scrim)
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
/// Add: a new configuration of type `t`, from its template (S22) as
/// edited in the dialog too, selected.
fn add_config(d: &mut Draft, t: &ConfigType) {
    let name = unique(&d.list, "Unnamed");
    let mut c = d
        .templates
        .iter()
        .find(|c| c.kind == t.id)
        .cloned()
        .unwrap_or_else(|| crate::run_configs::default_template(t));
    c.name = name;
    c.values.remove(crate::run_configs::FOLDER);
    d.list.push(c);
    d.original.push(None);
    d.selected = Some(d.list.len() - 1);
    d.template = None;
}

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
            detected: false,
            before: None,
            options: Default::default(),
        }
    }

    #[test]
    fn the_command_line_wraps_at_spaces() {
        assert_eq!(wrap("tool run --lib", 72), ["tool run --lib"]);
        assert_eq!(
            wrap("tool run --package app -- x", 12),
            ["tool run", "--package", "app -- x"]
        );
        assert_eq!(wrap("a verylongword b", 4), ["a", "verylongword", "b"]);
    }

    #[test]
    fn the_tree_groups_by_type_closes_groups_and_names_are_tidied() {
        let types = vec![program_type()];
        let list = vec![
            config("a", "program", false),
            config("gone", "old", false),
            config("t", "program", true),
        ];
        // Folders (S19): first in their type's group, their configurations
        // a step in; closed, they hide them. A configuration that can't
        // run is marked.
        let mut foldered = list.clone();
        foldered[0]
            .values
            .insert(crate::run_configs::FOLDER.into(), "Servers".into());
        let rows = tree_rows(
            &types,
            &foldered,
            &BTreeSet::new(),
            &[true, false, false],
            &[],
        );
        let shown: Vec<(String, bool, bool)> = rows
            .iter()
            .map(|r| (r.label.clone(), r.nested, r.error))
            .collect();
        assert_eq!(
            shown[..4],
            [
                ("Program".to_string(), false, false),
                ("Servers".into(), false, false),
                ("a".into(), true, true),
                ("t".into(), false, false),
            ]
        );
        let closed = BTreeSet::from(["program/Servers".to_string()]);
        assert!(
            !tree_rows(&types, &foldered, &closed, &[], &[])
                .iter()
                .any(|r| r.label == "a")
        );
        let labels = |closed: &BTreeSet<String>| -> Vec<(String, bool)> {
            tree_rows(&types, &list, closed, &[], &[])
                .into_iter()
                .map(|r| (r.label, r.muted))
                .collect()
        };
        assert_eq!(
            labels(&BTreeSet::new()),
            [
                ("Program".to_string(), false),
                ("a".into(), false),
                ("t".into(), true),
                ("gone (old: unknown type)".into(), true),
            ]
        );
        assert_eq!(
            labels(&BTreeSet::from(["program".to_string()])).len(),
            2,
            "a closed group hides its configurations"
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
    fn the_dialog_edits_a_draft_and_apply_follows_changes() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let configs = RunConfigs {
            list: vec![
                config("Serve", "program", false),
                config("Other", "program", false),
            ],
            selected: Some("Serve".into()),
            types: Rc::new(vec![program_type()]),
            root: PathBuf::from("/p"),
            templates: Vec::new(),
        };
        let mut d = RunConfigsDialog::default();
        d.show(&mut tree, &configs, Vec::new());
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        view::flush(&mut tree);
        d.poll(&mut tree);
        let o = d.open.as_ref().unwrap();
        let apply_enabled =
            |tree: &mut WidgetTree, id| tree.get_mut_quiet::<Button>(id).unwrap().is_enabled();
        let apply = o.apply;
        assert!(!apply_enabled(&mut tree, apply), "nothing changed yet");
        let names = |d: &RunConfigsDialog| -> Vec<String> {
            d.draft()
                .unwrap()
                .list
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        // Copy, move it down past Other, remove it.
        d.open.as_ref().unwrap().tools.borrow_mut().push(COPY);
        d.poll(&mut tree);
        assert_eq!(names(&d), ["Serve", "Serve (2)", "Other"]);
        assert!(apply_enabled(&mut tree, apply), "changed");
        d.open.as_ref().unwrap().tools.borrow_mut().push(DOWN);
        d.poll(&mut tree);
        assert_eq!(names(&d), ["Serve", "Other", "Serve (2)"]);
        d.open.as_ref().unwrap().tools.borrow_mut().push(REMOVE);
        d.poll(&mut tree);
        assert_eq!(names(&d), ["Serve", "Other"]);
        assert!(!apply_enabled(&mut tree, apply), "back as it was");
        // The footer's Run.
        d.open.as_ref().unwrap().footer.set(Some(Outcome::Run));
        assert_eq!(d.poll(&mut tree), Some(Outcome::Run));
        d.close(&mut tree);
        assert!(tree.overlays().is_empty());
    }

    /// Templates (S22): a group at the end, closed at first; one shown
    /// in the form; edited, Apply is on; Add starts from it.
    #[test]
    fn templates_are_edited_and_start_new_configurations() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let configs = RunConfigs {
            list: vec![config("Serve", "program", false)],
            selected: Some("Serve".into()),
            types: Rc::new(vec![program_type()]),
            root: PathBuf::from("/p"),
            templates: Vec::new(),
        };
        let mut d = RunConfigsDialog::default();
        d.show(&mut tree, &configs, Vec::new());
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        view::flush(&mut tree);
        d.poll(&mut tree);
        let rows = |d: &RunConfigsDialog| d.open.as_ref().unwrap().rows.clone();
        let last = rows(&d).last().cloned().unwrap();
        assert_eq!((last.label.as_str(), last.open), ("Templates", false));
        // Opened, the template chosen: the form is the template's.
        let at = rows(&d).len() - 1;
        d.open
            .as_ref()
            .unwrap()
            .events
            .borrow_mut()
            .push(TreeEvent::Toggle(at));
        d.poll(&mut tree);
        assert_eq!(rows(&d).last().unwrap().item, Item::Template(0));
        // Clicked, as on screen.
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let t = d.open.as_ref().unwrap().tree;
        let f = tree.frame(t);
        let at = (f.x + 60.0, f.y + (rows(&d).len() as f32 - 0.5) * ROW);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        d.poll(&mut tree);
        let o = d.open.as_ref().unwrap();
        assert_eq!(
            o.shown.as_ref().map(|s| s.1.as_str()),
            Some("template:program")
        );
        let run_on = tree.get_mut_quiet::<Button>(o.run).unwrap().is_enabled();
        assert!(!run_on, "a template doesn't run");
        // Edited: Apply on; Add starts from it.
        o.draft.0.borrow_mut().templates[0].env = "A=1".into();
        let apply = o.apply;
        d.poll(&mut tree);
        assert!(tree.get_mut_quiet::<Button>(apply).unwrap().is_enabled());
        let mut draft = d.draft().unwrap();
        add_config(&mut draft, &program_type());
        let added = draft.list.last().unwrap();
        assert_eq!(
            (added.name.as_str(), added.env.as_str()),
            ("Unnamed", "A=1")
        );
        assert_eq!(draft.template, None);
        d.close(&mut tree);
    }
}
