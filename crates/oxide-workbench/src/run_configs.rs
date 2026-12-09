//! Run configurations (ADR 0010, D-170): named, typed and kept, as
//! IntelliJ's. A configuration is a name, a type and the type's values,
//! plus environment variables; it's shared (the project's
//! `.oxide/run.toml`), local (the workspace state) or temporary (made by a
//! gutter ▶, the five most recent kept, until saved).
//!
//! Types come from profiles (Cargo) and the platform ("Program": any
//! executable). A type turns values into a command (`RunConfig`), maybe a
//! debug plan, and makes values for a language's runnable, so the ▶, the
//! title bar's run widget, the Run…/Debug… popups and the Edit
//! Configurations dialog all go through the same code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};

use crate::language::Runnable;
use crate::profile::{DebugPlan, RunConfig};

/// A configuration's values, by field key.
pub type Values = BTreeMap<String, String>;

/// How a field is edited.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Text,
    /// Values and their names.
    Choice(Vec<(&'static str, &'static str)>),
    /// `"true"` or `"false"`.
    Toggle,
    /// Other configurations, by name, one a line (D-617: a compound's).
    Configurations,
    /// A pipeline's steps (D-1057), one a line: `Name: command line`.
    Steps,
}

/// A field of a type's form.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigField {
    pub key: &'static str,
    pub title: &'static str,
    pub kind: FieldKind,
    pub default: &'static str,
    /// Shown in an empty text field (e.g. "Project root").
    pub placeholder: &'static str,
    /// Under the field.
    pub help: &'static str,
}

/// The key of a working directory field: stored relative to the project
/// (empty for its root), whatever made the value.
pub const CWD: &str = "cwd";

/// A configuration's command, from the project root and its values.
pub type MakeCommand = Box<dyn Fn(&Path, &Values) -> Result<RunConfig, String>>;
/// How to debug a configuration, from the project root and its values.
pub type MakeDebug = Box<dyn Fn(&Path, &Values) -> Result<DebugPlan, String>>;
/// How to run a configuration with coverage (S14), from the project root,
/// its values and the LCOV report to write.
pub type MakeCoverage = Box<dyn Fn(&Path, &Values, &Path) -> Result<RunConfig, String>>;
/// A configuration (its name and values) for a runnable in a file.
pub type FromRunnable = Box<dyn Fn(&Path, &Runnable) -> Option<(String, Values)>>;

/// A kind of run configuration (Cargo, Program…).
pub struct ConfigType {
    /// Stable id, written to files (`"cargo"`).
    pub id: &'static str,
    /// Shown in the dialog (`"Cargo"`).
    pub name: &'static str,
    pub icon: Option<oxide_render::Icon>,
    pub fields: Vec<ConfigField>,
    pub command: MakeCommand,
    pub debug: Option<MakeDebug>,
    /// The language whose runnables (the ▶) it runs, and how.
    pub runnables: Option<(&'static str, FromRunnable)>,
    /// Brings values saved by an older version up to date (fields renamed
    /// or split), when configurations load.
    pub upgrade: Option<fn(&mut Values)>,
    /// The configurations the project suggests (its programs and test
    /// suites), from its folder: names and values. Runs on a worker thread
    /// (it may run the language's tools).
    pub detect: Option<Detect>,
    /// Test runs (D-185): how to read a configuration's test output (when
    /// its values run tests), the values running just these tests (Rerun
    /// Failed, a test from the tree), and a runnable's test name (the
    /// gutter's results).
    pub tests: Option<fn(&Values) -> Option<crate::test_runner::TestFormat>>,
    pub for_tests: Option<fn(&Values, &[String]) -> Values>,
    pub test_id: Option<fn(&Path, &Runnable) -> Option<String>>,
    /// A field chosen in the title bar beside the run widget, not only in
    /// the dialog (ADR 0016: where an app runs, My Mac or a simulator).
    pub destination: Option<Destinations>,
    /// Builds a configuration without running it (D-614): Build ▸ Build
    /// Selected Configuration, and the Build step before launching it.
    pub build: Option<MakeBuild>,
    /// Runs it with coverage (S14): a command that runs it as `command`
    /// does and writes an LCOV report where it's told.
    pub coverage: Option<MakeCoverage>,
}

/// A configuration's build, from the project root and its values.
pub type MakeBuild = Box<dyn Fn(&Path, &Values) -> Result<crate::builds::BuildCommand, String>>;

/// A configuration field the title bar chooses (see
/// [`ConfigType::destination`]): its value key, and its choices (value,
/// label) for the project at a folder. Called on the UI thread: answer
/// from what's known (a cache filled elsewhere), never wait on a tool.
#[derive(Clone, Copy, Debug)]
pub struct Destinations {
    pub key: &'static str,
    pub options: fn(&Path) -> Vec<(String, String)>,
}

/// Finds a project's configurations (see `ConfigType::detect`).
pub type Detect = fn(&Path) -> Vec<(String, Values)>;

impl ConfigType {
    /// The language whose debug adapter debugs it (its runnables').
    pub fn language(&self) -> Option<&'static str> {
        self.runnables.as_ref().map(|(l, _)| *l)
    }

    /// Values for a new configuration of this type: the defaults.
    pub fn defaults(&self) -> Values {
        self.fields
            .iter()
            .map(|f| (f.key.to_string(), f.default.to_string()))
            .collect()
    }
}

/// The platform's type: any program, with arguments, in a folder.
pub fn program_type() -> ConfigType {
    ConfigType {
        id: "program",
        name: "Program",
        icon: Some(oxide_ui::icons::shell().clone()),
        fields: vec![
            ConfigField {
                key: "program",
                title: "Program",
                kind: FieldKind::Text,
                default: "",
                placeholder: "A name on the PATH, or a path",
                help: "",
            },
            ConfigField {
                key: "args",
                title: "Arguments",
                kind: FieldKind::Text,
                default: "",
                placeholder: "",
                help: "Separated by spaces; quote one that has spaces",
            },
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|root, v| {
            let program = v.get("program").map(|p| p.trim()).unwrap_or("");
            if program.is_empty() {
                return Err("No program to run".into());
            }
            Ok(RunConfig {
                name: String::new(),
                program: program.to_string(),
                args: split_args(v.get("args").map_or("", |a| a.as_str())),
                cwd: folder(root, v.get(CWD)),
                env: Vec::new(),
                ..Default::default()
            })
        }),
        debug: None,
        runnables: None,
        upgrade: None,
        build: None,
        destination: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        coverage: None,
    }
}

/// The platform's compound type's id (D-617).
pub const COMPOUND: &str = "compound";
/// Its field: the configurations it runs.
pub const MEMBERS: &str = "configurations";

/// IntelliJ's Compound type (D-617): runs other configurations together,
/// each in its own Run tab, each after its own steps before launch.
pub fn compound_type() -> ConfigType {
    ConfigType {
        id: COMPOUND,
        name: "Compound",
        icon: Some(oxide_ui::icons::run_run().clone()),
        fields: vec![ConfigField {
            key: MEMBERS,
            title: "Run together",
            kind: FieldKind::Configurations,
            default: "",
            placeholder: "",
            help: "",
        }],
        command: Box::new(|_, v| {
            let n = members(v).len();
            Err(match n {
                0 => "Add the configurations to run together".to_string(),
                1 => "Runs 1 configuration".to_string(),
                n => format!("Runs {n} configurations together"),
            })
        }),
        debug: None,
        runnables: None,
        upgrade: None,
        destination: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        build: None,
        coverage: None,
    }
}

/// The platform's build pipeline type's id (D-1057).
pub const PIPELINE: &str = "pipeline";
/// Its field: the steps, one a line.
pub const STEPS: &str = "steps";

/// A build pipeline (D-1057): named steps, each a command line, run one
/// after another in the Build window, each a step there with its state,
/// time and output; one that fails stops the rest. Running it builds it;
/// Build Selected Configuration does too.
pub fn pipeline_type() -> ConfigType {
    ConfigType {
        id: PIPELINE,
        name: "Build Pipeline",
        icon: Some(oxide_ui::icons::tool_window_build().clone()),
        fields: vec![
            ConfigField {
                key: STEPS,
                title: "Steps",
                kind: FieldKind::Steps,
                default: "",
                placeholder: "",
                help: "Run in order; one that fails stops the rest, unless it may fail.",
            },
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(|_, v| {
            Err(match pipeline_steps(v).len() {
                0 => "Add the steps to run".to_string(),
                1 => "Runs 1 step in the Build window".to_string(),
                n => format!("Runs {n} steps in the Build window"),
            })
        }),
        debug: None,
        runnables: None,
        upgrade: None,
        destination: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        build: Some(Box::new(|root, v| {
            let cwd = folder(root, v.get(CWD));
            let steps: Vec<crate::builds::BuildStep> = pipeline_steps(v)
                .into_iter()
                .filter_map(|s| {
                    let mut args = split_args(&s.command);
                    if args.is_empty() {
                        return None;
                    }
                    let program = args.remove(0);
                    // Its own folder and variables over the pipeline's
                    // (D-1061).
                    let dir = if s.cwd.trim().is_empty() {
                        cwd.clone()
                    } else {
                        folder(root, Some(&s.cwd))
                    };
                    Some(crate::builds::BuildStep {
                        title: s.name,
                        config: RunConfig {
                            name: String::new(),
                            program,
                            args,
                            cwd: dir,
                            env: parse_env(&s.env),
                            ..Default::default()
                        },
                        skip: !s.enabled,
                        continue_on_failure: s.continue_on_failure,
                    })
                })
                .collect();
            if steps.is_empty() {
                return Err("Add the steps to run".into());
            }
            Ok(crate::builds::BuildCommand {
                title: String::new(),
                config: RunConfig::default(),
                reader: None,
                steps,
            })
        })),
        coverage: None,
    }
}

/// A step of a build pipeline (D-1057, D-1059, D-1061): what the Build
/// window calls it, its command line, its own working directory
/// (relative to the project; empty: the pipeline's) and environment
/// variables (over the pipeline's), whether the pipeline goes on when it
/// fails, and whether it runs at all (off: skipped).
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineStep {
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub env: String,
    pub continue_on_failure: bool,
    pub enabled: bool,
}

impl Default for PipelineStep {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            cwd: String::new(),
            env: String::new(),
            continue_on_failure: false,
            enabled: true,
        }
    }
}

/// A step's keys besides its name and command (D-1061), in the value and
/// in `.oxide/run.toml`, written only when they differ from the defaults.
const STEP_CWD: &str = "cwd";
const STEP_ENV: &str = "env";
const STEP_CONTINUE: &str = "continue_on_failure";
const STEP_ENABLED: &str = "enabled";

impl PipelineStep {
    /// A step from a line of a value saved before D-1059, `Name: command
    /// line` (no name: named by its command).
    pub fn from_row(row: &str) -> Self {
        let row = row.trim();
        match row.split_once(": ") {
            Some((name, cmd)) if !name.trim().is_empty() && !cmd.trim().is_empty() => Self {
                name: name.trim().to_string(),
                command: cmd.trim().to_string(),
                ..Default::default()
            },
            _ => Self {
                name: row.to_string(),
                command: row.to_string(),
                ..Default::default()
            },
        }
    }
}

/// A pipeline's steps (D-1057), in order. The value is a JSON array of
/// `{"name", "command"}` objects (D-1059; `.oxide/run.toml` holds them as
/// an array of tables); a value from before that, a `Name: command`
/// line each, still reads. A step without a command is skipped; one
/// without a name is named by its command.
pub fn pipeline_steps(values: &Values) -> Vec<PipelineStep> {
    let Some(v) = values.get(STEPS) else {
        return Vec::new();
    };
    match serde_json::from_str::<Value>(v) {
        Ok(Value::Array(steps)) => steps
            .iter()
            .filter_map(|s| {
                let command = s["command"].as_str()?.trim().to_string();
                if command.is_empty() {
                    return None;
                }
                let name = s["name"].as_str().map(str::trim).unwrap_or("");
                let text = |k: &str| s[k].as_str().unwrap_or("").trim().to_string();
                Some(PipelineStep {
                    name: if name.is_empty() {
                        command.clone()
                    } else {
                        name.to_string()
                    },
                    command,
                    cwd: text(STEP_CWD),
                    env: text(STEP_ENV),
                    continue_on_failure: s[STEP_CONTINUE].as_bool().unwrap_or(false),
                    enabled: s[STEP_ENABLED].as_bool().unwrap_or(true),
                })
            })
            .collect(),
        _ => v
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(PipelineStep::from_row)
            .collect(),
    }
}

/// Steps as a pipeline's value (see [`pipeline_steps`]): a step's other
/// keys only where they differ from the defaults.
pub fn steps_value(steps: &[PipelineStep]) -> String {
    Value::Array(
        steps
            .iter()
            .map(|s| {
                let mut o = json!({ "name": s.name, "command": s.command });
                if !s.cwd.is_empty() {
                    o[STEP_CWD] = s.cwd.clone().into();
                }
                if !s.env.is_empty() {
                    o[STEP_ENV] = s.env.clone().into();
                }
                if s.continue_on_failure {
                    o[STEP_CONTINUE] = true.into();
                }
                if !s.enabled {
                    o[STEP_ENABLED] = false.into();
                }
                o
            })
            .collect(),
    )
    .to_string()
}

/// A compound's configurations (D-617), in order.
pub fn members(values: &Values) -> Vec<String> {
    values
        .get(MEMBERS)
        .map(|v| {
            v.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A working directory value: relative to the project, empty for its root.
pub fn folder(root: &Path, value: Option<&String>) -> PathBuf {
    match value.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(d) => root.join(d),
        None => root.to_path_buf(),
    }
}

/// A configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunConfiguration {
    pub name: String,
    /// Its type's id.
    pub kind: String,
    pub values: Values,
    /// Environment variables, IntelliJ's way: `A=1;B=two`.
    pub env: String,
    /// Stored in the project (`.oxide/run.toml`) to share.
    pub shared: bool,
    /// Made by a ▶ and not saved yet.
    pub temporary: bool,
    /// Found in the project by its type (`ConfigType::detect`): not
    /// saved; editing it makes a user configuration that overrides it.
    pub detected: bool,
    /// What happens before it launches (D-615), in order; `None`: its
    /// type's default (a Build when the type builds, as IntelliJ's).
    pub before: Option<Vec<BeforeLaunch>>,
    /// IntelliJ's options about launching it (D-637): the Run window,
    /// this page first, several at once.
    pub options: LaunchOptions,
}

/// How a configuration launches (D-637), IntelliJ's
/// `RunnerAndConfigurationSettings` options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchOptions {
    /// "Show the run/debug configuration settings before start" (the
    /// older "Show this page"): Edit Configurations opens at it first,
    /// and it launches on OK, Run or Debug.
    pub show_page: bool,
    /// "Open run/debug tool window when started" (on by default).
    pub activate: bool,
    /// "Focus run/debug tool window when started".
    pub focus: bool,
    /// "Allow multiple instances": running it while it runs opens another
    /// Run tab instead of stopping the one running.
    pub parallel: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            show_page: false,
            activate: true,
            focus: false,
            parallel: false,
        }
    }
}

impl LaunchOptions {
    /// As stored (only what differs from the defaults): the keys
    /// `show_page`, `activate_tool_window`, `focus_tool_window` and
    /// `allow_parallel`.
    pub fn pairs(&self) -> Vec<(&'static str, bool)> {
        let d = Self::default();
        let mut v = Vec::new();
        for (k, on, def) in [
            (SHOW_PAGE, self.show_page, d.show_page),
            (ACTIVATE, self.activate, d.activate),
            (FOCUS, self.focus, d.focus),
            (PARALLEL, self.parallel, d.parallel),
        ] {
            if on != def {
                v.push((k, on));
            }
        }
        v
    }

    /// From stored keys (`get` answers each, if stored).
    pub fn from_keys(get: impl Fn(&str) -> Option<bool>) -> Self {
        let d = Self::default();
        Self {
            show_page: get(SHOW_PAGE).unwrap_or(d.show_page),
            activate: get(ACTIVATE).unwrap_or(d.activate),
            focus: get(FOCUS).unwrap_or(d.focus),
            parallel: get(PARALLEL).unwrap_or(d.parallel),
        }
    }
}

const SHOW_PAGE: &str = "show_page";
const ACTIVATE: &str = "activate_tool_window";
const FOCUS: &str = "focus_tool_window";
const PARALLEL: &str = "allow_parallel";
/// Keys of a stored configuration that aren't its type's values.
const NOT_VALUES: [&str; 8] = [
    "name", "type", "env", "before", SHOW_PAGE, ACTIVATE, FOCUS, PARALLEL,
];

/// A step before a configuration launches (D-615), IntelliJ's "Before
/// launch" tasks. A step that fails stops the launch.
#[derive(Clone, Debug, PartialEq)]
pub enum BeforeLaunch {
    /// Build the configuration (its type's build).
    Build,
    /// Run another configuration, and wait for it to end.
    Run(String),
    /// Run a command line in the project's folder (IntelliJ's external
    /// tool), in a Run tab of its own, and wait for it to end (D-637).
    Command(String),
    /// Build the project (IntelliJ's "Build Project" step, D-637): the
    /// active profile's Build Project.
    BuildProject,
    /// Open a page in the browser (IntelliJ's "Launch Web Browser",
    /// D-637); not waited for.
    Browser(String),
}

impl BeforeLaunch {
    /// As stored: `build`, `run:<name>`, `command:<line>`.
    pub fn key(&self) -> String {
        match self {
            BeforeLaunch::Build => "build".into(),
            BeforeLaunch::Run(n) => format!("run:{n}"),
            BeforeLaunch::Command(c) => format!("command:{c}"),
            BeforeLaunch::BuildProject => "buildProject".into(),
            BeforeLaunch::Browser(u) => format!("browser:{u}"),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        if s == "build" {
            return Some(BeforeLaunch::Build);
        }
        if s == "buildProject" {
            return Some(BeforeLaunch::BuildProject);
        }
        if let Some(u) = s.strip_prefix("browser:") {
            return Some(BeforeLaunch::Browser(u.to_string()));
        }
        if let Some(n) = s.strip_prefix("run:") {
            return Some(BeforeLaunch::Run(n.to_string()));
        }
        s.strip_prefix("command:")
            .map(|c| BeforeLaunch::Command(c.to_string()))
    }

    /// As the dialog lists it.
    pub fn title(&self) -> String {
        match self {
            BeforeLaunch::Build => "Build".into(),
            BeforeLaunch::Run(n) => format!("Run '{n}'"),
            BeforeLaunch::Command(c) => format!("Run External Command: {c}"),
            BeforeLaunch::BuildProject => "Build Project".into(),
            BeforeLaunch::Browser(u) => format!("Launch Web Browser: {u}"),
        }
    }
}

/// Steps from their stored keys (unknown ones skipped).
pub fn parse_before<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<BeforeLaunch> {
    keys.into_iter().filter_map(BeforeLaunch::parse).collect()
}

/// How many temporary configurations are kept by default.
pub const TEMPORARY_LIMIT: usize = 5;

/// The limit as set (S19: IntelliJ's Temporary configurations limit).
static TEMPORARY_LIMIT_NOW: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(TEMPORARY_LIMIT);

/// The setting's key and its value applied.
pub const TEMPORARY_LIMIT_KEY: &str = "run.temporary_limit";

pub fn set_temporary_limit(n: usize) {
    TEMPORARY_LIMIT_NOW.store(n.max(1), std::sync::atomic::Ordering::Relaxed);
}

pub fn temporary_limit() -> usize {
    TEMPORARY_LIMIT_NOW.load(std::sync::atomic::Ordering::Relaxed)
}

/// `A=1;B=two` as pairs (blank entries and ones without `=` skipped).
pub fn parse_env(s: &str) -> Vec<(String, String)> {
    s.split(';')
        .filter_map(|e| {
            let (k, v) = e.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.to_string()))
        })
        .collect()
}

/// Split a command line as a shell would: spaces separate, quotes
/// (single or double) group, a backslash escapes the next character.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut any = false;
    let mut quote: Option<char> = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                any = true;
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The inverse of `split_args`: arguments with spaces or quotes quoted.
pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() {
                "''".to_string()
            } else if a
                .chars()
                .any(|c| c.is_whitespace() || "'\"\\$`".contains(c))
            {
                format!("'{}'", a.replace('\'', r#"'"'"'"#))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The project's configurations and the types they're made of.
#[derive(Default)]
pub struct RunConfigs {
    pub list: Vec<RunConfiguration>,
    /// The title bar's (by name).
    pub selected: Option<String>,
    pub types: Rc<Vec<ConfigType>>,
    /// The project's folder (working directories are relative to it).
    pub root: PathBuf,
    /// Configuration templates (S22, IntelliJ's Edit configuration
    /// templates): a type's values, environment, steps and options that
    /// new configurations of it start from; only those edited are kept.
    pub templates: Vec<RunConfiguration>,
}

/// The value key of a configuration's folder in Edit Configurations'
/// tree (S19, IntelliJ's folders), if it's in one.
pub const FOLDER: &str = "folder";

/// A configuration's folder, if it's in one.
pub fn tree_folder(c: &RunConfiguration) -> Option<&str> {
    c.values
        .get(FOLDER)
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
}

/// The value key of a debuggable configuration's debug adapter (its
/// `adapterID`; empty: the language's first).
pub const ADAPTER: &str = "adapter";

/// A working directory relative to `root` (empty for the root itself);
/// one elsewhere stays absolute.
pub fn relative(root: &Path, dir: &str) -> String {
    match Path::new(dir).strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => dir.to_string(),
    }
}

/// Where shared configurations live, in the project.
pub fn shared_file(root: &Path) -> PathBuf {
    root.join(".oxide").join("run.toml")
}

const PROJECT_DIR: &str = "$PROJECT_DIR$";

/// A type's template as it ships (S22): its defaults, named as the type.
pub fn default_template(t: &ConfigType) -> RunConfiguration {
    let mut values = t.defaults();
    if t.debug.is_some() {
        values.insert(ADAPTER.to_string(), String::new());
    }
    RunConfiguration {
        name: t.name.to_string(),
        kind: t.id.to_string(),
        values,
        env: String::new(),
        shared: false,
        temporary: false,
        detected: false,
        before: None,
        options: LaunchOptions::default(),
    }
}

impl RunConfigs {
    /// A type's template (S22): as edited, else as it ships.
    pub fn template(&self, kind: &str) -> Option<RunConfiguration> {
        self.templates
            .iter()
            .find(|t| t.kind == kind)
            .cloned()
            .or_else(|| self.kind(kind).map(default_template))
    }

    /// Every type's template, in the types' order (S22).
    pub fn all_templates(&self) -> Vec<RunConfiguration> {
        self.types
            .iter()
            .filter_map(|t| self.template(t.id))
            .collect()
    }

    /// Keep `templates`, only those that differ from how they ship.
    pub fn set_templates(&mut self, templates: Vec<RunConfiguration>) {
        let types = self.types.clone();
        self.templates = templates
            .into_iter()
            .filter(|t| {
                types
                    .iter()
                    .find(|k| k.id == t.kind)
                    .is_some_and(|k| default_template(k) != *t)
            })
            .collect();
    }

    pub fn kind(&self, id: &str) -> Option<&ConfigType> {
        self.types.iter().find(|t| t.id == id)
    }

    pub fn get(&self, name: &str) -> Option<&RunConfiguration> {
        self.list.iter().find(|c| c.name == name)
    }

    pub fn current(&self) -> Option<&RunConfiguration> {
        self.selected.as_deref().and_then(|n| self.get(n))
    }

    /// `base`, or `base (2)`… if taken.
    pub fn unique_name(&self, base: &str) -> String {
        if self.get(base).is_none() {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base} ({i})"))
            .find(|n| self.get(n).is_none())
            .expect("a free name")
    }

    /// The command for a configuration: its type's, with its name and
    /// environment.
    pub fn command(&self, root: &Path, c: &RunConfiguration) -> Result<RunConfig, String> {
        let t = self
            .kind(&c.kind)
            .ok_or_else(|| format!("Unknown configuration type \"{}\"", c.kind))?;
        let mut cmd = (t.command)(root, &c.values)?;
        cmd.name = c.name.clone();
        // The type's own variables (a test format's switch), then the
        // configuration's.
        cmd.env.extend(parse_env(&c.env));
        Ok(cmd)
    }

    /// The command running `c` with coverage (S14), writing `report`: its
    /// type's, with its name and environment, as [`command`](Self::command).
    pub fn coverage_command(
        &self,
        root: &Path,
        c: &RunConfiguration,
        report: &Path,
    ) -> Result<RunConfig, String> {
        let t = self
            .kind(&c.kind)
            .ok_or_else(|| format!("Unknown configuration type \"{}\"", c.kind))?;
        let make = t
            .coverage
            .as_ref()
            .ok_or_else(|| format!("{} configurations can't run with coverage", t.name))?;
        let mut cmd = make(root, &c.values, report)?;
        cmd.name = c.name.clone();
        cmd.env.extend(parse_env(&c.env));
        Ok(cmd)
    }

    /// The steps before `c` launches (D-615): its own, else its type's
    /// default (Build, when the type builds).
    pub fn before_launch(&self, c: &RunConfiguration) -> Vec<BeforeLaunch> {
        c.before.clone().unwrap_or_else(|| {
            // A pipeline's run is its build: not twice (D-1057).
            if c.kind != PIPELINE && self.kind(&c.kind).is_some_and(|t| t.build.is_some()) {
                vec![BeforeLaunch::Build]
            } else {
                Vec::new()
            }
        })
    }

    /// Whether running `step` before `name` would make a cycle (D-637):
    /// `step` is `name`, or launches it (as a step before it, or as a
    /// compound's member), however indirectly. IntelliJ refuses such a
    /// step ("Such cyclic dependencies are not allowed").
    pub fn would_cycle(&self, name: &str, step: &str) -> bool {
        let mut seen: Vec<String> = Vec::new();
        let mut todo = vec![step.to_string()];
        while let Some(n) = todo.pop() {
            if n == name {
                return true;
            }
            if seen.contains(&n) {
                continue;
            }
            seen.push(n.clone());
            let Some(c) = self.get(&n) else {
                continue;
            };
            if c.kind == COMPOUND {
                todo.extend(members(&c.values));
            }
            for s in self.before_launch(c) {
                if let BeforeLaunch::Run(o) = s {
                    todo.push(o);
                }
            }
        }
        false
    }

    /// How to build a configuration without running it (D-614), if its
    /// type can: its type's build, with its environment.
    pub fn build_command(
        &self,
        root: &Path,
        c: &RunConfiguration,
    ) -> Result<crate::builds::BuildCommand, String> {
        let t = self
            .kind(&c.kind)
            .ok_or_else(|| format!("Unknown configuration type \"{}\"", c.kind))?;
        let build = t
            .build
            .as_ref()
            .ok_or_else(|| format!("{} configurations don't build", t.name))?;
        let mut b = build(root, &c.values)?;
        b.add_env(&parse_env(&c.env));
        // A pipeline's headline is its name (D-1057).
        if b.title.is_empty() {
            b.title = c.name.clone();
        }
        Ok(b)
    }

    /// How to debug a configuration, if its type can.
    pub fn debug_plan(&self, root: &Path, c: &RunConfiguration) -> Result<DebugPlan, String> {
        let t = self
            .kind(&c.kind)
            .ok_or_else(|| format!("Unknown configuration type \"{}\"", c.kind))?;
        let debug = t
            .debug
            .as_ref()
            .ok_or_else(|| format!("{} configurations can't be debugged yet", t.name))?;
        let mut plan = debug(root, &c.values)?;
        plan.name = c.name.clone();
        let env = parse_env(&c.env);
        // The configuration's variables after the plan's own (D-458: a
        // test host's `VSTEST_HOST_DEBUG`), not in their place.
        if let Some(b) = &mut plan.build {
            b.env.extend(env.iter().cloned());
        }
        if !env.is_empty() {
            let launch = plan.launch;
            let vars: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            plan.launch = Box::new(move |out| {
                let mut v = launch(out)?;
                v["env"] = json!(vars);
                Ok(v)
            });
        }
        Ok(plan)
    }

    /// Every field of its type present (defaults where missing), so an
    /// editor showing them changes nothing until something is edited.
    pub fn complete(&self, c: &mut RunConfiguration) {
        if let Some(t) = self.kind(&c.kind) {
            for f in &t.fields {
                c.values
                    .entry(f.key.to_string())
                    .or_insert_with(|| f.default.to_string());
            }
            if t.debug.is_some() {
                c.values.entry(ADAPTER.to_string()).or_default();
            }
        }
    }

    /// The configuration for a runnable (a ▶): its type, name and values.
    pub fn for_runnable(
        &self,
        language: &str,
        file: &Path,
        run: &Runnable,
    ) -> Option<(String, String, Values)> {
        self.types.iter().find_map(|t| {
            let (lang, make) = t.runnables.as_ref()?;
            if *lang != language {
                return None;
            }
            let (name, values) = make(file, run)?;
            Some((t.id.to_string(), name, values))
        })
    }

    /// Select the configuration with this type and values, making a
    /// temporary one if there's none (the oldest temporary ones beyond
    /// five go). Returns its name.
    pub fn temporary(&mut self, kind: &str, name: &str, values: Values) -> String {
        // Over its type's template (S22): what the ▶ doesn't set comes
        // from it, as its environment, steps and options do.
        let template = self.templates.iter().find(|t| t.kind == kind).cloned();
        let mut values = match &template {
            Some(t) => {
                let mut v = t.values.clone();
                v.remove(FOLDER);
                v.extend(values);
                v
            }
            None => values,
        };
        if let Some(d) = values.get_mut(CWD)
            && !self.root.as_os_str().is_empty()
        {
            *d = relative(&self.root, d);
        }
        if let Some(c) = self
            .list
            .iter()
            .find(|c| c.kind == kind && c.values == values)
        {
            let n = c.name.clone();
            self.selected = Some(n.clone());
            return n;
        }
        let name = self.unique_name(name);
        self.list.push(RunConfiguration {
            name: name.clone(),
            kind: kind.to_string(),
            values,
            env: template.as_ref().map(|t| t.env.clone()).unwrap_or_default(),
            shared: false,
            temporary: true,
            detected: false,
            before: template.as_ref().and_then(|t| t.before.clone()),
            options: template.as_ref().map(|t| t.options).unwrap_or_default(),
        });
        while self.list.iter().filter(|c| c.temporary).count() > temporary_limit() {
            let oldest = self
                .list
                .iter()
                .position(|c| c.temporary)
                .expect("a temporary one");
            self.list.remove(oldest);
        }
        self.selected = Some(name.clone());
        name
    }

    /// Take the project's detected configurations (replacing the last
    /// ones): each goes before the others unless a configuration of the
    /// same name overrides it. Nothing selected yet: the first is.
    pub fn merge_detected(&mut self, found: Vec<RunConfiguration>) {
        self.list.retain(|c| !c.detected);
        let mut add: Vec<RunConfiguration> = found
            .into_iter()
            .filter(|f| self.get(&f.name).is_none())
            .map(|mut f| {
                f.detected = true;
                self.complete(&mut f);
                f
            })
            .collect();
        add.append(&mut self.list);
        self.list = add;
        if self.current().is_none() {
            self.selected = self.list.first().map(|c| c.name.clone());
        }
    }

    /// After an edit: a detected configuration that no longer matches what
    /// was detected becomes the user's (saved, overriding it).
    pub fn adopt_edited(&mut self, detected: &[RunConfiguration]) {
        for c in self.list.iter_mut().filter(|c| c.detected) {
            let mut plain = c.clone();
            plain.detected = true;
            if !detected.contains(&plain) {
                c.detected = false;
            }
        }
    }

    /// Keep a temporary configuration.
    pub fn save_temporary(&mut self, name: &str) {
        if let Some(c) = self.list.iter_mut().find(|c| c.name == name) {
            c.temporary = false;
        }
    }

    // ── Storage ─────────────────────────────────────────────────────────

    /// The shared configurations as `.oxide/run.toml`'s text: a
    /// `[[configuration]]` table each, paths in the project relative to
    /// `$PROJECT_DIR$`.
    pub fn shared_toml(&self, root: &Path) -> String {
        let root_s = root.to_string_lossy().to_string();
        // A string as TOML writes it (literal when that reads better).
        let quote = |s: &str| toml::Value::String(s.to_string()).to_string();
        let mut out = String::from(
            "# OxIDE run configurations shared with the project (Edit Configurations…).\n",
        );
        for (i, c) in self
            .list
            .iter()
            .filter(|c| c.shared && !c.temporary && !c.detected)
            .enumerate()
        {
            // Its name and type first, its values, then a pipeline's
            // steps as an array of inline tables, one a line (D-1060).
            let mut t = toml::Table::new();
            let mut steps = None;
            for (k, v) in &c.values {
                if NOT_VALUES.contains(&k.as_str()) {
                    continue;
                }
                if c.kind == PIPELINE && k == STEPS {
                    steps = Some(pipeline_steps(&c.values));
                    continue;
                }
                t.insert(k.clone(), v.replace(&root_s, PROJECT_DIR).into());
            }
            if !c.env.is_empty() {
                t.insert("env".into(), c.env.clone().into());
            }
            if let Some(b) = &c.before {
                t.insert(
                    "before".into(),
                    toml::Value::Array(b.iter().map(|s| s.key().into()).collect()),
                );
            }
            for (k, on) in c.options.pairs() {
                t.insert(k.into(), on.into());
            }
            if i > 0 {
                out.push('\n');
            }
            out.push_str("[[configuration]]\n");
            out.push_str(&format!(
                "name = {}\ntype = {}\n",
                quote(&c.name),
                quote(&c.kind)
            ));
            out.push_str(&toml::to_string(&t).unwrap_or_default());
            if let Some(steps) = steps {
                if steps.is_empty() {
                    out.push_str("steps = []\n");
                } else {
                    out.push_str("steps = [\n");
                    for st in steps {
                        let mut keys = vec![
                            format!("name = {}", quote(&st.name)),
                            format!(
                                "command = {}",
                                quote(&st.command.replace(&root_s, PROJECT_DIR))
                            ),
                        ];
                        if !st.cwd.is_empty() {
                            let cwd = st.cwd.replace(&root_s, PROJECT_DIR);
                            keys.push(format!("{STEP_CWD} = {}", quote(&cwd)));
                        }
                        if !st.env.is_empty() {
                            keys.push(format!("{STEP_ENV} = {}", quote(&st.env)));
                        }
                        if st.continue_on_failure {
                            keys.push(format!("{STEP_CONTINUE} = true"));
                        }
                        if !st.enabled {
                            keys.push(format!("{STEP_ENABLED} = false"));
                        }
                        out.push_str(&format!("  {{ {} }},\n", keys.join(", ")));
                    }
                    out.push_str("]\n");
                }
            }
        }
        out
    }

    /// Configurations from `.oxide/run.toml`'s text.
    pub fn parse_shared(text: &str, root: &Path) -> Result<Vec<RunConfiguration>, String> {
        let doc: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let root_s = root.to_string_lossy().to_string();
        let mut out = Vec::new();
        for t in doc
            .get("configuration")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_table())
        {
            let (Some(name), Some(kind)) = (
                t.get("name").and_then(|v| v.as_str()),
                t.get("type").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            let values = t
                .iter()
                .filter(|(k, _)| !NOT_VALUES.contains(&k.as_str()))
                .filter_map(|(k, v)| {
                    let s = match v {
                        toml::Value::String(s) => s.replace(PROJECT_DIR, &root_s),
                        toml::Value::Boolean(b) => b.to_string(),
                        toml::Value::Integer(i) => i.to_string(),
                        // An array of tables (a pipeline's steps, D-1059):
                        // JSON objects of their strings.
                        toml::Value::Array(a) => Value::Array(
                            a.iter()
                                .filter_map(|t| t.as_table())
                                .map(|t| {
                                    Value::Object(
                                        t.iter()
                                            .filter_map(|(k, v)| {
                                                let v = match v {
                                                    toml::Value::String(s) => Value::String(
                                                        s.replace(PROJECT_DIR, &root_s),
                                                    ),
                                                    toml::Value::Boolean(b) => Value::Bool(*b),
                                                    _ => return None,
                                                };
                                                Some((k.clone(), v))
                                            })
                                            .collect(),
                                    )
                                })
                                .collect(),
                        )
                        .to_string(),
                        _ => return None,
                    };
                    Some((k.clone(), s))
                })
                .collect();
            let mut values: Values = values;
            // A pipeline's steps as the dialog writes them (D-1059), so
            // an untouched one isn't a change.
            if kind == PIPELINE && values.contains_key(STEPS) {
                let steps = steps_value(&pipeline_steps(&values));
                values.insert(STEPS.into(), steps);
            }
            out.push(RunConfiguration {
                name: name.to_string(),
                kind: kind.to_string(),
                values,
                env: t
                    .get("env")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                shared: true,
                temporary: false,
                detected: false,
                before: t
                    .get("before")
                    .and_then(|v| v.as_array())
                    .map(|a| parse_before(a.iter().filter_map(|v| v.as_str()))),
                options: LaunchOptions::from_keys(|k| t.get(k).and_then(|v| v.as_bool())),
            });
        }
        Ok(out)
    }

    /// Write the shared ones (the file goes when there are none).
    pub fn save_shared(&self, root: &Path) -> std::io::Result<()> {
        let path = shared_file(root);
        if !self
            .list
            .iter()
            .any(|c| c.shared && !c.temporary && !c.detected)
        {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            return Ok(());
        }
        let text = self.shared_toml(root);
        if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)
    }

    /// The local and temporary ones and the selection, for the workspace
    /// state.
    pub fn local_json(&self) -> Value {
        json!({
            "configurations": self.list.iter().filter(|c| !c.detected && (!c.shared || c.temporary)).map(|c| json!({
                "name": c.name,
                "type": c.kind,
                "values": c.values,
                "env": c.env,
                "temporary": c.temporary,
                "before": c.before.as_ref().map(|b| b.iter().map(BeforeLaunch::key).collect::<Vec<_>>()),
                "options": c.options.pairs().into_iter().map(|(k, on)| (k.to_string(), json!(on))).collect::<serde_json::Map<_, _>>(),
            })).collect::<Vec<_>>(),
            "selected": self.selected,
            // Templates (S22).
            "templates": self.templates.iter().map(|c| json!({
                "type": c.kind,
                "values": c.values,
                "env": c.env,
                "before": c.before.as_ref().map(|b| b.iter().map(BeforeLaunch::key).collect::<Vec<_>>()),
                "options": c.options.pairs().into_iter().map(|(k, on)| (k.to_string(), json!(on))).collect::<serde_json::Map<_, _>>(),
            })).collect::<Vec<_>>(),
        })
    }

    /// Load: the shared file's, then the workspace state's (names already
    /// taken by shared ones skipped).
    pub fn load(&mut self, shared: Vec<RunConfiguration>, local: &Value) {
        self.list = shared;
        // Templates (S22): a type's, named as the type.
        let types = self.types.clone();
        self.templates = local["templates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let kind = c["type"].as_str()?;
                let t = types.iter().find(|t| t.id == kind)?;
                let mut out = default_template(t);
                if let Some(m) = c["values"].as_object() {
                    for (k, v) in m {
                        if let Some(v) = v.as_str() {
                            out.values.insert(k.clone(), v.to_string());
                        }
                    }
                }
                out.env = c["env"].as_str().unwrap_or("").to_string();
                out.before = c["before"]
                    .as_array()
                    .map(|a| parse_before(a.iter().filter_map(|v| v.as_str())));
                out.options = LaunchOptions::from_keys(|k| c["options"][k].as_bool());
                Some(out)
            })
            .collect();
        for c in local["configurations"].as_array().into_iter().flatten() {
            let (Some(name), Some(kind)) = (c["name"].as_str(), c["type"].as_str()) else {
                continue;
            };
            if self.get(name).is_some() {
                continue;
            }
            self.list.push(RunConfiguration {
                name: name.to_string(),
                kind: kind.to_string(),
                values: c["values"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                            .collect()
                    })
                    .unwrap_or_default(),
                env: c["env"].as_str().unwrap_or("").to_string(),
                shared: false,
                temporary: c["temporary"].as_bool().unwrap_or(false),
                detected: false,
                before: c["before"]
                    .as_array()
                    .map(|a| parse_before(a.iter().filter_map(|v| v.as_str()))),
                options: LaunchOptions::from_keys(|k| c["options"][k].as_bool()),
            });
        }
        // Older values brought up to date; working directories relative.
        let types = self.types.clone();
        for c in &mut self.list {
            if let Some(up) = types
                .iter()
                .find(|t| t.id == c.kind)
                .and_then(|t| t.upgrade)
            {
                up(&mut c.values);
            }
            if let Some(d) = c.values.get_mut(CWD)
                && !self.root.as_os_str().is_empty()
            {
                *d = relative(&self.root, d);
            }
        }
        self.selected = local["selected"]
            .as_str()
            .filter(|n| self.get(n).is_some())
            .map(str::to_string)
            .or_else(|| self.list.first().map(|c| c.name.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configs() -> RunConfigs {
        RunConfigs {
            types: Rc::new(vec![program_type()]),
            ..Default::default()
        }
    }

    fn values(program: &str) -> Values {
        [("program".to_string(), program.to_string())].into()
    }

    #[test]
    fn arguments_split_and_join_as_a_shell_would() {
        assert_eq!(
            split_args(r#"test --package "my app" -- 'a b' c\ d """#),
            ["test", "--package", "my app", "--", "a b", "c d", ""]
        );
        let args: Vec<String> = ["a", "b c", "it's", ""].map(String::from).into();
        assert_eq!(split_args(&join_args(&args)), args);
        assert_eq!(
            join_args(&["run".into(), "--bin".into(), "x".into()]),
            "run --bin x"
        );
        assert_eq!(
            parse_env("RUST_LOG=debug; A=1=2;;bad"),
            [
                ("RUST_LOG".into(), "debug".into()),
                ("A".into(), "1=2".into())
            ]
        );
    }

    #[test]
    fn temporary_configurations_are_reused_capped_and_saved() {
        let mut c = configs();
        let n = c.temporary("program", "Run a", values("a"));
        assert_eq!(n, "Run a");
        assert_eq!(c.selected.as_deref(), Some("Run a"));
        assert_eq!(
            c.temporary("program", "Run a", values("a")),
            "Run a",
            "the same one"
        );
        assert_eq!(
            c.temporary("program", "Run a", values("b")),
            "Run a (2)",
            "a new name"
        );
        c.save_temporary("Run a");
        for i in 0..6 {
            c.temporary("program", "T", values(&i.to_string()));
        }
        assert_eq!(
            c.list.iter().filter(|c| c.temporary).count(),
            TEMPORARY_LIMIT
        );
        assert!(c.get("Run a").is_some(), "a saved one stays");
        assert!(c.get("Run a (2)").is_none(), "the oldest temporary went");
        // The limit as set (S19).
        set_temporary_limit(2);
        c.temporary("program", "U", values("u"));
        assert_eq!(c.list.iter().filter(|c| c.temporary).count(), 2);
        set_temporary_limit(TEMPORARY_LIMIT);
    }

    #[test]
    fn commands_take_the_name_and_environment() {
        let mut c = configs();
        c.temporary("program", "Echo", values("echo"));
        c.list[0]
            .values
            .insert("args".into(), "hi 'two words'".into());
        c.list[0].env = "A=1".into();
        let cmd = c.command(Path::new("/p"), &c.list[0]).unwrap();
        assert_eq!(cmd.name, "Echo");
        assert_eq!(cmd.args, ["hi", "two words"]);
        assert_eq!(cmd.cwd, Path::new("/p"));
        assert_eq!(cmd.env, [("A".to_string(), "1".to_string())]);
        assert!(
            c.debug_plan(Path::new("/p"), &c.list[0]).is_err(),
            "Program can't debug"
        );
    }

    #[test]
    fn detected_ones_come_first_yield_to_saved_ones_and_become_the_users_when_edited() {
        let mut c = configs();
        c.temporary("program", "Mine", values("ls"));
        c.save_temporary("Mine");
        let found = |name: &str, p: &str| RunConfiguration {
            name: name.into(),
            kind: "program".into(),
            values: values(p),
            ..Default::default()
        };
        c.merge_detected(vec![found("Serve", "serve"), found("Mine", "other")]);
        let names: Vec<&str> = c.list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["Serve", "Mine"],
            "the saved Mine overrides the detected one"
        );
        assert!(c.list[0].detected && !c.list[1].detected);
        assert_eq!(c.get("Mine").unwrap().values["program"], "ls");
        // Not stored anywhere.
        assert!(!c.local_json().to_string().contains("Serve"));
        // Detecting again replaces them; an edit makes it the user's.
        let before = c.list.clone();
        c.merge_detected(vec![found("Serve", "serve")]);
        assert_eq!(c.list, before);
        let detected: Vec<RunConfiguration> =
            c.list.iter().filter(|c| c.detected).cloned().collect();
        c.list[0].env = "PORT=1".into();
        c.adopt_edited(&detected);
        assert!(!c.list[0].detected, "edited: the user's now");
        assert!(c.local_json().to_string().contains("Serve"));
    }

    /// A compound (D-617) names its configurations, one a line, and has
    /// no command or steps of its own.
    #[test]
    fn launch_options_and_new_steps_are_kept_and_cycles_found() {
        let mut c = RunConfigs::default();
        let with = |name: &str, before: Vec<BeforeLaunch>| RunConfiguration {
            name: name.into(),
            kind: "program".into(),
            shared: true,
            before: Some(before),
            options: LaunchOptions {
                show_page: true,
                activate: false,
                focus: true,
                parallel: true,
            },
            ..Default::default()
        };
        c.list = vec![
            with(
                "A",
                vec![
                    BeforeLaunch::Run("B".into()),
                    BeforeLaunch::BuildProject,
                    BeforeLaunch::Browser("http://localhost:3000".into()),
                ],
            ),
            with("B", vec![BeforeLaunch::Run("Both".into())]),
            RunConfiguration {
                name: "Both".into(),
                kind: COMPOUND.into(),
                values: Values::from([(MEMBERS.to_string(), "C\nA".to_string())]),
                ..Default::default()
            },
        ];
        let root = Path::new("/p");
        let text = c.shared_toml(root);
        assert!(text.contains("allow_parallel = true"), "{text}");
        assert!(!text.contains("allow_parallel = \"true\""));
        let back = RunConfigs::parse_shared(&text, root).unwrap();
        assert_eq!(back[0].options, c.list[0].options);
        assert_eq!(back[0].before, c.list[0].before);
        assert!(back[0].values.is_empty(), "options aren't values");
        // The workspace state's.
        c.list[0].shared = false;
        let mut d = RunConfigs::default();
        d.load(Vec::new(), &c.local_json());
        assert_eq!(d.get("A").unwrap().options, c.list[0].options);
        // Cycles: B launches Both, which launches A.
        assert!(c.would_cycle("A", "B"));
        assert!(c.would_cycle("A", "A"));
        assert!(!c.would_cycle("B", "C"));
        assert_eq!(LaunchOptions::default().pairs(), []);
    }

    #[test]
    fn a_compound_lists_what_it_runs() {
        let c = RunConfigs {
            types: Rc::new(vec![program_type(), compound_type()]),
            ..Default::default()
        };
        let mut v = Values::new();
        v.insert(MEMBERS.into(), "Serve\n\n Watch \n".into());
        assert_eq!(members(&v), ["Serve", "Watch"]);
        let compound = RunConfiguration {
            name: "Both".into(),
            kind: COMPOUND.into(),
            values: v,
            ..Default::default()
        };
        assert_eq!(
            c.command(Path::new("/p"), &compound).unwrap_err(),
            "Runs 2 configurations together"
        );
        assert!(c.before_launch(&compound).is_empty());
        assert!(c.debug_plan(Path::new("/p"), &compound).is_err());
    }

    /// A build pipeline (D-1057): its steps from `Name: command` lines,
    /// built as a build of those steps (named after the configuration,
    /// each in its folder with its environment), with no Build step of
    /// its own before it.
    #[test]
    fn a_pipeline_builds_its_steps() {
        let c = RunConfigs {
            types: Rc::new(vec![program_type(), pipeline_type()]),
            ..Default::default()
        };
        let step = |name: &str, command: &str| PipelineStep {
            name: name.into(),
            command: command.into(),
            ..Default::default()
        };
        let steps = [
            step("Build: release", "make release"),
            step("Sign it", "codesign -s \"My ID\" app"),
            step("make dmg", "make dmg"),
        ];
        let mut v = Values::new();
        v.insert(STEPS.into(), steps_value(&steps));
        v.insert(CWD.into(), "dist".into());
        // A colon in a name is the name's (D-1059).
        assert_eq!(pipeline_steps(&v), steps);
        // An old line: its name up to the first colon; no name,
        // its command's.
        assert_eq!(
            PipelineStep::from_row(" Sign it:  codesign x "),
            step("Sign it", "codesign x")
        );
        assert_eq!(
            PipelineStep::from_row("make dmg"),
            step("make dmg", "make dmg")
        );
        // A value from before D-1059 (a line each) still reads.
        let mut old = Values::new();
        old.insert(STEPS.into(), "Build: make release\n\n make dmg \n".into());
        assert_eq!(
            pipeline_steps(&old),
            [step("Build", "make release"), step("make dmg", "make dmg")]
        );
        let p = RunConfiguration {
            name: "Release".into(),
            kind: PIPELINE.into(),
            values: v,
            env: "MODE=ship".into(),
            ..Default::default()
        };
        assert_eq!(
            c.command(Path::new("/p"), &p).unwrap_err(),
            "Runs 3 steps in the Build window"
        );
        assert!(c.before_launch(&p).is_empty());
        let b = c.build_command(Path::new("/p"), &p).unwrap();
        assert_eq!(b.title, "Release");
        let s = &b.steps[1];
        assert_eq!(s.title, "Sign it");
        assert_eq!(s.config.program, "codesign");
        assert_eq!(s.config.args, ["-s", "My ID", "app"]);
        assert_eq!(s.config.cwd, Path::new("/p/dist"));
        assert_eq!(s.config.env, [("MODE".to_string(), "ship".to_string())]);
        // None: nothing to build.
        let empty = RunConfiguration {
            values: Values::new(),
            ..p
        };
        assert!(c.build_command(Path::new("/p"), &empty).is_err());
    }

    /// A pipeline's steps in `.oxide/run.toml` (D-1059, D-1060): an
    /// array of inline tables, one a line, each a name and a command
    /// (paths in the project as `$PROJECT_DIR$`), read back as they were.
    #[test]
    fn a_pipelines_steps_are_tables_in_the_project_file() {
        let root = Path::new("/work/app");
        let steps = vec![
            PipelineStep {
                name: "Build: release".into(),
                command: "make release".into(),
                ..Default::default()
            },
            PipelineStep {
                name: "Package".into(),
                command: "\"/work/app/tools/package.sh\" --fast".into(),
                cwd: "/work/app/dist".into(),
                env: "MODE=ship".into(),
                continue_on_failure: true,
                enabled: false,
            },
        ];
        let mut values = Values::new();
        values.insert(STEPS.into(), steps_value(&steps));
        let c = RunConfigs {
            types: Rc::new(vec![pipeline_type()]),
            list: vec![RunConfiguration {
                name: "Release".into(),
                kind: PIPELINE.into(),
                values,
                shared: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = c.shared_toml(root);
        assert!(
            text.contains(
                "steps = [\n  { name = \"Build: release\", command = \"make release\" },\n"
            ),
            "{text}"
        );
        assert!(text.contains("$PROJECT_DIR$/tools/package.sh"), "{text}");
        let back = RunConfigs::parse_shared(&text, root).unwrap();
        assert_eq!(pipeline_steps(&back[0].values), steps);
    }

    /// The project's `.oxide/run.toml` is as OxIDE writes it (D-1060):
    /// saving from Edit Configurations leaves it as it is. Set
    /// `OXIDE_WRITE_RUN_TOML` to write the expected text out instead.
    #[test]
    fn the_projects_run_toml_is_as_oxide_writes_it() {
        let text = include_str!("../../../.oxide/run.toml");
        let root = Path::new("/my projects/OxIDE");
        let c = RunConfigs {
            types: Rc::new(vec![program_type(), pipeline_type()]),
            list: RunConfigs::parse_shared(text, root).unwrap(),
            ..Default::default()
        };
        let written = c.shared_toml(root);
        if let Some(out) = std::env::var_os("OXIDE_WRITE_RUN_TOML") {
            std::fs::write(out, &written).unwrap();
        }
        assert_eq!(written, text);
    }

    /// The project's own pipelines (`.oxide/run.toml`): they load, and
    /// The app task's steps (the repository's xtask), run from the project
    /// by the build tool on `PATH`.
    #[test]
    fn the_projects_app_pipelines_load() {
        let text = include_str!("../../../.oxide/run.toml");
        let c = RunConfigs {
            types: Rc::new(vec![program_type(), pipeline_type()]),
            list: RunConfigs::parse_shared(text, Path::new("/my projects/OxIDE")).unwrap(),
            ..Default::default()
        };
        for (name, n) in [("OxIDE.app (signed)", 6), ("OxIDE.app (release)", 8)] {
            let p = c.get(name).unwrap();
            let b = c.build_command(Path::new("/my projects/OxIDE"), p).unwrap();
            assert_eq!(b.steps.len(), n, "{name}");
            let first = &b.steps[0];
            assert!(!first.config.program.contains('/'));
            assert_eq!(first.config.args, ["xtask", "app", "build"]);
            assert_eq!(first.config.cwd, Path::new("/my projects/OxIDE"));
            assert_eq!(
                b.steps.last().unwrap().config.args,
                ["xtask", "app", "check"]
            );
        }
    }

    #[test]
    fn shared_ones_go_to_the_project_file_the_rest_to_the_state() {
        let root = Path::new("/work/app");
        let mut c = configs();
        c.temporary("program", "Serve", values("/work/app/target/debug/app"));
        c.save_temporary("Serve");
        c.list[0].shared = true;
        c.list[0].env = "PORT=8080".into();
        c.temporary("program", "Local", values("ls"));
        c.save_temporary("Local");
        c.temporary("program", "Temp", values("pwd"));
        let text = c.shared_toml(root);
        assert!(text.contains("$PROJECT_DIR$/target/debug/app"), "{text}");
        assert!(!text.contains("Local") && !text.contains("Temp"));
        let shared = RunConfigs::parse_shared(&text, Path::new("/elsewhere/app")).unwrap();
        assert_eq!(shared.len(), 1);
        assert_eq!(
            shared[0].values["program"],
            "/elsewhere/app/target/debug/app"
        );
        assert_eq!(shared[0].env, "PORT=8080");
        // Steps before launch (D-615) are kept both ways.
        c.list[0].before = Some(vec![
            BeforeLaunch::Build,
            BeforeLaunch::Run("Local".into()),
            BeforeLaunch::Command("make assets".into()),
        ]);
        c.list[1].before = Some(Vec::new());
        let text = c.shared_toml(root);
        assert!(text.contains("\"run:Local\""), "{text}");
        let local = c.local_json();
        let mut back = configs();
        back.load(RunConfigs::parse_shared(&text, root).unwrap(), &local);
        assert_eq!(back.list, c.list);
        assert_eq!(back.selected.as_deref(), Some("Temp"));
    }

    /// Templates (S22): a ▶'s configuration starts from its type's, the
    /// ▶'s own values over it; only edited ones are kept, and they're
    /// saved with the workspace.
    #[test]
    fn templates_start_new_configurations() {
        let mut c = configs();
        let t = c.template("program").unwrap();
        assert_eq!(t.name, "Program");
        c.set_templates(vec![t.clone()]);
        assert!(c.templates.is_empty(), "as it ships: not kept");
        let mut edited = t;
        edited.values.insert("args".into(), "--verbose".into());
        edited.env = "RUST_LOG=debug".into();
        c.set_templates(vec![edited]);
        assert_eq!(c.templates.len(), 1);
        let name = c.temporary("program", "Run it", values("./it"));
        let made = c.get(&name).unwrap();
        assert_eq!(made.values.get("program").map(String::as_str), Some("./it"));
        assert_eq!(
            made.values.get("args").map(String::as_str),
            Some("--verbose")
        );
        assert_eq!(made.env, "RUST_LOG=debug");
        // The same ▶ again: the same configuration.
        assert_eq!(c.temporary("program", "Run it", values("./it")), name);
        // Saved and read back.
        let json = c.local_json();
        let mut again = configs();
        again.load(Vec::new(), &json);
        assert_eq!(again.templates, c.templates);
    }
}
