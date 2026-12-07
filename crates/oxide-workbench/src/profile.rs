//! Profiles (D-070, ADR 0006): a language's tooling (its build tool,
//! project model and commands) as contributions. A profile is picked when
//! it fits the project; the languages themselves (`crate::language`) are
//! installed separately and active everywhere. The platform never names a
//! language or tool; the Rust profile (Cargo) is the first, TypeScript
//! next.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};

use crate::ToolWindow;
use crate::language::FileIcon;
use crate::settings::Settings;

/// A profile: detects whether it fits a project and contributes tooling
/// for it.
pub trait LanguageProfile {
    /// Stable id, e.g. `"rust"`.
    fn id(&self) -> &'static str;
    /// Shown in the profile switcher, e.g. `"Rust"`.
    fn name(&self) -> &'static str;
    /// Does this profile fit the project at `root`?
    fn detect(&self, root: &Path) -> bool;
    /// Contributions for that project, made when the profile is activated.
    fn activate(&self, root: &Path) -> Contributions;
    /// The project a file belongs to, if this profile can tell (e.g. its
    /// build tool's workspace), for opening a single file (D-127).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        let _ = file;
        None
    }
    /// A tool's own project file or bundle opened (an IDE's project, which
    /// may be a folder on disk): the folder to open instead, and project
    /// settings that remember it was this one (ADR 0016: an Xcode project
    /// opens its folder with it active).
    fn opens_as(&self, path: &Path) -> Option<OpensAs> {
        let _ = path;
        None
    }

    /// Its pages in the documentation (D-431): what it adds and how to use
    /// it. Whether or not the project chose it.
    fn docs(&self) -> Vec<crate::docs::DocPage> {
        Vec::new()
    }

    /// Always on (D-896): active in every project it detects (a tool
    /// installed on the machine, not a kind of project), whatever profiles
    /// the project chose, and not offered in the profile picker.
    fn always(&self) -> bool {
        false
    }
}

/// What opening a tool's project file opens (see
/// [`LanguageProfile::opens_as`]).
#[derive(Clone, Debug, PartialEq)]
pub struct OpensAs {
    pub root: PathBuf,
    /// Project settings to set once it's open (keys and values).
    pub settings: Vec<(&'static str, serde_json::Value)>,
}

/// What opening `path` opens: a profile's answer for its project files,
/// else [`project_root`]'s folder with nothing to set.
pub fn opens_as(profiles: &[Box<dyn LanguageProfile>], path: &Path) -> OpensAs {
    profiles
        .iter()
        .find_map(|p| p.opens_as(path))
        .unwrap_or_else(|| OpensAs {
            root: project_root(profiles, path),
            settings: Vec::new(),
        })
}

/// The project to open for `path`: a folder is itself; for a file, the
/// first profile that knows its project, else the nearest folder above it
/// with `.git`, else its folder (D-127).
pub fn project_root(profiles: &[Box<dyn LanguageProfile>], path: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    if let Some(root) = profiles.iter().find_map(|p| p.project_root(path)) {
        return root;
    }
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    path.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// What a profile adds to the workbench: a build tool's features, on top
/// of the languages (`crate::language`, ADR 0006).
#[derive(Default)]
pub struct Contributions {
    pub tool_windows: Vec<ToolWindow>,
    /// Actions with a title and optional keys; handled by a task's
    /// `perform`.
    pub actions: Vec<(Action, String, Option<String>)>,
    /// Background work (e.g. project sync), started on the first frame.
    pub tasks: Vec<Box<dyn BackgroundTask>>,
    /// Folder names to leave out of the project view and search (build
    /// output, e.g. `target`).
    pub excluded_dirs: Vec<&'static str>,
    /// Its project files and how the project is loaded from them again
    /// (S22: IntelliJ's reload after changes in the build scripts, and
    /// the Load Changes button).
    pub project_reload: Option<ProjectReload>,
    /// File nesting rules for the tool's files (S22), as the setting's
    /// rows: `Cargo.toml: Cargo.lock`.
    pub nested_files: Vec<&'static str>,
    /// What folders are from their names and what's beside them (D-382):
    /// sources, tests, resources (`src` beside `Cargo.toml`).
    pub folder_kinds: Vec<oxide_ui::tree::KindOf>,
    /// Icons for the tool's project files (manifests, lock files; D-112).
    pub file_icons: Vec<FileIcon>,
    /// Settings merged over a language server's own, by its
    /// `language_id` (e.g. the tool's linter on save).
    pub server_settings: Vec<(&'static str, serde_json::Value)>,
    /// Settings it declares, and how they configure language servers
    /// (D-160).
    pub settings: Vec<crate::settings::SettingDef>,
    pub server_config: Vec<crate::language::ServerConfig>,
    /// Environment variables for coding agents working on the project
    /// (D-267): e.g. one build folder shared with their worktrees.
    pub agent_env: Vec<(String, String)>,
    /// Live previews of the tool's files (D-333).
    pub live_previews: Vec<crate::live_preview::LivePreviewContribution>,
    /// Other views of the project beside its files, in the Project tool
    /// window's view switch (ADR 0016: Xcode's navigator).
    pub project_views: Vec<ProjectView>,
    /// Checkboxes in the gutter for things in files it turns on and off
    /// in settings (D-602: Cargo's features).
    pub gutter_toggles: Vec<GutterToggles>,
    /// Choices in the status bar (D-602: the target analysed for).
    pub status_choices: Vec<StatusChoice>,
    /// Its REPLs (D-913: Rust's evcxr): Tools ▸ Open REPL starts one in a
    /// Terminal session, and Send Selection to REPL types into it.
    pub repls: Vec<Repl>,
    /// How the project builds (D-614): Build ▸ Build Project (⌘F9), from
    /// the settings (a profile chosen in them).
    pub build: Option<ProjectBuild>,
    /// The project's libraries (S25: a package's dependencies), for the
    /// Project view's External Libraries: each one's name and folder.
    pub libraries: Option<Libraries>,
    /// Commands Run Anything offers and runs (D-618).
    pub run_anything: Vec<RunAnything>,
    /// The configuration running the tests in a file or folder (D-621),
    /// or in several selected files (D-633): the Project tree's Run '…'.
    /// Asked about files only when their ▶s include a test; several paths
    /// are always files.
    pub tests_in: Option<TestsIn>,
    /// Checks the Commit window runs on the files being committed
    /// (D-652): Rust's Run rustfmt.
    pub commit_checks: Vec<CommitCheck>,
    /// Formatters Reformat Code and formatting on save use for files of
    /// theirs, ahead of the language server, when they give a command
    /// (D-1075: rustfmt with the Code Style's options, where Rust's server
    /// formats without them).
    pub formatters: Vec<Formatter>,
    /// Notifications over the editors for files (D-753, IntelliJ's
    /// `EditorNotificationProvider`): a file in no project of the tool's.
    pub editor_notices: Vec<EditorNotice>,
    /// Items New ▸ makes (D-752): a tool's project (a new crate).
    pub new_items: Vec<crate::language::NewItem>,
    /// Rows in the Project view's menu for files of these names (D-753:
    /// Attach Cargo Project on a `Cargo.toml`).
    pub file_actions: Vec<FileAction>,
    /// Environment variables for everything run for the project, from the
    /// settings, under the user's own (D-754: the toolchain chosen).
    pub run_env: Option<RunEnv>,
    /// The project's modules and dependencies as the build tool sees
    /// them, for agents (D-692: `get_project_modules`,
    /// `get_project_dependencies`).
    pub project_model: Option<ProjectModel>,
    /// Its build files (D-703): files whose change makes the build, or a
    /// language server's check on saving, run new code (a build script,
    /// the manifest, the tool's configuration). A name (`build.rs`), a
    /// path ending (`.cargo/config.toml`) or `*` and an ending
    /// (`*.csproj`). An agent's write of one makes the next check that
    /// saving starts ask first (the user's choice), unless brave mode is
    /// on.
    pub build_files: Vec<&'static str>,
    /// Its inspections (D-710): a manifest's checks.
    pub inspections: Vec<crate::inspections::InspectionContribution>,
    /// Completion in the tool's files (D-720: a manifest's names and
    /// versions), asked beside the language server's and taking over
    /// where it answers.
    pub completions: Vec<CompletionSource>,
    /// Checks of code pasted into the files they serve (S23), each
    /// offering changes elsewhere (a dependency to add).
    pub paste_checks: Vec<PasteCheck>,
    /// Tabs of the Problems tool window (S23), each listing what its
    /// check finds.
    pub problem_tabs: Vec<ProblemsTab>,
    /// Go to Declaration in the tool's files (D-720: a manifest's paths
    /// and features), asked before the language server.
    pub definitions: Vec<DefinitionSource>,
    /// What it shows in the Services tool window (D-896): its nodes, their
    /// actions and details. Parked with the tasks while inactive.
    pub services: Vec<Box<dyn crate::services_window::ServiceProvider>>,
}

/// A profile's environment from the settings (see
/// [`Contributions::run_env`]).
pub type RunEnv = fn(&Settings) -> Vec<(String, String)>;

/// A tool's project files and its reload (S22): the files' names, the
/// button's tip ("Load Cargo Changes") and the action that reloads.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectReload {
    pub names: Vec<&'static str>,
    pub title: &'static str,
    pub action: Action,
}

impl ProjectReload {
    pub fn applies(&self, path: &Path) -> bool {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| self.names.contains(&n))
    }
}

/// A row in the Project view's menu for files named so (D-753): its title,
/// and the action performed, its id `prefix` and the file's path (a
/// profile's task handles it in `perform`).
#[derive(Clone, Debug)]
pub struct FileAction {
    /// The files it's for: names (`Cargo.toml`), or `*` and an ending
    /// (`*.rs`); `/` for any folder.
    pub names: Vec<&'static str>,
    pub title: &'static str,
    pub prefix: &'static str,
    /// A submenu it goes in (S22: RustRover's Rust ▸), else the menu.
    pub submenu: Option<&'static str>,
    /// What it does instead of performing `prefix` and the path (S22).
    pub run: Option<FileRun>,
}

impl FileAction {
    /// For `name`, a folder or not.
    pub fn applies(&self, name: &str, is_dir: bool) -> bool {
        self.names.iter().any(|n| {
            if is_dir {
                *n == "/"
            } else if let Some(end) = n.strip_prefix('*') {
                name.ends_with(end)
            } else {
                *n == name
            }
        })
    }
}

/// A Project view row's work other than its prefix's (S22).
#[derive(Clone, Debug)]
pub enum FileRun {
    /// An action, as from the menus (Reformat Cargo Project).
    Action(Action),
    /// A language's editor command on the whole file, opened (Share in
    /// Playground).
    Command(Action),
    /// Reformat Code on the file (the language's formatter).
    Reformat,
}

/// A file a task asks the user to choose (D-753), with the window's file
/// panel: the action performed on it, its id `prefix` and the path.
#[derive(Clone, Debug, PartialEq)]
pub struct ChooseFile {
    pub title: String,
    /// Extensions it may have (none: any file); `names` given, only those
    /// names (a `Cargo.toml`).
    pub extensions: Vec<&'static str>,
    pub prefix: String,
}

/// A notification over the editors for the active file (D-753): what it
/// says for a file, if anything, and when to ask again.
#[derive(Clone)]
pub struct EditorNotice {
    /// For a file and the settings. Asked when the active file, the
    /// settings or `generation` change, never each frame.
    pub notice: NoticeFor,
    /// Bumped when what `notice` reads besides those changes (a sync).
    pub generation: Rc<dyn Fn() -> u64>,
}

/// What a notice says for a file and the settings.
pub type NoticeFor = Rc<dyn Fn(&Path, &Settings) -> Option<Notice>>;

/// A notification over the editors (D-750): its text, its links, and
/// whether it warns (Safe Mode) or informs.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub links: Vec<(String, NoticeLink)>,
    pub warning: bool,
}

/// What a notice's link does.
#[derive(Clone, Debug, PartialEq)]
pub enum NoticeLink {
    /// Performed as from a menu (a profile's task handles its own).
    Action(Action),
    /// A page (and section) of the documentation.
    Doc(&'static str),
    /// A page of Settings (D-754: Set up toolchain).
    Settings(&'static str),
}

/// How a build tool describes the project (D-692): its modules and its
/// resolved dependencies, as text for an agent. Called on a worker, with
/// the project's folder; may run the tool.
#[derive(Clone, Copy)]
pub struct ProjectModel {
    pub modules: fn(&Path) -> Result<String, String>,
    pub dependencies: fn(&Path) -> Result<String, String>,
}

/// Whether a file is one of these: by name, or by extension (both
/// empty: any).
pub fn file_is(names: &[&str], extensions: &[&str], path: &Path) -> bool {
    if names.is_empty() && extensions.is_empty() {
        return true;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    names.contains(&name) || extensions.contains(&ext)
}

/// A profile's completion (see [`Contributions::completions`]): given the
/// file, its text and the caret (bytes), the items there, or `None` when
/// the caret isn't somewhere it completes (the language server's then
/// show). Runs off the UI thread, and may wait (a download).
#[derive(Clone)]
pub struct CompletionSource {
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub complete: CompleteFn,
    /// Its items join the language server's instead of replacing them
    /// (S23: crates not yet depended on, beside the server's names).
    pub adds: bool,
}

/// Text put into another file (S23), by a completion item when it's
/// accepted or a paste check's offer when it's taken: at the start of
/// 0-based `line`, or appended (on a line of its own) past the end. Into
/// the file's editor if it's open (undoable), else on disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileInsert {
    pub path: PathBuf,
    pub line: usize,
    pub text: String,
}

/// A check of pasted code (S23): given the file and the text pasted, run
/// off the UI thread (it may wait for a download), what it offers. Those
/// offered are listed in a dialog titled `title` under `prompt`, each
/// ticked; OK makes the ticked ones' inserts. `setting` (a boolean) turns
/// it off.
#[derive(Clone)]
pub struct PasteCheck {
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub title: &'static str,
    pub prompt: &'static str,
    pub setting: Option<&'static str>,
    pub check: PasteCheckFn,
}

/// See [`PasteCheck::check`].
pub type PasteCheckFn = std::sync::Arc<dyn Fn(&Path, &str) -> Vec<PasteOffer> + Send + Sync>;

/// What a paste check offers: its row in the dialog and what taking it
/// puts where.
#[derive(Clone, Debug, PartialEq)]
pub struct PasteOffer {
    pub title: String,
    pub inserts: Vec<FileInsert>,
}

/// See [`CompletionSource::complete`].
pub type CompleteFn =
    std::sync::Arc<dyn Fn(&Path, &str, usize) -> Option<Vec<SourceItem>> + Send + Sync>;

/// A completion item a profile gives: what it shows, what it inserts over
/// `replace` (bytes in the text it was given), and how it sorts (`sort`,
/// ascending; ties by label).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceItem {
    pub label: String,
    pub detail: String,
    pub documentation: Option<String>,
    pub insert: String,
    pub replace: std::ops::Range<usize>,
    /// LSP `CompletionItemKind`.
    pub kind: Option<u32>,
    pub sort: String,
    pub preselect: bool,
    /// Put into other files when it's accepted (S23).
    pub also: Vec<FileInsert>,
    /// `insert` is a snippet (`$1`, `$0`; S25).
    pub snippet: bool,
    /// Other edits in the file made with it (bytes of the text it was
    /// given, before `replace`; S25: a postfix template's expression
    /// taken away).
    pub additional: Vec<(std::ops::Range<usize>, String)>,
}

/// A profile's Go to Declaration (see [`Contributions::definitions`]):
/// given the file, its text and the caret (bytes), where to go (a file,
/// its 0-based line and column), or `None` (the language server's then).
/// Runs off the UI thread.
#[derive(Clone)]
pub struct DefinitionSource {
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub find: FindDefinition,
}

/// See [`DefinitionSource::find`].
pub type FindDefinition =
    std::sync::Arc<dyn Fn(&Path, &str, usize) -> Option<(PathBuf, usize, usize)> + Send + Sync>;

/// A profile's commit check (D-652), as a `CheckinHandlerFactory`: its
/// title in Commit Options, the per-project setting that turns it on, and
/// what runs it. `prepare` (on the UI thread, with the settings) gives the
/// work, which runs off it on the files being committed (absolute paths),
/// may change them on disk, and says what went wrong.
#[derive(Clone)]
pub struct CommitCheck {
    pub title: &'static str,
    pub setting: &'static str,
    pub prepare: PrepareCheck,
}

/// A formatter a profile runs on a file's text (D-1075): `command` (on the
/// UI thread, with the settings and the file) gives the program, its
/// arguments and the folder it runs in, or nothing to leave the file to
/// the language server. The text goes to its standard input; what it
/// writes to its standard output is the text formatted. It formats the
/// whole file, selection or not.
#[derive(Clone)]
pub struct Formatter {
    /// The files it's for, by extension (`rs`).
    pub extensions: Vec<&'static str>,
    pub command: FormatterCommand,
}

/// A [`Formatter`]'s command for a file, as the settings have it.
pub type FormatterCommand = Rc<dyn Fn(&Settings, &Path) -> Option<FormatCommand>>;

/// The command a [`Formatter`] runs.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Where it runs (where it finds its configuration).
    pub dir: PathBuf,
}

/// A tab a profile adds to the Problems tool window (S23, RustRover's
/// Rustfmt): `prepare` (on the UI thread, with the settings and the
/// project's root) gives the check, run off it when the tab is shown and
/// again after files are saved while it is; what it finds is listed by
/// file, as the other tabs are.
#[derive(Clone)]
pub struct ProblemsTab {
    pub title: &'static str,
    pub prepare: PrepareProblems,
}

/// See [`ProblemsTab::prepare`].
pub type PrepareProblems = Rc<dyn Fn(&Settings, &Path) -> ProblemsWork>;

/// A Problems tab's check: each file's problems.
pub type ProblemsWork = Box<dyn FnOnce() -> Vec<(PathBuf, Vec<oxide_lsp::Diagnostic>)> + Send>;

/// How a commit check makes its work (see [`CommitCheck::prepare`]).
pub type PrepareCheck = Rc<dyn Fn(&Settings, &Path) -> CheckWork>;

/// A commit check's work: run on the files being committed.
pub type CheckWork = Box<dyn FnOnce(&[PathBuf]) -> Result<(), CheckFailure> + Send>;

/// Why a commit check failed: the dialog's title, the file it was on,
/// and what was said (its first line shown, the rest as details).
#[derive(Clone, Debug, PartialEq)]
pub struct CheckFailure {
    pub title: String,
    pub header: Option<String>,
    pub message: String,
}

/// The configuration for the tests in some paths (see
/// [`Contributions::tests_in`]).
pub type TestsIn = fn(&[std::path::PathBuf]) -> Option<RunRequest>;

/// How a project builds (see [`Contributions::build`]).
pub type ProjectBuild = Rc<dyn Fn(&Settings) -> Option<crate::builds::BuildCommand>>;

/// See [`Contributions::libraries`].
pub type Libraries = Rc<dyn Fn(&Settings) -> Vec<(String, PathBuf)>>;

/// A tool's commands in Run Anything (D-618): what it suggests for what's
/// typed, and the configuration that runs a command line starting with
/// its word.
#[derive(Clone)]
pub struct RunAnything {
    /// The word a command starts with (a tool's name).
    pub word: &'static str,
    /// Command lines to suggest (the tool's commands, the project's
    /// targets), whole: filtered by what's typed.
    pub suggestions: Rc<dyn Fn() -> Vec<String>>,
    /// The configuration running a command line (its type and values).
    pub configuration: fn(&str) -> Option<RunRequest>,
    /// An action that opens Run Anything with the word typed (the
    /// profile's "Execute … Command" button).
    pub action: Option<Action>,
    /// Completions of a line being typed (D-639), whole lines, as
    /// intellij-rust's `RsRunAnythingProvider.getValues`: given what's
    /// typed (starting with the word, or a start of it), the tool's
    /// commands, a command's options, or an option's values.
    pub complete: Option<CompleteLine>,
}

/// Checkboxes in the gutter (D-602): items a file names that settings
/// turn on and off; a click flips one.
#[derive(Clone)]
pub struct GutterToggles {
    /// Files it marks: by name, or by extension.
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    /// A file's items: (0-based line, item), from its name and text.
    pub find: fn(&str, &str) -> Vec<(usize, String)>,
    /// Whether an item is on.
    pub is_on: IsOn,
    /// Turn an item on or off.
    pub set: SetItem,
    /// What an item is, for its tooltip ("Feature").
    pub what: &'static str,
    /// Bumped when what `is_on` reads besides the settings changes (a
    /// sync), so the checkboxes are worked out again.
    pub generation: Rc<dyn Fn() -> u64>,
}

/// Whether a gutter checkbox's item is on.
pub type IsOn = Rc<dyn Fn(&Settings, &str) -> bool>;
/// Turn a gutter checkbox's item on or off.
pub type SetItem = Rc<dyn Fn(&mut Settings, &str, bool)>;
/// Choose a status choice's value.
pub type Choose = Rc<dyn Fn(&mut Settings, &str)>;

/// A status choice's rows, (value, label), and which is current.
pub type Choices = (Vec<(String, String)>, Option<usize>);

/// A REPL a profile offers (D-913), for its files: the session's title,
/// and for the project's folder the program to run and the lines to type
/// into it first (the project's crate made available), or why it can't
/// start (its program missing: the message, and a command that installs
/// it, to offer).
#[derive(Clone)]
pub struct Repl {
    pub title: &'static str,
    pub extensions: Vec<&'static str>,
    pub start: ReplStart,
}

/// How a REPL starts for a project's folder: its program and arguments
/// and the lines typed first, or why it can't.
pub type ReplStart = fn(&Path) -> Result<(Vec<String>, Vec<String>), ReplMissing>;

/// Why a REPL can't start, and what installs it.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplMissing {
    pub message: String,
    pub install: Option<Vec<String>>,
}

/// A choice in the status bar (D-602): its label from the settings, and
/// what choosing changes.
#[derive(Clone)]
pub struct StatusChoice {
    pub label: Rc<dyn Fn(&Settings) -> String>,
    /// The choices now: (value, label), and which is current.
    pub choices: Rc<dyn Fn(&Settings) -> Choices>,
    pub choose: Choose,
}

/// A view of the project in the Project tool window (D-337): its title
/// in the switch, and its content, built once.
pub struct ProjectView {
    pub title: String,
    pub content: crate::ToolWindowContent,
}

/// A command to run: a run configuration (D-142).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunConfig {
    /// Shown on its Run tab, e.g. "Test parses_metadata".
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Environment variables set for it.
    pub env: Vec<(String, String)>,
    /// Run it on a pseudo-terminal, its output in a terminal emulator in
    /// its Run tab (D-638: IntelliJ's "Emulate terminal in output
    /// console"), rather than on pipes in a console. Not for test runs.
    pub terminal: bool,
    /// A file its standard input reads (D-638: "Redirect input from").
    pub input: Option<PathBuf>,
    /// Work done in the process instead of a program (S12, D-801: a
    /// request file's requests): run on a thread of its own, its output in
    /// the same console. `program` and `args` are then only its title.
    pub task: Option<crate::console::RunTask>,
}

/// Completes a line typed in Run Anything (D-639): whole lines.
pub type CompleteLine = Rc<dyn Fn(&str) -> Vec<String>>;

/// What a profile asks of a configuration besides running it (D-640).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAsk {
    /// Debug it.
    Debug,
    /// Open it in Edit Configurations (IntelliJ's "Modify Run
    /// Configuration…").
    Edit,
}

/// A configuration a profile asks to run (D-464): its type, name and
/// values, as a ▶'s.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRequest {
    pub kind: String,
    pub name: String,
    pub values: crate::run_configs::Values,
}

/// A line that can be run (a ▶ in the gutter) and the configuration it
/// makes (ADR 0010): its type, name and values.
#[derive(Clone, Debug, PartialEq)]
pub struct RunMarker {
    /// 0-based.
    pub line: usize,
    pub kind: String,
    pub name: String,
    pub values: crate::run_configs::Values,
    /// The test (or module of tests) it runs, as the test runner names it
    /// (D-185): its result marks the ▶.
    pub test: Option<String>,
}

/// How to debug something (D-167): what to build first, then how to launch
/// it under the language's debug adapter.
pub struct DebugPlan {
    /// Shown on the Debug window's tab, e.g. "Debug parses_metadata".
    pub name: String,
    /// The language whose adapter runs it.
    pub language: &'static str,
    /// Built first (its standard error shown in the Debug console, its
    /// standard output handed to `launch`); `None` to launch straight away.
    pub build: Option<RunConfig>,
    /// The adapter's `launch` arguments (`program`, `args`, `cwd`, extras
    /// such as `initCommands`) from the build's output. Runs on a worker
    /// thread (it may run tools); an `Err` is shown and nothing launches.
    pub launch: DebugLaunch,
    /// The build is a program that waits for a debugger (D-458: a test
    /// host waiting to be attached to): it isn't waited for; each line of
    /// its standard output goes here until one gives the text `launch` is
    /// called with. It runs on, its output in the Debug console, until the
    /// session ends; stopping the session ends it.
    pub waits: Option<WaitsFor>,
    /// A file (it need not exist) whose language server hosts the adapter
    /// (D-466: one that serves the debugger too, reached through
    /// `debugServer`): its server is started, as opening the file would
    /// start it, when the session starts.
    pub hosted_by: Option<PathBuf>,
    /// A build that brings the program's code up to date while it runs,
    /// for Reload Changed Classes (D-480): run, then the adapter asked to
    /// load what changed (`reloadChangedClasses`, a custom request).
    pub reload: Option<RunConfig>,
    /// The adapter to start (a program and its arguments) in place of the
    /// language's, when it depends on the project (D-522: the project's
    /// Python, with `-m debugpy.adapter`).
    pub adapter: Option<(String, Vec<String>)>,
    /// What the session needs downloaded first (D-525: a debugger that
    /// isn't installed, as the IDEs bundle theirs): asked about once and
    /// fetched as servers' downloads are, then the configuration is debugged
    /// again. `adapter` and `launch` may name its folder
    /// (`ServerDownload::dir`).
    pub download: Option<crate::language::ServerDownload>,
}

/// See [`DebugPlan::waits`].
pub type WaitsFor = fn(line: &str) -> Option<String>;

/// A debug plan's `launch` arguments from its build's standard output.
pub type DebugLaunch = Box<dyn FnOnce(&str) -> Result<serde_json::Value, String> + Send>;

/// Makes runnables markers (see [`RunMarkers`]).
pub type MarkRunnables = Box<dyn Fn(&Path, Vec<crate::language::Runnable>) -> Vec<RunMarker>>;

/// Finds a file's run markers from its path and text, in two steps so
/// the slow one can run on a worker (D-205).
pub struct RunMarkers {
    /// The runnables in the text: on any thread.
    pub find: crate::language::FindRunnables,
    /// Those a runner can run, as markers: on the UI thread.
    pub mark: MarkRunnables,
}

impl RunMarkers {
    /// Both steps, here.
    pub fn markers(&self, file: &Path, text: &str) -> Vec<RunMarker> {
        (self.mark)(file, (self.find)(file, text))
    }
}

/// A long-running task, as the background tasks indicator shows it
/// (D-118).
#[derive(Clone, Debug, PartialEq)]
pub struct TaskProgress {
    pub title: String,
    /// What it's on now (e.g. a crate being indexed).
    pub detail: Option<String>,
    /// 0 to 1, or `None` if it can't tell (an indeterminate bar).
    pub fraction: Option<f32>,
}

/// What a sync or build tells the Build tool window (D-252), IntelliJ's
/// build events: a run starts (replacing the last one of its view), its
/// steps start and finish, its tools' output, and how it ended.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildEvent {
    /// A run of `view` (its tab: "Sync", "Build Output") titled `title`
    /// (e.g. the project's name) starts; the actions that run it again
    /// and stop it, for the window's Rerun and Stop (D-254), handled by
    /// the task's `perform`.
    Started {
        view: String,
        title: String,
        rerun: Option<Action>,
        stop: Option<Action>,
    },
    /// Step `id` starts ("Updating workspace info").
    Step { id: u32, title: String },
    /// Step `id` ended, how, and how long it took.
    StepDone { id: u32, ok: bool, ms: f32 },
    /// Step `id` didn't run: turned off (D-1061).
    StepSkipped { id: u32, title: String },
    /// A tool's output (standard error if `err`), or a command line.
    Output { text: String, kind: OutputKind },
    /// The run ended: how, and a line about it if it failed.
    Finished { ok: bool, message: Option<String> },
    /// A compiler's message (D-614): a row in the tree, under its file.
    Message(crate::builds::BuildMessage),
}

/// What a line of build output is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Out,
    Err,
    /// The command about to run (shown first, italic and grey).
    Command,
}

/// Work a profile runs off the UI thread (e.g. `cargo metadata`).
pub trait BackgroundTask {
    /// Start, on the first frame. Call `waker.wake()` when results are
    /// ready; `poll` then runs on the UI thread.
    fn start(&mut self, waker: Waker);
    /// Apply results to the UI (UI thread). Returns status-bar text, if
    /// the task has some to show.
    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String>;
    /// Handle one of the profile's actions. Returns true if handled.
    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        let _ = (action, waker);
        false
    }
    /// What it's doing, while it runs: shown by the background tasks
    /// indicator (D-118).
    fn progress(&self) -> Option<TaskProgress> {
        None
    }
    /// What happened since the last call, for the Build tool window
    /// (D-252), e.g. a sync's steps and output. Polled on the UI thread.
    fn build_events(&mut self) -> Vec<BuildEvent> {
        Vec::new()
    }
    /// Settings changed (and once at start, D-160).
    fn settings_changed(&mut self, settings: &crate::settings::Settings) {
        let _ = settings;
    }

    /// Files to open in editors, asked for since the last call (a row
    /// double-clicked in the profile's tool window, D-290). Polled on the
    /// UI thread.
    fn take_opens(&mut self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Actions it wants performed, asked for since the last call (a
    /// language server restarted after it configured one, D-341). Polled
    /// on the UI thread.
    fn take_actions(&mut self) -> Vec<Action> {
        Vec::new()
    }

    /// Configurations to run, asked for since the last call (a task
    /// double-clicked in the profile's tool window, D-464): each runs as a
    /// ▶ does, as a temporary configuration. Polled on the UI thread.
    fn take_runs(&mut self) -> Vec<RunRequest> {
        Vec::new()
    }
    /// Configurations to debug or edit, asked for since the last call
    /// (D-640: a target's context menu in the profile's tool window), each
    /// as a temporary configuration, as `take_runs`'. Polled on the UI
    /// thread.
    fn take_run_asks(&mut self) -> Vec<(RunRequest, RunAsk)> {
        Vec::new()
    }
    /// Project settings to set, asked for since the last call (D-753: a
    /// Cargo project attached or detached): set and saved by the
    /// workbench, which then calls `settings_changed`.
    fn take_settings(&mut self) -> Vec<(&'static str, serde_json::Value)> {
        Vec::new()
    }
    /// Files to ask the user to choose (D-753), since the last call.
    fn take_file_choices(&mut self) -> Vec<ChooseFile> {
        Vec::new()
    }
    /// Builds to run, asked for since the last call (D-619: the linter
    /// from the profile's tool window), in the Build window as Build
    /// Project's. Polled on the UI thread.
    fn take_builds(&mut self) -> Vec<crate::builds::BuildCommand> {
        Vec::new()
    }
    /// Files in the project changed on disk (created, changed or removed;
    /// D-117), e.g. a manifest to re-sync from.
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        let _ = (paths, waker);
    }
    /// The diagrams it can draw now (S21: Show Diagram), for the file in
    /// the active editor, if any.
    fn diagrams(&self, file: Option<&Path>) -> Vec<crate::diagrams::DiagramKind> {
        let _ = file;
        Vec::new()
    }
    /// One of [`Self::diagrams`], drawn.
    fn diagram(&mut self, id: &str, file: Option<&Path>) -> Result<crate::diagrams::Graph, String> {
        let _ = (id, file);
        Err("no such diagram".into())
    }
}

/// One profile's contributions to a project, kept whether or not it's
/// active so the project can switch to it and back (D-345): its tool
/// windows (by their toggle actions) and project views (by title) are
/// installed once and shown only while it's active; everything else is
/// applied and removed as it's chosen.
pub struct ProfileParts {
    pub id: &'static str,
    pub name: &'static str,
    /// It fits the project (what Automatic uses).
    pub detected: bool,
    /// Its contributions, less its tool windows and project views; its
    /// tasks are here while it's inactive (parked, keeping their state).
    pub contributions: Contributions,
    pub windows: Vec<Action>,
    pub views: Vec<String>,
    /// Its tasks have been started (they start once, on the first frame
    /// they're active).
    pub started: bool,
    /// Always on (D-896, [`LanguageProfile::always`]).
    pub always: bool,
}

/// Every profile's contributions to the project at `root`, active or not
/// (D-345): the parts, and all their tool windows and project views to
/// install (shown while their profile is).
pub fn activate_each(
    profiles: &[Box<dyn LanguageProfile>],
    root: &Path,
) -> (Vec<ProfileParts>, Vec<ToolWindow>, Vec<ProjectView>) {
    let mut parts = Vec::new();
    let mut windows = Vec::new();
    let mut views = Vec::new();
    for p in profiles {
        let mut c = p.activate(root);
        let tw = std::mem::take(&mut c.tool_windows);
        let pv = std::mem::take(&mut c.project_views);
        parts.push(ProfileParts {
            id: p.id(),
            name: p.name(),
            detected: p.detect(root),
            contributions: c,
            windows: tw.iter().map(ToolWindow::action).collect(),
            views: pv.iter().map(|v| v.title.clone()).collect(),
            started: false,
            always: p.always(),
        });
        windows.extend(tw);
        views.extend(pv);
    }
    (parts, windows, views)
}

/// The project's choice of profiles (D-345), the `profiles.active`
/// setting: `"auto"` is every profile that fits the project; a profile's
/// id is that one alone (an unknown one: as Automatic).
pub fn chosen(parts: &[ProfileParts], choice: &str) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = match parts.iter().find(|p| p.id == choice && !p.always) {
        Some(p) => vec![p.id],
        None => parts
            .iter()
            .filter(|p| p.detected && !p.always)
            .map(|p| p.id)
            .collect(),
    };
    // Always-on profiles (D-896), whatever the choice.
    ids.extend(
        parts
            .iter()
            .filter(|p| p.always && p.detected)
            .map(|p| p.id),
    );
    ids
}

/// Automatic's label: "Automatic (Rust + Swift)", "Automatic (none)".
pub fn automatic_label(parts: &[ProfileParts]) -> String {
    let names: Vec<&str> = parts
        .iter()
        .filter(|p| p.detected && !p.always)
        .map(|p| p.name)
        .collect();
    if names.is_empty() {
        "Automatic (none)".into()
    } else {
        format!("Automatic ({})", names.join(" + "))
    }
}

thread_local! {
    /// The profile choices, for the setting's options (a computed
    /// choice's options are a plain function): ids and labels.
    static CHOICES: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The setting's options: Automatic, then each profile.
pub fn choice_options(_: Option<&Path>) -> Vec<(String, String)> {
    CHOICES.with(|c| c.borrow().clone())
}

pub fn set_choice_options(parts: &[ProfileParts]) {
    let mut v = vec![("auto".to_string(), automatic_label(parts))];
    v.extend(
        parts
            .iter()
            .filter(|p| !p.always)
            .map(|p| (p.id.to_string(), p.name.to_string())),
    );
    CHOICES.with(|c| *c.borrow_mut() = v);
}

/// Pick the profiles that fit `root`, and merge their contributions.
pub fn activate(
    profiles: &[Box<dyn LanguageProfile>],
    root: &Path,
) -> (Vec<&'static str>, Contributions) {
    let mut ids = Vec::new();
    let mut all = Contributions::default();
    for p in profiles.iter().filter(|p| p.detect(root)) {
        ids.push(p.name());
        let c = p.activate(root);
        all.tool_windows.extend(c.tool_windows);
        all.actions.extend(c.actions);
        all.tasks.extend(c.tasks);
        all.excluded_dirs.extend(c.excluded_dirs);
        all.nested_files.extend(c.nested_files);
        if all.project_reload.is_none() {
            all.project_reload = c.project_reload;
        }
        all.folder_kinds.extend(c.folder_kinds);
        all.file_icons.extend(c.file_icons);
        all.server_settings.extend(c.server_settings);
        all.settings.extend(c.settings);
        all.server_config.extend(c.server_config);
        all.agent_env.extend(c.agent_env);
        all.live_previews.extend(c.live_previews);
        all.project_views.extend(c.project_views);
    }
    (ids, all)
}

/// Run `cmd` to the end, its output collected, unless `cancel` is set
/// first: then it's killed (D-254). As `Command::output`; for profiles'
/// tasks, which run their tools on worker threads.
pub fn run_cancellable(
    cmd: &mut std::process::Command,
    cancel: &std::sync::atomic::AtomicBool,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read both pipes as it runs (a full pipe would stall it).
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let status = loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait()?;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    Ok(std::process::Output {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An always-on profile (D-896): active whatever the choice, out of
    /// the picker and Automatic's label.
    #[test]
    fn always_on_profiles() {
        let part = |id: &'static str, detected: bool, always: bool| ProfileParts {
            id,
            name: id,
            detected,
            contributions: Contributions::default(),
            windows: Vec::new(),
            views: Vec::new(),
            started: false,
            always,
        };
        let parts = vec![
            part("build", true, false),
            part("app", false, false),
            part("engine", true, true),
        ];
        assert_eq!(chosen(&parts, "auto"), ["build", "engine"]);
        assert_eq!(chosen(&parts, "app"), ["app", "engine"]);
        // Not a choice of its own (as Automatic).
        assert_eq!(chosen(&parts, "engine"), ["build", "engine"]);
        assert_eq!(automatic_label(&parts), "Automatic (build)");
        set_choice_options(&parts);
        let ids: Vec<String> = choice_options(None).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["auto", "build", "app"]);
        // Not detected (not installed): off.
        let parts = vec![part("engine", false, true)];
        assert!(chosen(&parts, "auto").is_empty());
    }

    /// A profile whose projects are folders holding `project.marker`.
    struct Marker;
    impl LanguageProfile for Marker {
        fn id(&self) -> &'static str {
            "marker"
        }
        fn name(&self) -> &'static str {
            "Marker"
        }
        fn detect(&self, root: &Path) -> bool {
            root.join("project.marker").is_file()
        }
        fn activate(&self, _: &Path) -> Contributions {
            Contributions::default()
        }
        fn opens_as(&self, path: &Path) -> Option<OpensAs> {
            (path.file_name()? == "project.marker").then(|| OpensAs {
                root: path.parent().unwrap().to_path_buf(),
                settings: vec![("marker.file", serde_json::json!("project.marker"))],
            })
        }

        fn project_root(&self, file: &Path) -> Option<PathBuf> {
            file.ancestors()
                .skip(1)
                .find(|d| d.join("project.marker").is_file())
                .map(Path::to_path_buf)
        }
    }

    #[test]
    fn a_file_opens_its_profiles_project_else_the_git_folder() {
        let tmp = std::env::temp_dir().join(format!("oxide-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let repo = tmp.join("repo");
        let project = repo.join("tools/project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(project.join("project.marker"), "").unwrap();
        std::fs::write(project.join("src/a.txt"), "").unwrap();
        std::fs::write(repo.join("docs/b.txt"), "").unwrap();
        std::fs::write(tmp.join("loose.txt"), "").unwrap();
        let profiles: Vec<Box<dyn LanguageProfile>> = vec![Box::new(Marker)];
        // A profile's project file opens its folder, with a setting.
        assert_eq!(
            opens_as(&profiles, &project.join("project.marker")),
            OpensAs {
                root: project.clone(),
                settings: vec![("marker.file", serde_json::json!("project.marker"))],
            }
        );
        assert_eq!(
            opens_as(&profiles, &project.join("src/a.txt")).root,
            project
        );
        assert_eq!(project_root(&profiles, &project.join("src/a.txt")), project);
        assert_eq!(project_root(&profiles, &repo.join("docs/b.txt")), repo);
        assert_eq!(project_root(&profiles, &tmp.join("loose.txt")), tmp);
        assert_eq!(
            project_root(&profiles, &project.join("src")),
            project.join("src")
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
