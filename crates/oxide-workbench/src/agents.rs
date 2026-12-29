//! Coding agents (ADR 0014, D-260): an **Agents** tool window on the right
//! listing the agents contributed (whether each can start) and the
//! project's sessions; a session opens as a chat tab in the editor area,
//! JetBrains Air's way: a transcript (the agent's messages as Markdown,
//! its thinking, tool calls with their status and diffs, permission
//! requests to answer, its plan) over a composer (Enter sends, ⇧Enter a
//! new line; the agent's mode and model under it; Stop while it works).
//!
//! The agents speak ACP (`oxide-acp`), one process per agent shared by
//! its sessions, started when first needed. Sessions are remembered per
//! project in OxIDE's data folder (never the project's), and loaded again
//! from the agent (`session/load`) when reopened.
//!
//! Reading and writing files, Review and Undo need the workbench (open
//! editors, Local History): they come out of [`Agents::poll`] as
//! [`Effect`]s, answered with [`Agents::answer`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_acp::{
    AcpClient, AcpEvent, ConfigOption, Modes, PermissionOption, PlanEntry, RequestId,
    SessionUpdate, SlashCommand, ToolCall, ToolContent,
};
use oxide_editor::EditorView;
use oxide_render::{Icon, Rect};
use oxide_ui::kit::glass::{GLASS_OVERDRAW, GLASS_RADIUS, GlassLook};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Button, DocPopup, IconBar, Label, Panel, PopUpButton, Popup, PopupItem, PopupList, ScrollView,
    Waveform, scroll_view,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, MeasureCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeState, RowSelection, TreeView};
use serde_json::{Value, json};

use crate::{Anchor, ToolWindow};

mod asks;
mod gallery;
mod log;
mod media;
mod panes;
mod plan;
mod question;
mod remote;
pub(crate) use remote::cut as cut_for_phones;
pub(crate) use remote::grew as transcript_grew;
pub use remote::{RemoteSession, RemoteStart};
mod sessions;
#[cfg(test)]
mod stopped_tests;
pub use asks::Ask;
pub use log::MessageAct;
use log::{Entry, Log, SubRow};
use oxide_ui::kit::widgets::split;
pub use sessions::{RecentProject, Touched, store_of};

/// An agent a crate contributes (Claude Code from `oxide-agent-claude`).
pub struct AgentContribution {
    /// Its id in remembered sessions (`claude`).
    pub id: &'static str,
    pub name: String,
    pub icon: Option<Icon>,
    /// How to start it, or why it can't be (not installed).
    pub command: Result<AgentCommand, String>,
    /// How to start it in a project's folder, worked out as a session
    /// starts (D-1089), when that can differ from `command`: an agent that
    /// isn't installed is fetched with the package manager the project's
    /// settings choose, or its lockfile names (D-408). `None`: `command`.
    pub resolve: Option<Resolver>,
    /// On until turned off in Settings ▸ Tools ▸ AI Agents (D-261).
    pub default_enabled: bool,
    /// The account's limits from a `usage_update`'s `_meta`, if this agent
    /// reports them there (D-264); `None` from it: none in that update.
    pub limits: Option<LimitsReader>,
    /// Which subagent an update is from, read from its `_meta`, if this
    /// agent says (D-368): its work then shows under the tool call that
    /// launched it.
    pub subagents: Option<SubagentReader>,
    /// How the agent's own CLI is pointed at the IDE's MCP server, for
    /// Settings ▸ Tools ▸ MCP Server's Auto-Configure (D-693).
    pub mcp_client: Option<McpClient>,
    /// The skills it has, for the prompt's + ▸ Skills (D-696): given the
    /// user's home and the project's folder.
    pub skills: Option<fn(&Path, &Path) -> Vec<Skill>>,
    /// The environment variable it reads an API key from
    /// (`ANTHROPIC_API_KEY`), for signing in with a key kept in the
    /// keychain instead of its own sign-in (S21).
    pub api_key_env: Option<&'static str>,
    /// Its own command line's interface (S26): a session can run there,
    /// in a Terminal tab, instead of the chat.
    pub terminal: Option<TerminalCommand>,
    /// Whether an update ends a turn, for turns the agent begins on its
    /// own with no prompt open (D-1114: a monitor firing, a background
    /// task finishing), which no prompt's response ends. `None`: such
    /// turns aren't followed (their output joins the last turn).
    pub turn_end: Option<TurnEndReader>,
    /// What an update says of the agent's background tasks, if this agent
    /// reports them: a monitor started or a task stopped. The chat lists
    /// the monitors at work in a pill above the composer. `None`: none
    /// are listed.
    pub tasks: Option<TaskReader>,
    /// The session modes (ACP mode ids, as the agent reports them) that
    /// still ask before running tools, so a phone may prompt or answer a
    /// session in them (ADR 0026, D-1797201920). Any other mode, and a
    /// session that reports none, counts as skipping permissions: the
    /// phone only watches it. Empty: phones only watch this agent.
    pub phone_modes: &'static [&'static str],
    /// The session modes that ask less than `phone_modes` but don't skip
    /// approvals altogether: edits accepted, or a classifier deciding
    /// which tools need asking. A phone may prompt or answer a session in
    /// one, and switch to one, only with the Modes permission, which is
    /// off unless the user turns it on (ADR 0026, D-1797353976). Modes
    /// on neither list still fail closed.
    pub phone_modes_ask_less: &'static [&'static str],
}

/// Reads a task's start or stop from a tool call's update: its `_meta`,
/// and the call's input so far (the update's own, else the one it had).
pub type TaskReader = fn(&Value, Option<&Value>) -> Option<TaskEvent>;

/// A change in the agent's background tasks.
#[derive(Clone, Debug, PartialEq)]
pub enum TaskEvent {
    /// A monitor started: the agent watches a command's output in the
    /// background, and is told of each line. It runs until it's stopped,
    /// its command ends or `timeout_ms` passes (`None`: until the session
    /// ends).
    Monitor {
        id: String,
        description: String,
        command: String,
        timeout_ms: Option<u64>,
    },
    /// The task with this id was stopped.
    Stopped(String),
}

/// A monitor at work in a chat, as its pill lists it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Monitor {
    pub id: String,
    pub description: String,
    pub command: String,
    /// When it times out, if it does.
    pub expires: Option<std::time::Instant>,
}

/// Reads whether an update ends the agent's turn (D-1114), and what began
/// it if the update says (`Some(None)`: ended, cause unknown).
pub type TurnEndReader = fn(&SessionUpdate) -> Option<Option<&'static str>>;

/// The line that starts a turn the agent began on its own (D-1114).
const RESUMED: &str = "The agent resumed on its own";

/// Works out how to start an agent in a project's folder (D-1089).
pub type Resolver = fn(&Path) -> Result<AgentCommand, String>;

/// An agent's own terminal program (S26): what starts it, and the
/// arguments that continue its last session in the folder (empty: it
/// starts afresh).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalCommand {
    pub program: &'static str,
    pub resume: &'static [&'static str],
}

/// A coding agent's CLI as an MCP client of the IDE (D-693).
#[derive(Clone, Copy)]
pub struct McpClient {
    /// Its id, which its configuration names to the bridge (`oxide mcp
    /// --client claude-code`) and its token is kept under (D-777): never
    /// changed once released.
    pub id: &'static str,
    /// "Claude Code".
    pub name: &'static str,
    /// The programs that are it, as the Terminal shows them running (its
    /// banner suggests configuring it).
    pub programs: &'static [&'static str],
    /// Its configuration file (global), given the user's home.
    pub config_path: fn(&Path) -> PathBuf,
    /// Whether it's installed, given the user's home.
    pub installed: fn(&Path) -> bool,
    /// The configuration's text with the server set (or removed: `None`).
    pub edit: fn(&str, Option<&McpEntry>) -> Result<String, String>,
    /// Whether the configuration's text names the server.
    pub has: fn(&str, &str) -> bool,
}

/// The IDE's server as a client runs it: its name and command (D-693).
#[derive(Clone, Debug, PartialEq)]
pub struct McpEntry {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

/// An agent's skill (D-696): its name, what it's for, and its file.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

/// The skills in `dir`: each folder with a `SKILL.md`, its name and
/// description from the file's front matter (the Agent Skills format
/// Claude Code, Codex and Gemini CLI share).
pub fn skills_in(dir: &Path) -> Vec<Skill> {
    let mut out: Vec<Skill> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.path().join("SKILL.md");
            let text = std::fs::read_to_string(&file).ok()?;
            let front = |key: &str| -> Option<String> {
                let body = text.strip_prefix("---")?;
                let end = body.find("\n---")?;
                body[..end].lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
                })
            };
            Some(Skill {
                name: front("name").unwrap_or_else(|| e.file_name().to_string_lossy().into_owned()),
                description: front("description").unwrap_or_default(),
                path: file,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Reads an update's `_meta`, and its tool call's input if it has one,
/// for subagents (D-368, D-1091).
pub type SubagentReader = fn(&Value, Option<&Value>) -> Subagent;

/// What an update says about subagents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subagent {
    /// The update is a subagent's: the id of the tool call that launched
    /// it.
    pub parent: Option<String>,
    /// The tool call it reports launches a subagent.
    pub launches: bool,
    /// The launch's subagent runs in the background: the call ends as it
    /// starts, and the subagent works on until it hands back its report
    /// or the turn ends (D-1091).
    pub background: bool,
    /// The tool call is the subagent handing its report back to its
    /// launch: not a step of its work, and its report if the update says
    /// it (D-1091).
    pub hands_back: bool,
    pub report: Option<String>,
}

/// Reads an agent's account limits from a `usage_update`'s `_meta`.
pub type LimitsReader = fn(&Value) -> Option<Vec<Limit>>;

/// An account limit an agent reports (D-264): its short name ("5h"), its
/// name ("5-hour limit"), how much is used (percent) and when it resets
/// (seconds since the epoch).
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub short: String,
    pub name: String,
    pub used: f32,
    pub resets: Option<u64>,
}

/// Something attached to a prompt (D-261): a file, or lines of one.
#[derive(Clone, Debug, PartialEq)]
pub enum Attachment {
    File(PathBuf),
    /// `lines` 1-based, inclusive.
    Selection {
        path: PathBuf,
        lines: (usize, usize),
        text: String,
    },
    /// A folder (D-696): a link to it, and what's in it.
    Folder {
        path: PathBuf,
        listing: String,
    },
    /// A commit (D-696): its id, its message's first line, and its
    /// message and changes as `git show` gives them.
    Commit {
        id: String,
        summary: String,
        text: String,
    },
    /// One of the agent's skills to use (D-696).
    Skill {
        name: String,
        path: PathBuf,
    },
    /// A review note on lines of the agent's change (D-697), 1-based:
    /// the code noted, and what to do about it.
    Note {
        path: PathBuf,
        lines: (usize, usize),
        code: String,
        text: String,
    },
}

/// A prompt waiting for the agent to be done.
struct Queued {
    /// What a phone names it by ([`Queued::next_id`]).
    id: u64,
    text: String,
    attachments: Vec<Attachment>,
}

impl Queued {
    fn new(text: String, attachments: Vec<Attachment>) -> Self {
        Self {
            id: Self::next_id(),
            text,
            attachments,
        }
    }

    /// An id no prompt had before, in earlier runs either (they count from
    /// the time): a phone still showing one from then mustn't name another.
    fn next_id() -> u64 {
        static NEXT: std::sync::LazyLock<std::sync::atomic::AtomicU64> =
            std::sync::LazyLock::new(|| log::now_ms().max(1).into());
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
}

impl Attachment {
    /// Its chip's text: `main.rs`, `main.rs:3-9`.
    pub fn label(&self) -> String {
        let name = |p: &Path| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        match self {
            Attachment::File(p) => name(p),
            Attachment::Selection { path, lines, .. } if lines.0 == lines.1 => {
                format!("{}:{}", name(path), lines.0)
            }
            Attachment::Selection { path, lines, .. } => {
                format!("{}:{}-{}", name(path), lines.0, lines.1)
            }
            Attachment::Folder { path, .. } => format!("{}/", name(path)),
            Attachment::Commit { id, summary, .. } => {
                format!("{} {}", &id[..id.len().min(8)], one_line(summary, 32))
            }
            Attachment::Skill { name, .. } => format!("${name}"),
            Attachment::Note { path, lines, .. } if lines.0 == lines.1 => {
                format!("Note: {}:{}", name(path), lines.0)
            }
            Attachment::Note { path, lines, .. } => {
                format!("Note: {}:{}-{}", name(path), lines.0, lines.1)
            }
        }
    }

    /// As a prompt's content block: a link to a file; a selection's text
    /// embedded if the agent takes that, else quoted in a text block.
    pub fn block(&self, embedded: bool) -> Value {
        match self {
            Attachment::File(p) => oxide_acp::file_link(p),
            Attachment::Selection { path, lines, text } if embedded => {
                oxide_acp::embedded_text(path, &format!("L{}-L{}", lines.0, lines.1), text)
            }
            Attachment::Selection { path, lines, text } => json!({
                "type": "text",
                "text": format!("From {} lines {}-{}:\n```\n{text}\n```", path.display(), lines.0, lines.1),
            }),
            Attachment::Folder { path, listing } => json!({
                "type": "text",
                "text": format!("The folder {} (its files, as context):\n```\n{listing}\n```", path.display()),
            }),
            Attachment::Commit { id, text, .. } => json!({
                "type": "text",
                "text": format!("The commit {id} (its message and changes, as context):\n```diff\n{text}\n```"),
            }),
            Attachment::Skill { name, path } => json!({
                "type": "text",
                "text": format!("Use your skill `{name}` for this (its instructions: {}).", path.display()),
            }),
            Attachment::Note {
                path,
                lines,
                code,
                text,
            } => json!({
                "type": "text",
                "text": format!(
                    "Review note on your change to {} {}:\n```\n{code}\n```\n{text}",
                    path.display(),
                    if lines.0 == lines.1 { format!("line {}", lines.0) } else { format!("lines {}-{}", lines.0, lines.1) },
                ),
            }),
        }
    }
}

/// Pictures and videos one `show_media` call shows at most (D-1797660549).
const MAX_SHOWN: usize = 16;

/// The pictures and videos a call of the IDE's `show_media` tool named
/// (D-1797660549), relative ones in `home`: none for any other call. Agents
/// title a tool of an MCP server by its name (`mcp__oxide__show_media`,
/// `oxide.show_media`), its arguments being what was sent.
fn shown_media(call: &oxide_acp::ToolCall, home: &Path) -> Vec<PathBuf> {
    if !call.title.contains(crate::agent_tools::SHOW_MEDIA) {
        return Vec::new();
    }
    let Some(paths) = call.raw_input.as_ref().and_then(|v| v["paths"].as_array()) else {
        return Vec::new();
    };
    paths
        .iter()
        .filter_map(|p| p.as_str())
        .map(|p| home.join(p))
        .filter(|p| media::kind(p).is_some())
        .collect()
}

/// What the gallery asked for (D-1797942146): its picture in an editor
/// tab, its file in the system's app for it or in the file manager.
fn gallery_act(act: gallery::Act) -> Option<Effect> {
    let (gallery::Act::OpenInEditor(path)
    | gallery::Act::OpenExternally(path)
    | gallery::Act::Reveal(path)) = &act;
    if !path.exists() {
        return Some(Effect::Notice(format!(
            "{} isn't there any more",
            path.display()
        )));
    }
    let done = match &act {
        gallery::Act::OpenInEditor(path) => return Some(Effect::OpenFile(path.clone())),
        gallery::Act::OpenExternally(path) => oxide_ui::open_file(path),
        gallery::Act::Reveal(path) => oxide_ui::reveal_in_file_manager(path),
    };
    (!done).then(|| Effect::Notice(format!("Can't open {}", path.display())))
}

/// `path` with its `.` and `..` worked out as the filesystem does: `..`
/// after a symbolic link goes up from where the link points (`link/..`
/// is the target's folder, not the link's). The disk is asked only at a
/// `..`, so a path without one is as it was written.
fn normalized(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.is_symlink()
                    && let Ok(target) = out.canonicalize()
                {
                    out = target;
                }
                if !out.pop() {
                    out.push(c);
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// A `file://` URL's path as a path: on Windows, `file:///C:/x`'s path is
/// `/C:/x`, and the `/` before its drive isn't part of it (as
/// `oxide_net`'s file URLs have it).
fn without_drive_slash(path: String, windows: bool) -> String {
    let b = path.as_bytes();
    if windows && b.len() > 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        path[1..].to_string()
    } else {
        path
    }
}

/// A link clicked in a message (D-1161): a web page goes to the browser; a
/// file (`file://`, absolute, or relative to the session's folder `root`)
/// opens in an editor, at the line its link names (`#L12`, `#L12-L20`,
/// `:12` or `:12:5`). A link to a heading on the page (`#…`) does nothing;
/// one to a file that isn't there says so.
fn open_link(url: &str, root: &Path) -> Option<Effect> {
    let url = url.trim();
    if url.is_empty() || url.starts_with('#') {
        return None;
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        return Some(Effect::OpenUrl(url.to_string()));
    }
    let raw = url.strip_prefix("file://").unwrap_or(url);
    // Another scheme (`mailto:`, `vscode://`), not a path with a line
    // (`main.rs:12`) or a Windows drive (`C:\`): nothing OxIDE opens.
    let scheme = raw.split_once(':').filter(|(s, rest)| {
        s.len() > 1
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-".contains(c))
            && !rest.starts_with(|c: char| c.is_ascii_digit())
    });
    if scheme.is_some() {
        return Some(Effect::Notice(format!("Can't open {url}")));
    }
    let (path, frag) = raw.split_once('#').unwrap_or((raw, ""));
    let path = media::percent_decode(path);
    let path = if url.starts_with("file://") {
        without_drive_slash(path, cfg!(windows))
    } else {
        path
    };
    // `#L12`, `#L12-L20`, `#L12C5`: GitHub's and editors' line anchors.
    let mut at = frag.strip_prefix('L').and_then(|l| {
        let l = l.split('-').next()?;
        let (line, col) = l.split_once('C').unwrap_or((l, "1"));
        Some((line.parse::<u32>().ok()?, col.parse::<u32>().unwrap_or(1)))
    });
    // `path:12` or `path:12:5`, if the whole isn't a file's name.
    let mut file = PathBuf::from(&path);
    let resolve = |p: &Path| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        }
    };
    if !resolve(&file).exists() {
        let mut parts = path.rsplitn(3, ':').collect::<Vec<_>>();
        parts.reverse();
        let nums = |s: &str| s.parse::<u32>().ok();
        let split = match parts.as_slice() {
            [p, l, c] if nums(l).is_some() && nums(c).is_some() => {
                Some((p.to_string(), nums(l).unwrap(), nums(c).unwrap()))
            }
            [p, l] if nums(l).is_some() => Some((p.to_string(), nums(l).unwrap(), 1)),
            [p, q, l] if nums(l).is_some() => Some((format!("{p}:{q}"), nums(l).unwrap(), 1)),
            _ => None,
        };
        if let Some((p, l, c)) = split {
            file = PathBuf::from(p);
            at = Some((l, c));
        }
    }
    // `..` worked out, so a link out of the project is seen to be (and
    // opens read-only, as any file outside it does).
    let file = normalized(&resolve(&file));
    if !file.exists() {
        return Some(Effect::Notice(format!("Can't find {}", file.display())));
    }
    if file.is_dir() {
        return (!oxide_ui::reveal_in_file_manager(&file))
            .then(|| Effect::Notice(format!("Can't open {}", file.display())));
    }
    let at = at.map(|(l, c)| (l.saturating_sub(1), c.saturating_sub(1)));
    Some(Effect::OpenAt(file, at))
}

/// Searches `PATH`, then Homebrew's and nvm's folders (the newest Node
/// first) for `name`: an app opened from the Finder lacks the shell's
/// `PATH` (D-260).
pub fn find_program(name: &str) -> Option<PathBuf> {
    find_program_in(&program_dirs(), name).or_else(|| {
        // Else one OxIDE installed (Settings ▸ Components, D-575).
        crate::components::program(name.strip_suffix(".exe").unwrap_or(name))
    })
}

/// `name` in the first of `dirs` that has it.
pub fn find_program_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// Where programs are looked for (see [`find_program`]).
pub fn program_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        let home = Path::new(&home);
        dirs.push(home.join(".local/bin"));
        // Bun's installer's (D-1089: bunx fetches agents in Bun projects).
        dirs.push(home.join(".bun/bin"));
        let nvm = home.join(".nvm/versions/node");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&nvm)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("bin"))
            .collect();
        versions.sort();
        dirs.extend(versions.into_iter().rev());
    }
    dirs
}

/// `program` with `args`, its folder first on the `PATH` it gets (so a
/// Node program finds `node`).
pub fn command_at(program: &Path, args: &[&str]) -> AgentCommand {
    let mut path: Vec<PathBuf> = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    if let Some(rest) = std::env::var_os("PATH") {
        path.extend(std::env::split_paths(&rest));
    }
    let path = std::env::join_paths(path)
        .map_or_else(|_| String::new(), |p| p.to_string_lossy().into_owned());
    AgentCommand {
        program: program.display().to_string(),
        args: args.iter().map(|a| a.to_string()).collect(),
        env: vec![("PATH".to_string(), path)],
    }
}

/// An agent's or a fetched server's command (D-408: fetchers build them).
pub use oxide_acp::AgentCommand;

/// A program to fetch and run when it isn't installed (D-408): its
/// package, the program in it when that isn't the package's own, and the
/// program's arguments.
#[derive(Clone, Copy, Debug)]
pub struct Fetch<'a> {
    pub package: &'a str,
    pub bin: Option<&'a str>,
    pub args: &'a [&'a str],
}

/// Fetches and runs a package with the user's package manager (D-408):
/// given where programs are, the project's root and what to fetch; `None`
/// leaves it to the default (npx).
pub type Fetcher = fn(
    dirs: &[PathBuf],
    root: Option<&Path>,
    fetch: &Fetch,
) -> Option<Result<AgentCommand, String>>;

static FETCHER: std::sync::RwLock<Option<Fetcher>> = std::sync::RwLock::new(None);

/// The fetcher a language contributes (`LanguageContributions::fetcher`).
pub fn set_fetcher(f: Fetcher) {
    *FETCHER.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// The default: `npx -y` the package (or `--package=` it and run `bin`).
fn npx(dirs: &[PathBuf], fetch: &Fetch) -> Result<AgentCommand, String> {
    let npx = find_program_in(dirs, "npx").ok_or("needs Node.js (npx) to run it")?;
    let package = format!("--package={}", fetch.package);
    let mut all = vec!["-y"];
    match fetch.bin {
        Some(bin) => all.extend([package.as_str(), bin]),
        None => all.push(fetch.package),
    }
    all.extend_from_slice(fetch.args);
    Ok(command_at(&npx, &all))
}

/// An installed `program` if `dirs` have one, else `fetch` fetched and run
/// with the user's package manager (or why it can't be): how most agents
/// and many language servers are started.
pub fn installed_or_fetched(
    dirs: &[PathBuf],
    program: &str,
    args: &[&str],
    root: Option<&Path>,
    fetch: &Fetch,
) -> Result<AgentCommand, String> {
    if let Some(bin) = find_program_in(dirs, program) {
        return Ok(command_at(&bin, args));
    }
    let fetcher = *FETCHER.read().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = fetcher.and_then(|f| f(dirs, root, fetch)) {
        return r;
    }
    npx(dirs, fetch)
}

/// A user's own agent from Settings (D-261): its command split into the
/// program and its arguments (double quotes group words).
pub fn custom_command(command: &str) -> Result<AgentCommand, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for ch in command.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let Some((program, args)) = words.split_first() else {
        return Err("set its command in Settings ▸ Tools ▸ AI Agents".into());
    };
    let path = if program.contains('/') {
        PathBuf::from(program)
    } else {
        find_program(program).ok_or_else(|| format!("{program} not found"))?
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(command_at(&path, &args))
}

/// New Agent Session: a chat with the first agent that can start.
pub const NEW_SESSION: Action = Action::new("agents.newSession");
/// Ask Agent… (S26, the global prompt): a prompt for a new session.
pub const ASK: Action = Action::new("agents.ask");

/// Add to Agent Chat: the editor's selection (else its file) on the last
/// chat's prompt (D-261).
pub const ADD_TO_CHAT: Action = Action::new("agents.addToChat");

/// `toolwindow.agents`: show or hide the Agents window.
pub fn action() -> Action {
    Action(format!("toolwindow.{}", "agents").into())
}

/// A remembered session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    /// The agent's own id for it (empty until the agent gives one).
    pub id: String,
    /// Which agent (its contribution's id).
    pub agent: String,
    /// Its first prompt, as Air names sessions.
    pub title: String,
    /// Seconds since the epoch.
    pub created: u64,
    pub updated: u64,
    /// The worktree it runs in, if not the project folder (D-267).
    pub worktree: Option<SessionWorktree>,
    /// It runs in the agent's own interface, in a Terminal tab (S26).
    pub terminal: bool,
    /// The files it changed (D-1077), listed under it in Agent Sessions.
    pub files: Vec<Touched>,
    /// What it did, as its agent summed it up when asked (D-1077).
    pub summary: Option<String>,
}

/// A session's own checkout (D-267): the git worktree, the folder the
/// agent works in there (the project's place in the repository), and the
/// repository it's from (your checkout).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionWorktree {
    pub tree: oxide_git::worktree::Worktree,
    pub cwd: PathBuf,
    pub repo: PathBuf,
}

/// Why folder `dir` can't be opened, if it can't: "isn't there any more".
fn cant_open(dir: &Path) -> Option<String> {
    let e = std::fs::read_dir(dir).err()?;
    Some(if e.kind() == std::io::ErrorKind::NotFound {
        "isn't there any more".to_string()
    } else {
        format!("can't be opened ({e})")
    })
}

/// A worktree for a session of the project at `root`, made in `dir` on a
/// branch of its own (`oxide/agent-<time>`).
fn make_worktree(root: &Path, dir: &Path) -> Result<SessionWorktree, String> {
    // git names the repository canonically (`/private/var/…` for
    // `/var/…`): the project's place in it from the canonical path, and the
    // repository's folder in the project's own spelling, so paths match
    // the editors'.
    let top = oxide_git::worktree::toplevel(root)?;
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    let rel = canon
        .strip_prefix(&top)
        .unwrap_or(Path::new(""))
        .to_path_buf();
    let repo = root
        .ancestors()
        .nth(rel.components().count())
        .unwrap_or(root)
        .to_path_buf();
    let name = format!("agent-{}", now());
    let tree = oxide_git::worktree::add(&repo, &dir.join(&name), &format!("oxide/{name}"))?;
    let cwd = if rel.as_os_str().is_empty() {
        tree.path.clone()
    } else {
        tree.path.join(rel)
    };
    Ok(SessionWorktree { tree, cwd, repo })
}

/// The folder a session's worktree on `branch` is in: the branch's name
/// without OxIDE's `oxide/`, slashes as dashes.
fn worktree_folder(branch: &str) -> String {
    branch
        .strip_prefix("oxide/")
        .unwrap_or(branch)
        .replace('/', "-")
}

/// A session's worktree renamed to `branch`, its folder with it; why the
/// folder stayed, if it did.
fn rename_worktree(
    w: &SessionWorktree,
    branch: &str,
) -> Result<(SessionWorktree, Option<String>), String> {
    let (tree, stayed) =
        oxide_git::worktree::rename(&w.repo, &w.tree, branch, &worktree_folder(branch))?;
    let cwd = match w.cwd.strip_prefix(&w.tree.path) {
        Ok(rel) if !rel.as_os_str().is_empty() => tree.path.join(rel),
        _ => tree.path.clone(),
    };
    let repo = w.repo.clone();
    Ok((SessionWorktree { tree, cwd, repo }, stayed))
}

/// Work done off the UI thread for chats (by their tab's container).
enum Job {
    /// A new session's worktree renamed: what it was, and is now (with why
    /// its folder stayed, if it did).
    Renamed {
        chat: WidgetId,
        was: SessionWorktree,
        now: Result<(SessionWorktree, Option<String>), String>,
    },
    Worktree {
        chat: WidgetId,
        made: Result<SessionWorktree, String>,
    },
    Changes {
        chat: WidgetId,
        changes: Result<oxide_git::worktree::Changes, String>,
    },
    /// Other projects' sessions read (D-1077), as of a count of saves.
    Others {
        saves: u64,
        others: Vec<(PathBuf, Vec<Record>)>,
        /// The other recent projects a phone may start a session in.
        projects: Vec<sessions::RecentProject>,
    },
    /// Another project's branch (D-1084), for its away chats' headers.
    Branch {
        home: PathBuf,
        branch: Option<String>,
    },
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A new value for [`Agents::records_rev`].
fn next_rev() -> u64 {
    static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Sessions to and from JSON (`agents.json` in the project's state
/// folder).
pub fn records_to_json(records: &[Record]) -> Value {
    Value::Array(
        records
            .iter()
            .filter(|r| !r.id.is_empty())
            .map(|r| {
                let mut v = json!({
                    "id": r.id, "agent": r.agent, "title": r.title,
                    "created": r.created, "updated": r.updated,
                });
                if r.terminal {
                    v["terminal"] = json!(true);
                }
                if !r.files.is_empty() {
                    v["files"] = sessions::touched_to_json(&r.files);
                }
                if let Some(t) = &r.summary {
                    v["summary"] = json!(t);
                }
                if let Some(w) = &r.worktree {
                    v["worktree"] = json!({
                        "path": w.tree.path, "branch": w.tree.branch, "base": w.tree.base,
                        "cwd": w.cwd, "repo": w.repo,
                    });
                }
                v
            })
            .collect(),
    )
}

pub fn records_from_json(v: &Value) -> Vec<Record> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|r| {
                Some(Record {
                    id: r["id"].as_str()?.to_string(),
                    agent: r["agent"].as_str()?.to_string(),
                    title: r["title"].as_str().unwrap_or("").to_string(),
                    created: r["created"].as_u64().unwrap_or(0),
                    updated: r["updated"].as_u64().unwrap_or(0),
                    terminal: r["terminal"].as_bool().unwrap_or(false),
                    files: sessions::touched_from_json(&r["files"]),
                    summary: r["summary"].as_str().map(str::to_string),
                    worktree: r.get("worktree").and_then(|w| {
                        Some(SessionWorktree {
                            tree: oxide_git::worktree::Worktree {
                                path: PathBuf::from(w["path"].as_str()?),
                                branch: w["branch"].as_str()?.to_string(),
                                base: w["base"].as_str()?.to_string(),
                            },
                            cwd: PathBuf::from(w["cwd"].as_str()?),
                            repo: PathBuf::from(w["repo"].as_str()?),
                        })
                    }),
                })
            })
            .collect()
    })
}

/// A session's title from its first prompt: its first line, cut to 60
/// characters.
pub fn title_of(prompt: &str) -> String {
    let line = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let mut t: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        t.push('…');
    }
    if t.is_empty() {
        "New Session".into()
    } else {
        t
    }
}

/// What the workbench does for the agents.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Show a chat's tab (`title`) in the editor area, or select it.
    ShowTab {
        container: WidgetId,
        title: String,
        icon: Option<Icon>,
    },
    /// Add a chat's tab behind the one shown, leaving the selection and
    /// the focus where they are (a session a phone started).
    AddTab {
        container: WidgetId,
        title: String,
        icon: Option<Icon>,
    },
    /// A chat's tab is titled anew (its session's title came).
    Retitle { container: WidgetId, title: String },
    /// Read a file for an agent (an open editor's text first), lines from
    /// `line` (1-based), at most `limit`; answer with its text.
    Read {
        agent: usize,
        id: Value,
        path: PathBuf,
        line: Option<u32>,
        limit: Option<u32>,
    },
    /// Write a file for an agent: into its editor if open, else to disk,
    /// Local History keeping what it was; answer when done. `chat` keeps
    /// the edit for Review and Undo.
    Write {
        agent: usize,
        id: Value,
        chat: Option<usize>,
        path: PathBuf,
        content: String,
    },
    /// Bring this window forward (a session another window asked to see
    /// is open here, D-1084).
    FocusWindow,
    /// Run one of the IDE's tools for an agent (D-368); answer with
    /// [`Agents::answer_tool`].
    Tool(crate::agent_tools::ToolCall),
    /// Show what a file was before the agent's edits (`steps`, see
    /// [`revert`]) against now.
    Review { path: PathBuf, steps: Vec<Step> },
    /// Undo the agent's edits to a file (a file it made goes).
    Undo { path: PathBuf, steps: Vec<Step> },
    /// The Add menu for a chat's prompt (D-261), at a point (window px).
    AttachMenu { chat: usize, at: (f32, f32) },
    /// Voice input into the prompt, now focused (S21).
    VoiceInput,
    /// The prompt being spoken into (its composer) sent, once the last
    /// words are in it ([`Agents::send_prompt`]).
    SendSpoken(WidgetId),
    /// The files a session changed, to review together (D-261).
    ReviewAll(Vec<(PathBuf, Vec<Step>)>),
    /// Settings ▸ Tools ▸ AI Agents (the panel's Settings).
    OpenSettings,
    /// A session in the agent's own interface (S26): the Terminal tab
    /// titled so, else one started running `argv`; a Local History label
    /// put first when it's new.
    TerminalSession {
        title: String,
        argv: Vec<String>,
        label: Option<String>,
    },
    /// New Session's ▾ (D-262): the agents that are on, each with why it
    /// can't start if it can't (index, name, why not), at a point.
    AgentMenu {
        agents: Vec<(usize, String, Option<String>)>,
        at: (f32, f32),
    },
    /// A chat's changes' ▾ (Review Code, Undo All), at a point.
    ChangesMenu { chat: usize, at: (f32, f32) },
    /// A chat's references or artifacts, as a menu at a point (D-264).
    AssetsMenu {
        chat: usize,
        at: (f32, f32),
        items: Vec<AssetItem>,
    },
    /// A changed file's menu in the Changes sidebar (D-264).
    ChangeMenu {
        chat: usize,
        path: PathBuf,
        at: (f32, f32),
    },
    /// Confirm rolling back a chat's changes: one file's, or (`None`) all
    /// `files` of them.
    ConfirmRollback {
        chat: usize,
        path: Option<PathBuf>,
        files: usize,
    },
    /// Close a chat's tab (its session deleted).
    CloseTab(WidgetId),
    /// A message's menu in a chat's log (D-265): its entry, whether it's
    /// yours, whether the agent forks sessions, where.
    MessageMenu {
        chat: usize,
        entry: usize,
        user: bool,
        can_fork: bool,
        at: (f32, f32),
    },
    /// The context meter's menu (Show Context Usage, Compact Session).
    ContextMenu { chat: usize, at: (f32, f32) },
    /// Text for the clipboard (a message copied).
    CopyText(String),
    /// A diff of a file against what it was (a worktree's at its start,
    /// D-267).
    ReviewText { path: PathBuf, before: String },
    /// Ask for a new name for a new session's worktree, now on `branch`
    /// (answered with [`Agents::rename_worktree`]).
    RenameWorktree { chat: WidgetId, branch: String },
    /// A worktree's changes into your checkout (D-267), once confirmed:
    /// each file with its new text (`None`: deleted), and what's left out
    /// because you changed it since.
    Accept {
        files: Vec<(PathBuf, Option<String>)>,
        skipped: Vec<PathBuf>,
    },
    /// A session's menu in the Agents window (D-261): its id and title,
    /// and its project if it's another's (D-1077).
    SessionMenu {
        id: String,
        title: String,
        project: Option<PathBuf>,
        at: (f32, f32),
    },
    /// The menu of several selected sessions.
    SessionsMenu {
        sessions: Vec<SessionRef>,
        at: (f32, f32),
    },
    /// Sessions to delete, once confirmed.
    DeleteSessions(Vec<SessionRef>),
    /// A project's menu in the Agents window (D-1116): this project's
    /// (`None`) or another's (its folder), where.
    ProjectMenu {
        project: Option<PathBuf>,
        at: (f32, f32),
    },
    /// Another project's session opened (D-1077): its project opened
    /// (or brought forward), the session shown there.
    OpenProjectSession { root: PathBuf, id: String },
    /// A file opened in an editor (a closed session's file).
    OpenFile(PathBuf),
    /// A file linked in a message, opened in an editor at its line and
    /// column (0-based), if the link names one (D-1161).
    OpenAt(PathBuf, Option<(u32, u32)>),
    /// A web page linked in a message, opened in the browser (D-1161).
    OpenUrl(String),
    /// A commit message an agent wrote (D-1077): into the Commit window,
    /// with `files` ticked (all, if none).
    CommitMessage {
        message: String,
        files: Vec<PathBuf>,
    },
    /// A line for the status bar.
    Notice(String),
    /// An agent asks for a sign-in (S21): its ways, to choose from.
    SignIn {
        agent: usize,
        name: String,
        methods: Vec<oxide_acp::AuthMethod>,
    },
}

/// An edit an agent made (D-261): the text it replaced (`None`: it made
/// the file) and what it put there. Agents report the whole file or only
/// the part changed (Claude Code's Edit tool sends just the strings it
/// swapped), so both are undone the same way: see [`revert`].
pub type Step = (Option<String>, String);

/// `text` (a file's now; `None`: there's none) with the agent's `steps`
/// undone, the last first: a step whose text is the whole file gives back
/// what it replaced; one that's part of it, found once, is swapped back.
/// `Ok(None)`: the agent made the file (it should go). An error if the
/// file changed since so the edit can't be found.
pub fn revert(text: Option<&str>, steps: &[Step]) -> Result<Option<String>, String> {
    let mut cur = text.map(str::to_string);
    for (old, new) in steps.iter().rev() {
        let Some(t) = cur.as_deref() else {
            return Err("the file is gone".into());
        };
        cur = if t == new {
            old.clone()
        } else if let Some(o) = old
            && !new.is_empty()
            && t.matches(new.as_str()).count() == 1
        {
            Some(t.replacen(new.as_str(), o, 1))
        } else {
            return Err("it has changed since the agent's edit".into());
        };
    }
    Ok(cur)
}

/// A file a session changed (D-261), and its edits in order.
#[derive(Clone, Debug)]
struct Change {
    path: PathBuf,
    steps: Vec<Step>,
    /// Each edit's turn (how many messages you'd sent then; D-264).
    turns: Vec<usize>,
}

/// A row of a references or artifacts menu (D-264).
#[derive(Clone, Debug, PartialEq)]
pub struct AssetItem {
    /// "Issues", "Pull Requests", "Commits", "Websites", "Files"…
    pub section: String,
    pub label: String,
    pub target: AssetTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AssetTarget {
    Url(String),
    File(PathBuf),
    /// A monitor at work: its task's id and the command it watches.
    Monitor {
        id: String,
        command: String,
    },
}

/// A click in a chat.
#[derive(Clone, Debug, PartialEq)]
enum ChatClick {
    Send,
    Stop,
    /// A permission request answered: its item, the option and its name.
    Permission(usize, String, String),
    /// A diff's file and its edit.
    Review(PathBuf, Step),
    Undo(PathBuf, Step),
    /// A turn's changes (or one file's in it) shown as diffs, or undone.
    ReviewFiles(Vec<(PathBuf, Vec<Step>)>),
    UndoFiles(Vec<(PathBuf, Vec<Step>)>),
    Mode(usize),
    Model(usize),
    /// The Add button.
    Attach,
    /// The microphone: voice input into the prompt (S21).
    Voice,
    RemoveChip(usize),
    RemoveQueued(usize),
    /// Stop the agent's turn and send this queued prompt next (D-279).
    Interrupt(usize),
    /// A queued prompt back in the prompt box to edit (D-284).
    EditQueued(usize),
    /// A file chosen in the `@` lookup (D-287): its `@` token out of the
    /// prompt, the file on it as a chip.
    Mention(PathBuf),
    /// + ▸ Reference a File: `@` typed at the caret, opening the lookup.
    StartMention,
    /// Files pasted into the prompt (copied in the Finder; D-285).
    PasteFiles(Vec<PathBuf>),
    /// An image pasted into the prompt, as PNG (D-285).
    PasteImage(Vec<u8>),
    /// A slash command chosen (its name).
    Complete(String),
    ReviewAll,
    UndoAll,
    /// The changes' ▾.
    ChangesMenu,
    /// A fold in the log opened or closed (its key).
    Fold(String),
    /// The References (true) or Artifacts pill.
    Assets(bool),
    /// The Monitors pill.
    Monitors,
    /// The Changes sidebar's Rollback All, its Hide (or Review Code).
    RollbackAll,
    TogglePane,
    /// The Changes sidebar's Refresh (D-292).
    RefreshChanges,
    /// Whole Session (false) or Last Turn.
    ChangesMode(bool),
    /// A file in the sidebar opened (its row), or its menu asked for.
    ReviewFile(usize),
    FileMenu((f32, f32)),
    /// One file's edits undone (the sidebar's Rollback, confirmed).
    UndoFile(PathBuf),
    /// One file's edits shown as a diff.
    ReviewPath(PathBuf),
    /// Earlier rows of a long log (D-265).
    ShowEarlier,
    /// A message's action (its entry), or its menu asked for, where.
    Message(usize, MessageAct),
    MessageMenu(usize, (f32, f32)),
    /// The context meter clicked.
    ContextMenu,
    /// Jump to Latest: the log to its end, following again.
    JumpToLatest,
    /// Text sent as a prompt (a menu's `/compact`), queued if need be.
    SendText(String),
    /// Text sent with attachments (a phone's prompt with its pictures).
    SendWith(String, Vec<Attachment>),
    /// Where the session works: the project (0) or a new worktree (1).
    Place(usize),
    /// The new session's worktree renamed: its dialog asked for.
    RenameWorktree,
    /// A worktree's changes into your checkout.
    Accept,
    /// A picture or a video in a message clicked: the session's gallery
    /// opened at it (D-1797942146).
    OpenMedia(PathBuf),
    /// The gallery asked to open its picture or video elsewhere.
    Gallery(gallery::Act),
    /// A link in a message clicked (D-1161): a web page, or a file.
    OpenLink(String),
}

impl Chat {
    /// Its mode and options, as a preset of agent `agent`.
    fn setup(&self, name: String, agent: String) -> Preset {
        Preset {
            name,
            agent,
            mode: self.modes.as_ref().map(|m| m.current.clone()),
            options: self
                .config
                .iter()
                .filter(|o| !o.current.is_empty())
                .map(|o| (o.id.clone(), o.current.clone()))
                .collect(),
        }
    }

    /// A monitor started (listed once) or a task stopped (unlisted).
    fn task(&mut self, t: TaskEvent) {
        match t {
            TaskEvent::Monitor {
                id,
                description,
                command,
                timeout_ms,
            } => {
                if !self.monitors.iter().any(|m| m.id == id) {
                    self.monitors_dirty = true;
                    self.monitors.push(Monitor {
                        id,
                        description,
                        command,
                        expires: timeout_ms.map(|ms| {
                            std::time::Instant::now() + std::time::Duration::from_millis(ms)
                        }),
                    });
                }
            }
            TaskEvent::Stopped(id) => {
                let before = self.monitors.len();
                self.monitors.retain(|m| m.id != id);
                self.monitors_dirty |= self.monitors.len() != before;
            }
        }
    }

    /// A load that didn't finish: the log as it was before.
    fn undo_load(&mut self) {
        if let Some(h) = self.before_load.take() {
            self.log.set_history(h);
        }
    }

    /// The agent's process is gone, and its monitors with it.
    fn drop_monitors(&mut self) {
        if !self.monitors.is_empty() {
            self.monitors.clear();
            self.monitors_dirty = true;
        }
    }

    /// The agent works: on your prompt, or on a turn it began on its own
    /// (D-1114).
    fn working(&self) -> bool {
        self.turn.is_some() || self.resumed
    }

    /// What it's doing (D-474). Waiting for you wins over working: the
    /// agent's turn is still under way while it asks.
    fn state(&mut self) -> ChatState {
        if self.unanswered.0 != self.log.version {
            let waiting = self.log.entries.iter().rev().any(|e| {
                matches!(
                    e,
                    Entry::Permission { answered: None, .. }
                        | Entry::Question { answered: None, .. }
                )
            });
            self.unanswered = (self.log.version, waiting);
        }
        // A request in the log counts only during a turn: one left from a
        // replayed session waits for nothing.
        let asks = !self.asks.is_empty()
            || !self.plans.is_empty()
            || (self.unanswered.1 && self.working());
        if asks {
            ChatState::NeedsInput
        } else if self.opening.is_some() {
            ChatState::Starting
        } else if self.working() {
            ChatState::Working
        } else {
            ChatState::Idle
        }
    }
}

/// What a chat is doing (D-474): shown on its tab (a spinner, or a dot
/// when it waits for you) and beside its session in Agent Sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatState {
    Idle,
    /// The agent starting the session, or loading it.
    Starting,
    Working,
    /// A question, a plan to review or a permission waits for you.
    NeedsInput,
}

impl ChatState {
    /// In words ("" when idle).
    fn label(self) -> &'static str {
        match self {
            ChatState::Idle => "",
            ChatState::Starting => "Starting",
            ChatState::Working => "Working",
            ChatState::NeedsInput => "Needs input",
        }
    }

    /// As Agent Sessions' icon shows it (D-1039): a spinner while it
    /// starts or works, the attention dot (a tab's) when it waits for
    /// you, the agent's icon alone when idle; its words as the tooltip.
    fn node_state(self) -> Option<NodeState> {
        (self != ChatState::Idle).then(|| NodeState {
            spinning: matches!(self, ChatState::Starting | ChatState::Working),
            dot: (self == ChatState::NeedsInput).then(|| oxide_ui::theme::ATTENTION.into()),
            text: self.label().into(),
        })
    }
}

/// An open session.
struct Chat {
    record: Record,
    agent: usize,
    /// Its agent's process (`Agents::runtimes`): the agent's own for this
    /// project's sessions, else one in the session's project (D-1084).
    slot: usize,
    /// The project its session is of, when not this window's (an away
    /// chat, D-1084): its record is kept in that project's file.
    home: Option<PathBuf>,
    session: Option<String>,
    /// A preset to apply once the agent has opened the session (S26).
    preset: Option<Preset>,
    /// `session/new` or `session/load` under way.
    opening: Option<RequestId>,
    /// Its agent asked for a sign-in first (S21): not opened again until
    /// it's signed in.
    needs_sign_in: bool,
    /// The turn under way.
    turn: Option<RequestId>,
    /// A turn the agent began on its own is under way (D-1114).
    resumed: bool,
    /// Prompts waiting: typed before the session was ready, or while the
    /// agent works (D-261: Air's queue), with their attachments.
    queued: Vec<Queued>,
    /// What the next prompt carries.
    attachments: Vec<Attachment>,
    /// The agent's slash commands.
    commands: Vec<SlashCommand>,
    /// The files this session changed.
    changes: Vec<Change>,
    /// Context used: (tokens used, the context's size).
    usage: Option<(u64, u64)>,
    /// "2 files changed  +14 −3", kept with `changes`.
    changes_text: String,
    queue_box: WidgetId,
    chips: WidgetId,
    /// The slash commands' lookup under the prompt's line (D-270, D-275):
    /// its overlay
    /// and list, the commands it lists, and the text it was dismissed at
    /// (Escape; it stays away until the text changes).
    hint_popup: Option<(WidgetId, WidgetId)>,
    hint_names: Rc<RefCell<Vec<String>>>,
    hint_dismissed: Option<String>,
    /// The `@` lookup of files (D-287): its overlay and list, the files it
    /// lists, what it shows, and the token it was dismissed at.
    mention_popup: Option<(WidgetId, WidgetId)>,
    mention_paths: Rc<RefCell<Vec<PathBuf>>>,
    shown_mentions: Vec<PathBuf>,
    mention_dismissed: Option<String>,
    /// The meters' row (D-264) and what it shows.
    meters: WidgetId,
    shown_meters: Vec<String>,
    /// What the session has cost, if the agent says.
    cost: Option<(f64, String)>,
    /// The references and artifacts pills, what they list, and the log's
    /// version they were found in.
    pills: WidgetId,
    /// The row holding the pills and Jump to Latest (D-265).
    pill_row: WidgetId,
    jump: WidgetId,
    assets: Vec<log::Asset>,
    assets_seen: u64,
    /// The monitors at work (the agent watching commands in the
    /// background), whether the list changed since the pills showed it,
    /// and when the next times out (a frame is asked for then).
    monitors: Vec<Monitor>,
    monitors_dirty: bool,
    monitors_wake: Option<std::time::Instant>,
    /// The Changes sidebar; hidden by you; showing the last turn only;
    /// what it shows.
    pane: panes::ChangesPane,
    pane_hidden: bool,
    last_turn: bool,
    shown_pane: u64,
    add: WidgetId,
    header: WidgetId,
    /// The hairline under the header (D-276), shown with it.
    divider: WidgetId,
    branch_label: WidgetId,
    review: WidgetId,
    changes_menu: WidgetId,
    scroll: WidgetId,
    /// The log and, laid over its faded foot, the pills and Jump to
    /// Latest (D-468).
    log_area: WidgetId,
    /// Above and below the composer while the chat is empty (centring it).
    spaces: [WidgetId; 2],
    context_row: WidgetId,
    dock: WidgetId,
    composer_box: WidgetId,
    /// The prompt's field, two to five lines tall as its text needs
    /// (D-300), and the rows it's sized for.
    field: WidgetId,
    field_rows: usize,
    /// The row under the field, the space in it that a waveform takes
    /// while the prompt is spoken into (D-1798490788), and the waveform.
    inner: WidgetId,
    spacer: WidgetId,
    waveform: Option<WidgetId>,
    /// The branch under the prompt (D-272).
    below_branch: WidgetId,
    stop: WidgetId,
    /// Shown as empty (the composer centred) and with the field focused.
    shown_layout: Option<(bool, bool)>,
    shown_branch: Option<String>,
    /// What the queue, chips, hints and changes show (each rebuilt when
    /// it changes).
    shown_extra: Extras,
    /// Replaying a loaded session: its messages are history.
    loading: bool,
    /// Its session couldn't open, or its agent stopped (the log says why):
    /// nothing is tried again until its next prompt (D-1798065822).
    stopped: bool,
    /// What the log had before the session loading now was asked for: the
    /// replay takes its place, or it comes back if that fails.
    before_load: Option<log::History>,
    /// A phone opened it, and it has no tab (D-1797501492); `None` once it
    /// has one.
    no_tab: Option<remote::NoTab>,
    /// Shown in the transcript's place while it loads (D-321).
    skeleton: WidgetId,
    /// The agent's questions waiting (D-322), oldest first: the request
    /// and its questions; the first shown as a card in the slot above the
    /// composer.
    asks: Vec<(Value, Vec<question::Question>)>,
    /// Whether the log holds a request still unanswered, and the log's
    /// version that was found at (scanned again only when it moves on).
    unanswered: (u64, bool),
    card: Option<question::QuestionCard>,
    /// Plans waiting for review (D-323), oldest first, shown in the same
    /// slot once no question is.
    plans: Vec<plan::PlanAsk>,
    plan_card: Option<plan::PlanCard>,
    question_slot: WidgetId,
    container: WidgetId,
    doc: WidgetId,
    composer: WidgetId,
    send: WidgetId,
    mode: WidgetId,
    model: WidgetId,
    status: WidgetId,
    /// Its log (D-264).
    log: Log,
    /// Its worktree, if it runs in one (D-267); being made; the picker.
    worktree: Option<SessionWorktree>,
    preparing: bool,
    /// Preparing because its worktree is being renamed.
    renaming: bool,
    /// A phone asked for this session in a worktree: until there is one
    /// it doesn't open, so it never works in the checkout instead.
    needs_worktree: bool,
    place: WidgetId,
    /// Rename Worktree, beside the picker.
    rename_place: WidgetId,
    /// The worktree's changes from git, the log's version they were asked
    /// at, whether an ask is under way, and the sidebar's rows' files.
    git: Option<oxide_git::worktree::Changes>,
    /// Bumped each time `git` changes: what's derived from it (the
    /// sidebar, the session's files) is kept by this, not by going over
    /// every commit's files each frame.
    git_rev: u64,
    git_asked: u64,
    git_busy: bool,
    git_rows: Vec<Option<PathBuf>>,
    modes: Option<Modes>,
    config: Vec<ConfigOption>,
    clicks: Rc<RefCell<Vec<ChatClick>>>,
    /// Mode and model shown (to set the pickers only when they change).
    shown: (Vec<String>, usize, Vec<String>, usize),
    /// The tab's title as last given.
    tab_title: String,
    /// Its subagents as Agent Sessions lists them, and the log's version
    /// they were found at.
    subs: (u64, Vec<SubRow>),
    /// What its remembered files were last worked out from (D-1077), the
    /// files its edits touched then, and those whose edits were undone.
    touched_key: u64,
    touched_paths: std::collections::HashSet<PathBuf>,
    dropped: std::collections::HashSet<PathBuf>,
    /// A summary or commit message asked for before the session was
    /// ready (D-1077).
    pending_ask: Option<Ask>,
}

/// A subagent's own tab, opened from Agent Sessions: its work as a
/// transcript to read, following its session's while that's open.
struct SubagentTab {
    /// Its session's chat (by its tab) and its launch's tool call id.
    chat: WidgetId,
    launch: String,
    container: WidgetId,
    doc: WidgetId,
    log: Log,
    clicks: Rc<RefCell<Vec<ChatClick>>>,
    /// Its session's log version last copied, and whether it's running.
    seen: u64,
    running: bool,
    title: String,
    /// Where its session works (its worktree, or its project): what its
    /// links' paths are relative to, kept should its session's tab close
    /// (D-1161).
    cwd: PathBuf,
}

/// A session in Agent Sessions' list: its project if it's another's
/// (D-1077), its id and title.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionRef {
    pub project: Option<PathBuf>,
    pub id: String,
    pub title: String,
}

/// A row of Agent Sessions' tree, by node.
#[derive(Clone, Debug, PartialEq)]
enum PanelRow {
    /// The tree's root (not shown).
    Root,
    /// A project: this one (`None`), or another (its folder; D-1077).
    Project(Option<PathBuf>),
    /// A session (its id).
    Session(String),
    /// Another project's session (D-1077): its folder and the session's id.
    Other { root: PathBuf, id: String },
    /// A file a session changed (D-1077): the session's project (`None`:
    /// this one), its id, the file.
    File {
        root: Option<PathBuf>,
        id: String,
        path: PathBuf,
    },
    /// A subagent of the open session in tab `chat` (its launch's id).
    Subagent { chat: WidgetId, launch: String },
}

/// The log's line for permission request `id`: answered as `record`.
fn mark_permission(log: &mut Log, id: &Value, record: &str) {
    for e in &mut log.entries {
        if let Entry::Permission {
            id: q,
            answered: answered @ None,
            ..
        } = e
            && q == id
        {
            *answered = Some(record.to_string());
        }
    }
    log.dirty = true;
}

/// The log's line for question `id`: answered as `record`.
fn mark_question(log: &mut Log, id: &Value, record: &str) {
    for e in &mut log.entries {
        if let Entry::Question {
            id: q,
            answered: answered @ None,
            ..
        } = e
            && q == id
        {
            *answered = Some(record.to_string());
        }
    }
    log.dirty = true;
}

/// What a chat's queue, chips, slash hints and changes bar show.
type Extras = (Vec<String>, Vec<String>, Vec<SlashCommand>, String);

/// A running agent.
struct Runtime {
    client: AcpClient,
    ready: bool,
    load_session: bool,
    embedded_context: bool,
    delete_session: bool,
    fork_session: bool,
    /// How it signs in (`authMethods`), and a sign-in under way (S21).
    auth_methods: Vec<oxide_acp::AuthMethod>,
    auth_request: Option<RequestId>,
}

/// Clicks in the Agents window.
#[derive(Clone, Debug, PartialEq)]
enum PanelClick {
    New(usize),
    Open(usize),
    /// A session's or a project's row's menu, where.
    Menu((f32, f32)),
    /// ⌫ on the selected rows.
    Delete,
    Configure,
    /// New Session's ▾.
    AgentMenu,
}

#[derive(Default)]
pub struct Agents {
    /// The user's MCP servers and the stand-in for the IDE's (D-694), as
    /// `session/new` takes them.
    other_mcp: (Vec<Value>, Option<Value>),
    /// Agents' API keys by id (S21), the agent Test Connection started,
    /// and each running agent's name and version.
    api_keys: std::collections::HashMap<String, String>,
    testing: Option<usize>,
    infos: std::collections::HashMap<usize, oxide_acp::AgentInfo>,
    root: PathBuf,
    agents: Vec<AgentContribution>,
    runtimes: Vec<Option<Runtime>>,
    records: Vec<Record>,
    store: Option<PathBuf>,
    chats: Vec<Chat>,
    /// The window's agents column and sessions list, once built.
    panel: Rc<RefCell<Option<(WidgetId, WidgetId)>>>,
    panel_clicks: Rc<RefCell<Vec<PanelClick>>>,
    /// The panel shows what's current.
    panel_dirty: bool,
    /// Each open chat's session and state, as Agent Sessions shows them.
    /// (Each its session's project if another's, D-1084.)
    shown_states: Vec<(Option<PathBuf>, String, ChatState)>,
    /// Each open chat's session, tab and subagents, as it shows them.
    shown_subs: Vec<(String, WidgetId, Vec<SubRow>)>,
    /// What each node of its tree is.
    panel_rows: Vec<PanelRow>,
    /// Subagents' own tabs.
    subtabs: Vec<SubagentTab>,
    /// Which agents are on (Settings ▸ Tools ▸ AI Agents, D-261).
    enabled: Vec<bool>,
    /// Agents are asked to put decisions to you as questions (D-322).
    ask_questions: bool,
    /// The chat last shown or typed in (where Add to Agent Chat goes).
    last_chat: Option<WidgetId>,
    /// What voice input is hearing now, for the prompt it goes to: set by
    /// the workbench before each `poll`.
    pub speaking: Option<crate::voice::Speaking>,
    /// Saved setups of agent, mode and options (S26), from the settings.
    presets: Vec<Preset>,
    /// The project's Git branch (chats' headers).
    branch: Option<String>,
    /// The project's version control system has no worktrees.
    pub no_worktrees: bool,
    /// Each agent's account limits, as it last reported them (D-264).
    limits: Vec<Option<Vec<Limit>>>,
    /// References' titles and states from the code host (D-265), by URL
    /// (`None`: asked, or none to be had), and where answers come in.
    titles: std::collections::HashMap<String, Option<(String, String)>>,
    title_answers: Option<std::sync::mpsc::Receiver<TitleAnswer>>,
    title_sender: Option<std::sync::mpsc::Sender<TitleAnswer>>,
    /// Wakes the UI thread (from `poll`), for answers from other threads.
    wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    /// Environment for the agents' processes, from profiles (D-267).
    env: Vec<(String, String)>,
    /// Chats' work done off the UI thread (worktrees, their changes).
    jobs: Option<(std::sync::mpsc::Sender<Job>, std::sync::mpsc::Receiver<Job>)>,
    /// New Session's button in the panel (its icon follows the default
    /// agent's).
    new_button: Rc<RefCell<Option<WidgetId>>>,
    /// Project files matching a query, for the `@` lookup (the workbench's
    /// file index; D-287), and the files open in editors (listed first).
    file_matcher: Option<FileMatcher>,
    open_files: Vec<PathBuf>,
    /// Safe Mode (D-750): no agent starts (they read the project's own
    /// settings, hooks and servers) until the project is trusted.
    pub held: bool,
    /// Other projects' sessions (D-1077): each recent project with its
    /// sessions, newest first; the count of saves they were read at; a
    /// read under way.
    others: Vec<(PathBuf, Vec<Record>)>,
    others_seen: Option<u64>,
    /// The other recent projects a phone may start a session in, read
    /// with `others`.
    recent_projects: Vec<sessions::RecentProject>,
    /// Phones list every project's sessions: the other projects' are read
    /// though this window's list isn't shown.
    for_phones: bool,
    /// Moves whenever a remembered session, of any project, changes (never
    /// the same for two `Agents`).
    records_rev: u64,
    others_busy: bool,
    /// While it's here, this window owns its project's sessions file
    /// (other windows send it renames and deletes).
    alive: Option<std::sync::Arc<()>>,
    /// A file's icon by its name (the workbench's), for files under
    /// sessions.
    icon_for: Option<IconFor>,
    /// Rows of the list opened by themselves once (projects, open
    /// sessions): after that, as you leave them.
    opened_once: std::collections::HashSet<String>,
    /// Hidden sessions writing summaries and commit messages (D-1077).
    sides: Vec<asks::Side>,
    /// Agents' processes for other projects' sessions opened here
    /// (D-1084): `runtimes` past the agents' own, each its agent and the
    /// project it was started in.
    away: Vec<(usize, PathBuf)>,
    /// The count of changes to open chats (any window's) the list shows.
    open_seen: Option<u64>,
    /// Away chats' projects' branches, as their headers show them.
    home_branches: std::collections::HashMap<PathBuf, Option<String>>,
}

/// A file's icon by its name.
pub type IconFor = Rc<dyn Fn(&str) -> Icon>;

/// Project files matching a query, best first, at most a limit.
pub type FileMatcher = Rc<dyn Fn(&str, usize) -> Vec<PathBuf>>;

/// A reference's URL and its title and state, if the code host gave them.
type TitleAnswer = (String, Option<(String, String)>);

/// The setting that asks agents to put decisions to you as questions
/// (D-322), and what they're told: appended to their system prompt, for
/// agents that take one.
pub const ASK_QUESTIONS_KEY: &str = "agents.ask_questions";
pub const ASK_QUESTIONS: &str = "You're working inside an IDE, with the user there to answer. When a decision is theirs to make, ask instead of guessing: when the request is ambiguous, when there are several reasonable approaches with real trade-offs, or before something that's hard to undo. Use your tool for asking the user questions: give each question two to four short, distinct options, mark the one you'd pick as recommended, and say in an option's description what it means for the work. The IDE shows them as a form the user answers in a click, so it's quick for them. Don't ask what you can find out yourself by reading the code or running something, and don't ask for permission to do what was clearly asked.";

/// The settings key turning an agent on (`agents.<id>.enabled`).
pub fn enabled_key(id: &str) -> String {
    format!("agents.{id}.enabled")
}

/// The agents' page in Settings.
pub const SETTINGS_PAGE: &str = "Tools/AI Agents";

/// Presets (S26): a line each.
pub const PRESETS_KEY: &str = "agents.presets";

/// A saved setup (S26, RustRover's agent presets): an agent, its mode and
/// options (the model, reasoning effort… by their ids), under a name.
/// Kept in the settings as a line: `Name: agent=my-agent; mode=plan;
/// model=opus; effort=high`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    pub agent: String,
    pub mode: Option<String>,
    pub options: Vec<(String, String)>,
}

impl Preset {
    pub fn parse(line: &str) -> Option<Self> {
        let (name, rest) = line.split_once(':')?;
        let mut p = Preset {
            name: name.trim().to_string(),
            ..Default::default()
        };
        for pair in rest.split(';') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "agent" => p.agent = v.to_string(),
                "mode" => p.mode = Some(v.to_string()),
                "" => {}
                _ => p.options.push((k.to_string(), v.to_string())),
            }
        }
        (!p.name.is_empty() && !p.agent.is_empty()).then_some(p)
    }

    pub fn line(&self) -> String {
        let mut parts = vec![format!("agent={}", self.agent)];
        if let Some(m) = &self.mode {
            parts.push(format!("mode={m}"));
        }
        parts.extend(self.options.iter().map(|(k, v)| format!("{k}={v}")));
        format!("{}: {}", self.name, parts.join("; "))
    }
}

/// What applying a preset to a session changes: (`mode` or an option's
/// id, value), only what the agent offers and isn't so already.
pub fn preset_changes(
    p: &Preset,
    modes: Option<&Modes>,
    config: &[ConfigOption],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let (Some(m), Some(ms)) = (&p.mode, modes)
        && ms.current != *m
        && ms.available.iter().any(|a| a.id == *m)
    {
        out.push(("mode".to_string(), m.clone()));
    }
    for (id, v) in &p.options {
        if let Some(o) = config.iter().find(|o| o.id == *id)
            && o.current != *v
            && (o.choices.is_empty() || o.choices.iter().any(|c| c.0 == *v))
        {
            out.push((id.clone(), v.clone()));
        }
    }
    out
}

/// How agent `id` signs in (S21): `agent` (its own sign-in) or `api_key`
/// (a key from the keychain).
pub fn sign_in_key(id: &str) -> String {
    format!("agents.{id}.sign_in")
}

/// Set API Key… and Test Connection for agent `id` (S21), as actions.
pub const SET_API_KEY_PREFIX: &str = "agents.setApiKey.";
pub const TEST_CONNECTION_PREFIX: &str = "agents.testConnection.";

/// The custom agent's id (Settings ▸ Tools ▸ AI Agents: its name and
/// command).
pub const CUSTOM: &str = "custom";

/// Set for agents the IDE runs (D-693): the stdio bridge (`oxide mcp`)
/// they start then leaves the IDE's tools to their session's own server.
pub const SESSION_ENV: &str = "OXIDE_AGENT_SESSION";

/// The ACP client's name for itself.
pub(crate) const CLIENT: (&str, &str) = ("OxIDE", "0.0.0");

impl Agents {
    /// The project's agents and its remembered sessions (`store`: the
    /// sessions' file in the project's state folder; `None` keeps them in
    /// memory only, as in tests).
    pub fn new(root: PathBuf, agents: Vec<AgentContribution>, store: Option<PathBuf>) -> Self {
        let records = store
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| records_from_json(&v))
            .unwrap_or_default();
        let n = agents.len();
        let enabled = agents.iter().map(|a| a.default_enabled).collect();
        Self {
            root,
            agents,
            enabled,
            limits: vec![None; n],
            runtimes: (0..n).map(|_| None).collect(),
            records,
            store,
            panel_dirty: true,
            records_rev: next_rev(),
            shown_states: Vec::new(),
            ask_questions: true,
            ..Default::default()
        }
    }

    /// The same window with these agents and that session file (its
    /// panel's widgets kept).
    pub fn with_agents(self, agents: Vec<AgentContribution>, store: Option<PathBuf>) -> Self {
        let mut next = Self::new(self.root.clone(), agents, store);
        next.panel = self.panel;
        next.panel_clicks = self.panel_clicks;
        next.new_button = self.new_button;
        next.file_matcher = self.file_matcher;
        next.open_files = self.open_files;
        next.held = self.held;
        next.for_phones = self.for_phones;
        next.other_mcp = self.other_mcp;
        next.icon_for = self.icon_for;
        next.opened_once = self.opened_once;
        next
    }

    /// Files' icons by name, for the files listed under sessions.
    pub fn set_icon_for(&mut self, f: IconFor) {
        self.icon_for = Some(f);
        self.panel_dirty = true;
    }

    /// A chat waits for its agent to start (held in Safe Mode, D-750).
    pub fn wants_start(&self) -> bool {
        (0..self.runtimes.len()).any(|i| {
            self.runtimes[i].is_none()
                && self.agents[self.agent_of(i)].command.is_ok()
                && self.chats.iter().any(|c| c.slot == i)
        })
    }

    /// The user's MCP servers (D-694) and the stand-in for the IDE's own,
    /// for sessions started from now on.
    pub fn set_other_mcp_servers(&mut self, servers: Vec<Value>, stand_in: Option<Value>) {
        if self.other_mcp == (servers.clone(), stand_in.clone()) {
            return;
        }
        self.other_mcp = (servers, stand_in);
        let n = self.agents.len();
        for (slot, rt) in self.runtimes.iter().enumerate() {
            if let Some(rt) = rt {
                // The stand-in for the IDE's tools: this project's only.
                let stand_in = (slot < n).then(|| self.other_mcp.1.clone()).flatten();
                rt.client
                    .set_other_mcp_servers(self.other_mcp.0.clone(), stand_in);
            }
        }
    }

    /// Another agent (one installed from the registry, D-695), after the
    /// others.
    pub fn add_agent(&mut self, a: AgentContribution) {
        if self.agents.iter().any(|x| x.id == a.id) {
            return;
        }
        // Before the custom agent, which stays last.
        let at = self
            .agents
            .iter()
            .position(|x| x.id == CUSTOM)
            .unwrap_or(self.agents.len());
        // Chats keep their agent's index, and every runtime from `at` on
        // moves up one, the away ones (after the agents') included.
        for c in self.chats.iter_mut() {
            if c.agent >= at {
                c.agent += 1;
            }
            if c.slot >= at {
                c.slot += 1;
            }
        }
        for (a, _) in &mut self.away {
            if *a >= at {
                *a += 1;
            }
        }
        self.shift_sides(at);
        self.enabled.insert(at, a.default_enabled);
        self.limits.insert(at, None);
        self.runtimes.insert(at, None);
        self.agents.insert(at, a);
        self.panel_dirty = true;
    }

    /// The agents' indices by id.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.agents.iter().position(|a| a.id == id)
    }

    /// + ▸ Reference a File: `@` in chat `i`'s prompt, on the next poll.
    pub fn start_mention(&mut self, i: usize) {
        if let Some(c) = self.chats.get(i) {
            c.clicks.borrow_mut().push(ChatClick::StartMention);
        }
    }

    /// Where the `@` lookup finds project files (D-287).
    pub fn set_file_matcher(&mut self, f: FileMatcher) {
        self.file_matcher = Some(f);
    }

    /// The files open in editors, most recent first: the `@` lookup lists
    /// them before others (D-287).
    pub fn set_open_files(&mut self, files: Vec<PathBuf>) {
        self.open_files = files;
    }

    /// The presets (S26), from the settings' lines.
    pub fn set_presets(&mut self, lines: &[String]) {
        self.presets = lines.iter().filter_map(|l| Preset::parse(l)).collect();
    }

    pub fn presets(&self) -> &[Preset] {
        &self.presets
    }

    /// A new session set up as preset `i` (S26): its agent, then its mode
    /// and options once the agent has opened it.
    pub fn new_session_with_preset(&mut self, tree: &mut WidgetTree, i: usize) -> Vec<Effect> {
        let Some(p) = self.presets.get(i).cloned() else {
            return Vec::new();
        };
        let Some(agent) = self.agents.iter().position(|a| a.id == p.agent) else {
            return vec![Effect::Notice(format!(
                "The preset {} names an agent OxIDE doesn't have ({})",
                p.name, p.agent
            ))];
        };
        if !self.enabled[agent] {
            return vec![Effect::Notice(format!(
                "{} is off (Settings ▸ Tools ▸ AI Agents)",
                self.agents[agent].name
            ))];
        }
        let out = self.new_session(tree, Some(agent));
        if let Some(c) = self.chats.last_mut() {
            c.preset = Some(p);
        }
        out
    }

    /// A new session that's sent `prompt` once it's open (S26: Ask Agent).
    pub fn new_session_with_prompt(&mut self, tree: &mut WidgetTree, prompt: &str) -> Vec<Effect> {
        let n = self.chats.len();
        let out = self.new_session(tree, None);
        if self.chats.len() > n
            && let Some(c) = self.chats.last_mut()
        {
            c.queued.push(Queued::new(prompt.to_string(), Vec::new()));
        }
        out
    }

    /// The chat last shown's setup, as a preset named `name` (S26).
    pub fn preset_from_shown(&self, name: &str) -> Option<Preset> {
        let c = self
            .chats
            .iter()
            .find(|c| Some(c.container) == self.last_chat)
            .or_else(|| self.last_with_tab().map(|i| &self.chats[i]))?;
        Some(c.setup(name.trim().to_string(), self.agents[c.agent].id.to_string()))
    }

    /// Open a remembered session by its id (S26: the toolbar's menu).
    pub fn open_session(&mut self, tree: &mut WidgetTree, id: &str) -> Vec<Effect> {
        // Open here already: this project's, or another's (D-1084).
        if let Some(i) = self.chats.iter().position(|c| c.record.id == id) {
            return vec![self.show_effect(i)];
        }
        match self.sorted_records().iter().position(|r| r.id == id) {
            Some(r) => self.open_record(tree, r),
            None => Vec::new(),
        }
    }

    /// The agents that are on and have a terminal interface (S26):
    /// (index, name, why it can't start there).
    pub fn terminal_agents(&self) -> Vec<(usize, String, Option<String>)> {
        (0..self.agents.len())
            .filter(|&i| self.enabled[i])
            .filter_map(|i| {
                let a = &self.agents[i];
                let cmd = a.terminal?;
                let why = find_program(cmd.program)
                    .is_none()
                    .then(|| format!("{} isn't installed", cmd.program));
                Some((i, a.name.clone(), why))
            })
            .collect()
    }

    /// A session in agent `agent`'s own interface, in a Terminal tab (S26):
    /// listed with the others, its changes kept from its start by Local
    /// History (a label).
    pub fn new_terminal_session(&mut self, agent: usize) -> Vec<Effect> {
        let Some(cmd) = self.agents.get(agent).and_then(|a| a.terminal) else {
            return Vec::new();
        };
        let Some(program) = find_program(cmd.program) else {
            return vec![Effect::Notice(format!("{} isn't installed", cmd.program))];
        };
        let name = self.agents[agent].name.clone();
        let t = now();
        let n = self
            .records
            .iter()
            .filter(|r| r.terminal && r.agent == self.agents[agent].id)
            .count()
            + 1;
        let title = format!("{name} in Terminal #{n}");
        self.records.push(Record {
            id: format!("terminal-{t}-{n}"),
            agent: self.agents[agent].id.to_string(),
            title: title.clone(),
            created: t,
            updated: t,
            worktree: None,
            terminal: true,
            ..Default::default()
        });
        self.save();
        self.panel_dirty = true;
        vec![Effect::TerminalSession {
            label: Some(format!("{title} started")),
            title,
            argv: vec![program.to_string_lossy().into_owned()],
        }]
    }

    /// Whether session `id` runs in a terminal (S26).
    pub fn is_terminal_session(&self, id: &str) -> bool {
        self.records.iter().any(|r| r.id == id && r.terminal)
    }

    /// Whether project `root`'s session `id` runs in its agent's own
    /// interface (another project's, as last read).
    pub fn is_terminal_session_in(&self, root: &Path, id: &str) -> bool {
        self.others
            .iter()
            .find(|(p, _)| p == root)
            .is_some_and(|(_, rs)| rs.iter().any(|r| r.id == id && r.terminal))
    }

    /// Whether chat `i`'s session is another project's (D-1084): its
    /// changes aren't this project's to commit.
    pub fn is_away(&self, i: usize) -> bool {
        self.chats.get(i).is_some_and(|c| c.home.is_some())
    }

    /// Project `root`'s session `id` opened in this window (D-1084): its
    /// chat shown if it's open here; shown in the window that has it
    /// open, if another does; else opened here, its agent working in its
    /// own project. A session that runs in its agent's own interface
    /// opens in its project's window.
    pub fn open_away(&mut self, tree: &mut WidgetTree, root: &Path, id: &str) -> Vec<Effect> {
        if root == self.root {
            return self.open_session(tree, id);
        }
        if let Some(i) = self
            .chats
            .iter()
            .position(|c| c.home.as_deref() == Some(root) && c.record.id == id)
        {
            return vec![self.show_effect(i)];
        }
        if let Some(out) = self.show_elsewhere(root, id) {
            return out;
        }
        let Some(record) = self
            .others
            .iter()
            .find(|(p, _)| p == root)
            .and_then(|(_, rs)| rs.iter().find(|r| r.id == id))
            .cloned()
        else {
            return vec![Effect::Notice("That session isn't there any more".into())];
        };
        if record.terminal {
            return vec![Effect::OpenProjectSession {
                root: root.to_path_buf(),
                id: id.to_string(),
            }];
        }
        let Some(agent) = self.index_of(&record.agent) else {
            return vec![Effect::Notice(format!(
                "No agent \"{}\" installed",
                record.agent
            ))];
        };
        let slot = self.slot_for(agent, Some(root));
        let i = self.open_chat(tree, slot, record, true);
        if !self.home_branches.contains_key(root) {
            self.ask_branch(root.to_path_buf());
        }
        self.panel_dirty = true;
        vec![self.show_effect(i)]
    }

    /// Session `id` of project `root`, if another window in this process
    /// has it open: shown there, that window brought forward (D-1084).
    fn show_elsewhere(&mut self, root: &Path, id: &str) -> Option<Vec<Effect>> {
        let alive = self.alive.as_ref()?;
        let (window, _) = sessions::open_elsewhere(alive, root, id)?;
        sessions::send_op(&window, sessions::Op::Show { id: id.to_string() }).then(Vec::new)
    }

    /// The agents that are on: (index, name, why it can't start).
    pub fn menu_agents(&self) -> Vec<(usize, String, Option<String>)> {
        (0..self.agents.len())
            .filter(|&i| self.enabled[i])
            .map(|i| {
                let a = &self.agents[i];
                (i, a.name.clone(), a.command.as_ref().err().cloned())
            })
            .collect()
    }

    /// Agent Sessions' list of sessions, once built.
    /// Chat `i`'s prompt field.
    #[cfg(test)]
    pub fn composer(&self, i: usize) -> Option<WidgetId> {
        self.chats.get(i).map(|c| c.composer)
    }

    #[cfg(test)]
    pub fn panel_list(&self) -> Option<WidgetId> {
        self.panel.borrow().map(|(_, list)| list)
    }

    /// Whether a chat is open in a tab (to save a preset from).
    pub fn has_chat(&self) -> bool {
        self.last_with_tab().is_some()
    }

    /// The newest chat with a tab: one only a phone has open isn't picked
    /// for something done here.
    fn last_with_tab(&self) -> Option<usize> {
        self.chats.iter().rposition(|c| c.no_tab.is_none())
    }

    /// New Session with the first agent that can start, on the next poll.
    pub fn request_new_session(&mut self) {
        if let Some(a) = self.default_agent() {
            self.panel_clicks.borrow_mut().push(PanelClick::New(a));
        }
    }

    /// Environment variables for the agents' processes (profiles', D-267),
    /// from their next start.
    pub fn set_env(&mut self, env: Vec<(String, String)>) {
        self.env = env;
    }

    /// Agents' API keys (S21), by agent id: given to the agent as its
    /// variable (`AgentContribution::api_key_env`) from its next start.
    pub fn set_api_keys(&mut self, keys: std::collections::HashMap<String, String>) {
        self.api_keys = keys;
    }

    /// Sign agent `agent` in with one of its ways (S21); its chats open
    /// once it's done.
    pub fn authenticate(&mut self, agent: usize, method: &str) {
        if let Some(rt) = self.runtimes.get_mut(agent).and_then(|r| r.as_mut()) {
            rt.auth_request = Some(rt.client.authenticate(method));
        }
    }

    /// Start agent `agent` again (S21: a new API key): its chats open their
    /// sessions again once it's up.
    pub fn restart(&mut self, agent: usize) {
        if agent >= self.agents.len() {
            return;
        }
        for slot in self.slots_of(agent) {
            self.runtimes[slot] = None;
        }
        for c in self.chats.iter_mut().filter(|c| c.agent == agent) {
            c.turn = None;
            c.session = None;
            c.opening = None;
            c.needs_sign_in = false;
            c.stopped = false;
            c.undo_load();
            c.loading = !c.record.id.is_empty();
            // The old process (and its monitors) is gone; its exit won't
            // be read, its runtime dropped.
            c.drop_monitors();
        }
        self.panel_dirty = true;
    }

    /// The agents that take an API key: id, name, its variable.
    pub fn with_api_keys(&self) -> Vec<(&'static str, String, &'static str)> {
        self.agents
            .iter()
            .filter_map(|a| a.api_key_env.map(|v| (a.id, a.name.clone(), v)))
            .collect()
    }

    /// Test Connection (S21): the agent started (if it isn't), its name,
    /// version and ways to sign in said once it answers.
    pub fn test_connection(&mut self, agent: usize) -> Vec<Effect> {
        let Some(a) = self.agents.get(agent) else {
            return Vec::new();
        };
        if let Err(e) = &a.command {
            return vec![Effect::Notice(format!("{} can't start: {e}", a.name))];
        }
        match self.runtimes[agent].as_ref() {
            Some(rt) if rt.ready => vec![Effect::Notice(self.connected_text(agent))],
            _ => {
                self.testing = Some(agent);
                vec![Effect::Notice(format!("Starting {}…", a.name))]
            }
        }
    }

    /// What Test Connection says of a running agent.
    fn connected_text(&self, agent: usize) -> String {
        let a = &self.agents[agent];
        let methods: Vec<String> = self.runtimes[agent]
            .as_ref()
            .map(|rt| rt.auth_methods.iter().map(|m| m.name.clone()).collect())
            .unwrap_or_default();
        let info = self.infos.get(&agent).cloned().unwrap_or_default();
        format!(
            "{} connected: {} {}{}",
            a.name,
            if info.name.is_empty() {
                a.id
            } else {
                info.name.as_str()
            },
            info.version.unwrap_or_default(),
            if methods.is_empty() {
                String::new()
            } else {
                format!("; signs in with {}", methods.join(", "))
            }
        )
    }

    /// The folder chat `i`'s agent works in: its worktree's, or the
    /// project.
    fn cwd_of(&self, i: usize) -> PathBuf {
        self.chats[i]
            .worktree
            .as_ref()
            .map_or_else(|| self.root_of(i).to_path_buf(), |w| w.cwd.clone())
    }

    /// Chat `i` stops trying to open its session, saying why once, until
    /// its next prompt (D-1798065822): tried again each poll, it would go on for
    /// ever, a line in the log each time. What was asked of it once open
    /// won't be.
    fn stop_chat(&mut self, i: usize, why: String) -> Vec<Effect> {
        let c = &mut self.chats[i];
        c.stopped = true;
        c.opening = None;
        c.undo_load();
        c.log.push(Entry::Note {
            text: why,
            error: true,
        });
        self.panel_dirty = true;
        let Some(ask) = self.chats[i].pending_ask.take() else {
            return Vec::new();
        };
        vec![Effect::Notice(format!(
            "The session couldn't open to write {}",
            ask.what()
        ))]
    }

    /// Chat `i`, if it stopped, tried again on the next poll.
    fn try_again(&mut self, i: usize) {
        if std::mem::take(&mut self.chats[i].stopped)
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }

    /// Whether chat `i`'s folder can be opened; if not (its worktree
    /// deleted, say), it stops. Reads the disk: only as something's about
    /// to be asked of the agent there.
    fn folder_opens(&mut self, i: usize, out: &mut Vec<Effect>) -> bool {
        let dir = self.cwd_of(i);
        let Some(why) = cant_open(&dir) else {
            return true;
        };
        let why = format!(
            "This session's folder {why}:\n{}\nTo go on, put it back and send a message, or start a new session.",
            sessions::shown_path(&dir)
        );
        out.extend(self.stop_chat(i, why));
        false
    }

    /// The project chat `i`'s session is of: its own (an away chat's,
    /// D-1084), else this window's.
    fn root_of(&self, i: usize) -> &Path {
        self.chats[i].home.as_deref().unwrap_or(&self.root)
    }

    /// Agent `agent`'s runtimes: its own, and those for other projects'
    /// sessions (D-1084).
    fn slots_of(&self, agent: usize) -> Vec<usize> {
        let n = self.agents.len();
        std::iter::once(agent)
            .chain(
                self.away
                    .iter()
                    .enumerate()
                    .filter(|(_, (a, _))| *a == agent)
                    .map(|(k, _)| n + k),
            )
            .collect()
    }

    /// Runtime `slot`'s agent.
    fn agent_of(&self, slot: usize) -> usize {
        match slot.checked_sub(self.agents.len()) {
            Some(k) => self.away[k].0,
            None => slot,
        }
    }

    /// The project runtime `slot` was started in, if not this window's.
    fn home_of(&self, slot: usize) -> Option<&Path> {
        let k = slot.checked_sub(self.agents.len())?;
        Some(self.away[k].1.as_path())
    }

    /// The runtime for agent `agent`'s sessions of project `home`: its
    /// own for this project's, else one for that project, added if there
    /// isn't one yet (D-1084).
    fn slot_for(&mut self, agent: usize, home: Option<&Path>) -> usize {
        let Some(home) = home.filter(|h| *h != self.root) else {
            return agent;
        };
        let n = self.agents.len();
        if let Some(k) = self.away.iter().position(|(a, h)| *a == agent && h == home) {
            return n + k;
        }
        self.away.push((agent, home.to_path_buf()));
        self.runtimes.push(None);
        n + self.away.len() - 1
    }

    /// Chat `i`'s record remembered: in this project's file, or an away
    /// chat's in its own project's (by the window that has it open, else
    /// in the file; D-1084).
    fn keep(&mut self, i: usize) {
        let rec = self.chats[i].record.clone();
        if rec.id.is_empty() {
            return;
        }
        match self.chats[i].home.clone() {
            None => {
                match self.records.iter_mut().find(|r| r.id == rec.id) {
                    Some(r) => *r = rec,
                    None => self.records.push(rec),
                }
                self.save();
            }
            Some(home) => {
                // Shown at once in the list (read again after the write).
                if let Some((_, rs)) = self.others.iter_mut().find(|(p, _)| *p == home) {
                    match rs.iter_mut().find(|r| r.id == rec.id) {
                        Some(r) => *r = rec.clone(),
                        None => rs.insert(0, rec.clone()),
                    }
                    self.records_rev = next_rev();
                }
                let _ = self.other_op(&home, sessions::Op::Put(Box::new(rec)));
            }
        }
        self.panel_dirty = true;
    }

    /// Where sessions' worktrees go: the project's state folder, never the
    /// project (else a temporary folder).
    fn worktrees_dir(&self) -> PathBuf {
        self.store.as_ref().and_then(|s| s.parent()).map_or_else(
            || std::env::temp_dir().join("oxide-worktrees"),
            |d| d.join("worktrees"),
        )
    }

    /// Work for a chat off the UI thread; its result comes back in `poll`.
    fn spawn_job(&mut self, f: impl FnOnce() -> Job + Send + 'static) {
        let tx = self
            .jobs
            .get_or_insert_with(std::sync::mpsc::channel)
            .0
            .clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            if tx.send(f()).is_ok()
                && let Some(w) = wake
            {
                w();
            }
        });
    }

    /// A worktree removed, with its branch, unless another remembered
    /// session works in it.
    fn drop_worktree(&mut self, w: SessionWorktree) {
        self.drop_worktrees(vec![w]);
    }

    /// Several, one after another; those another session or chat works in
    /// stay.
    fn drop_worktrees(&mut self, mut all: Vec<SessionWorktree>) {
        all.retain(|w| {
            !self.records.iter().any(|r| sessions::works_in(r, w))
                && !self.chats.iter().any(|c| {
                    c.worktree
                        .as_ref()
                        .is_some_and(|x| x.tree.path == w.tree.path)
                })
        });
        sessions::remove_worktrees(all);
    }

    /// A job's result for its chat.
    fn job_done(&mut self, tree: &mut WidgetTree, job: Job) -> Vec<Effect> {
        let id = match &job {
            Job::Worktree { chat, .. } | Job::Renamed { chat, .. } | Job::Changes { chat, .. } => {
                *chat
            }
            Job::Others {
                saves,
                others,
                projects,
            } => {
                self.others_busy = false;
                self.others_seen = Some(*saves);
                if *others != self.others {
                    self.others = others.clone();
                    self.records_rev = next_rev();
                    self.panel_dirty = true;
                }
                if *projects != self.recent_projects {
                    self.recent_projects = projects.clone();
                    self.records_rev = next_rev();
                }
                // Away chats (D-1084) take a title given in their own
                // project's window, and their branches are asked again.
                let mut homes = Vec::new();
                for c in self.chats.iter_mut() {
                    let Some(home) = &c.home else { continue };
                    if let Some(r) = self
                        .others
                        .iter()
                        .find(|(p, _)| p == home)
                        .and_then(|(_, rs)| rs.iter().find(|r| r.id == c.record.id))
                    {
                        c.record.title = r.title.clone();
                    }
                    if !homes.contains(home) {
                        homes.push(home.clone());
                    }
                }
                for home in homes {
                    self.ask_branch(home);
                }
                return Vec::new();
            }
            Job::Branch { home, branch } => {
                self.home_branches.insert(home.clone(), branch.clone());
                return Vec::new();
            }
        };
        let Some(i) = self.chats.iter().position(|c| c.container == id) else {
            // Its tab closed meanwhile: a worktree made for it goes.
            match job {
                Job::Worktree { made: Ok(w), .. } => self.drop_worktree(w),
                Job::Renamed { was, now, .. } => {
                    self.drop_worktree(now.map_or(was, |(w, _)| w));
                }
                _ => {}
            }
            return Vec::new();
        };
        let c = &mut self.chats[i];
        match job {
            Job::Worktree { made, .. } => {
                c.preparing = false;
                match made {
                    Ok(w) => {
                        // Its phone shows no header to name the branch.
                        if c.needs_worktree {
                            c.log.push(Entry::Note {
                                text: format!("Working in a worktree on {}", w.tree.branch),
                                error: false,
                            });
                        }
                        c.record.worktree = Some(w.clone());
                        c.worktree = Some(w);
                        // A session there instead of the project's (whose
                        // id is forgotten: it's not this one's).
                        c.record.id.clear();
                        c.session = None;
                        c.opening = None;
                        c.stopped = false;
                        c.loading = false;
                        c.git_asked = u64::MAX;
                        c.shown_branch = None;
                    }
                    Err(e) => {
                        if let Some(p) = tree.get_mut::<PopUpButton>(c.place) {
                            p.set_selected(0);
                        }
                        let why = format!("Can't make a worktree: {e}");
                        // What its phone is told (`remote_start`).
                        if c.needs_worktree {
                            c.log.push(Entry::Note {
                                text: why.clone(),
                                error: true,
                            });
                        }
                        return vec![Effect::Notice(why)];
                    }
                }
            }
            Job::Renamed { was, now, .. } => {
                c.preparing = false;
                c.renaming = false;
                let (w, stayed) = match now {
                    Ok(done) => done,
                    Err(e) => {
                        return vec![Effect::Notice(format!("Can't rename the worktree: {e}"))];
                    }
                };
                // Moved: a session in the new folder instead, set up as
                // this one was.
                if w.cwd != was.cwd {
                    if c.preset.is_none() {
                        c.preset = Some(c.setup(String::new(), String::new()));
                    }
                    c.record.id.clear();
                    c.session = None;
                    c.opening = None;
                    c.stopped = false;
                }
                c.record.worktree = Some(w.clone());
                c.worktree = Some(w);
                c.git_asked = u64::MAX;
                c.shown_branch = None;
                if let Some(e) = stayed {
                    return vec![Effect::Notice(format!(
                        "Renamed the worktree's branch, but its folder stays: {e}"
                    ))];
                }
            }
            Job::Changes { changes, .. } => {
                c.git_busy = false;
                let git = changes.ok();
                if git != c.git {
                    c.git = git;
                    c.git_rev += 1;
                }
            }
            Job::Others { .. } | Job::Branch { .. } => {}
        }
        Vec::new()
    }

    /// Project `home`'s branch asked for, off the UI thread (an away
    /// chat's header, D-1084).
    fn ask_branch(&mut self, home: PathBuf) {
        self.spawn_job(move || Job::Branch {
            branch: crate::git::find(&home).map(|r| {
                r.branches()
                    .and_then(|b| b.list().ok()?.current)
                    .unwrap_or_else(|| "detached".into())
            }),
            home,
        });
    }

    /// The project's Git branch, for the chats' headers.
    pub fn set_branch(&mut self, branch: Option<String>) {
        self.branch = branch;
    }

    /// Each chat's tab, whether its agent is working (its spinner), and
    /// whether it waits for you (a dot instead, D-474).
    pub fn tab_states(&mut self) -> Vec<(WidgetId, bool, bool)> {
        (0..self.chats.len())
            .map(|i| {
                let state = self.chats[i].state();
                (
                    self.chats[i].container,
                    matches!(state, ChatState::Starting | ChatState::Working),
                    state == ChatState::NeedsInput,
                )
            })
            .collect()
    }

    /// Send what's in the prompt `composer`, as ↑ does (all that was
    /// spoken is typed).
    pub fn send_prompt(&mut self, composer: WidgetId) {
        self.speaking = None;
        if let Some(c) = self.chats.iter().find(|c| c.composer == composer) {
            c.clicks.borrow_mut().push(ChatClick::Send);
        }
    }

    /// While chat `i`'s prompt is spoken into (D-1798490788): a waveform in
    /// the pickers' place, and the microphone on, to stop.
    fn sync_voice(&mut self, tree: &mut WidgetTree, i: usize) {
        let c = &mut self.chats[i];
        let speaking = self.speaking.as_ref().filter(|s| s.target == c.composer);
        if speaking.is_some() != c.waveform.is_some() {
            if let Some(w) = c.waveform.take() {
                tree.remove(w);
            }
            if let Some(s) = speaking {
                let w = tree.add(Waveform::new(
                    s.levels.clone(),
                    crate::voice::MOMENT,
                    s.began,
                ));
                tree.insert_at(c.inner, 0, w);
                c.waveform = Some(w);
            }
            let on = speaking.is_some();
            let (modes, _, models, _) = &c.shown;
            for (w, hidden) in [
                (c.mode, on || modes.is_empty()),
                (c.model, on || models.is_empty()),
                (c.spacer, on),
                (c.status, on),
            ] {
                tree.set_hidden(w, hidden);
            }
            if let Some(b) = tree.get_mut::<IconBar>(c.add) {
                b.set_on(1, on);
                let name = if on { "Stop Listening" } else { "Voice Input" };
                b.set_icon(
                    1,
                    oxide_ui::icons::microphone().clone(),
                    &oxide_ui::i18n::tr(name),
                );
            }
            let f = tree.frame(c.composer_box);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        if let (Some(s), Some(w)) = (speaking, c.waveform)
            && !s.listening
            && tree
                .get_mut_quiet::<Waveform>(w)
                .is_some_and(|w| w.is_live())
            && let Some(w) = tree.get_mut::<Waveform>(w)
        {
            w.finish();
        }
    }

    /// Text added to a chat's prompt (a reference's Add to Message).
    /// Chat `chat`'s composer: a key for it that outlives its index.
    pub fn composer_of(&self, chat: usize) -> Option<WidgetId> {
        self.chats.get(chat).map(|c| c.composer)
    }

    /// The chat whose composer `composer` is, if it's still open.
    pub fn chat_of_composer(&self, composer: WidgetId) -> Option<usize> {
        self.chats.iter().position(|c| c.composer == composer)
    }

    pub fn insert_text(&mut self, tree: &mut WidgetTree, chat: usize, text: &str) {
        let Some(c) = self.chats.get(chat) else {
            return;
        };
        let composer = c.composer;
        let now = tree
            .get_mut_quiet::<EditorView>(composer)
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        let joined = if now.trim().is_empty() {
            format!("{text} ")
        } else {
            format!("{} {text} ", now.trim_end())
        };
        set_composer(tree, composer, &joined);
        tree.set_focus(Some(composer));
    }

    /// A message's action, from its menu (D-265).
    pub fn message_action(&mut self, chat: usize, entry: usize, act: MessageAct) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks.borrow_mut().push(ChatClick::Message(entry, act));
        }
    }

    /// A prompt sent in a chat, queued if the agent's busy (the context
    /// meter's `/compact`).
    pub fn send_text(&mut self, chat: usize, text: &str) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks
                .borrow_mut()
                .push(ChatClick::SendText(text.to_string()));
        }
    }

    /// One file's edits shown as a diff (the Changes sidebar's menu).
    pub fn review_file(&mut self, chat: usize, path: PathBuf) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks.borrow_mut().push(ChatClick::ReviewPath(path));
        }
    }

    /// One file's edits undone (the Changes sidebar's Rollback).
    pub fn undo_file(&mut self, chat: usize, path: PathBuf) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks.borrow_mut().push(ChatClick::UndoFile(path));
        }
    }

    /// A chat's changes reviewed or undone (its ▾ menu's rows).
    pub fn changes_action(&mut self, chat: usize, undo: bool) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks.borrow_mut().push(if undo {
                ChatClick::UndoAll
            } else {
                ChatClick::ReviewAll
            });
        }
    }

    /// New Session's agent: the last session's, if it's on and can start,
    /// else the first that can.
    fn default_agent(&self) -> Option<usize> {
        let last = self.sorted_records().first().and_then(|r| {
            (0..self.agents.len()).find(|&i| {
                self.agents[i].id == r.agent && self.enabled[i] && self.agents[i].command.is_ok()
            })
        });
        last.or_else(|| self.first_ready())
    }

    /// The first agent that's on and can start.
    fn first_ready(&self) -> Option<usize> {
        (0..self.agents.len()).find(|&i| self.enabled[i] && self.agents[i].command.is_ok())
    }

    /// Whether any agent is on (the window shows only then).
    pub fn has_agents(&self) -> bool {
        self.enabled.iter().any(|&e| e)
    }

    /// The agents contributed (for their settings).
    pub fn contributions(&self) -> &[AgentContribution] {
        &self.agents
    }

    /// Answer a call of the IDE's tools (D-368) with its result.
    pub fn answer_tool(&self, call: &crate::agent_tools::ToolCall, result: Value) {
        if let crate::agent_tools::Caller::Agent(a) = call.from
            && let Some(c) = self.client(a)
        {
            c.respond_mcp(&call.id, Ok(result));
        }
    }

    /// Shows pictures and videos in session `id`'s chat as its agent's
    /// (D-1797660549): `paths` absolute or in the session's project, each a
    /// picture or video file. What it said, or why none were shown.
    pub fn show_media(&mut self, id: &str, paths: &[String]) -> Result<String, String> {
        let i = self
            .chats
            .iter()
            .position(|c| !c.record.id.is_empty() && c.record.id == id)
            .ok_or("The session isn't open in OxIDE's chat, so there's nowhere to show it.")?;
        if paths.is_empty() {
            return Err("Say which files to show (`paths`).".into());
        }
        if paths.len() > MAX_SHOWN {
            return Err(format!("Show at most {MAX_SHOWN} files at a time."));
        }
        let home = self.chats[i]
            .home
            .clone()
            .unwrap_or_else(|| self.root.clone());
        let mut shown = Vec::with_capacity(paths.len());
        for p in paths {
            let path = home.join(p.trim());
            if !path.is_file() {
                return Err(format!("{p}: no such file."));
            }
            if media::kind(&path).is_none() {
                return Err(format!(
                    "{p}: not a picture or video (PNG, JPEG, GIF, WebP, HEIC, TIFF, SVG, MP4, MOV, WebM…)."
                ));
            }
            shown.push(path);
        }
        let names: Vec<String> = shown
            .iter()
            .map(|p| {
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            })
            .collect();
        self.shown_again(&shown);
        self.chats[i].log.show_media(shown);
        self.panel_dirty = true;
        Ok(format!(
            "Shown to the user in the chat (and on their phone): {}.",
            names.join(", ")
        ))
    }

    /// Which agents are on (`on(id)`, from Settings, D-261).
    /// Whether agents are asked to put decisions to you as questions: for
    /// sessions started from now on (D-322).
    pub fn set_ask_questions(&mut self, on: bool) {
        self.ask_questions = on;
        for rt in self.runtimes.iter().flatten() {
            rt.client
                .set_instructions(on.then(|| ASK_QUESTIONS.to_string()));
        }
    }

    pub fn set_enabled(&mut self, on: impl Fn(&str) -> bool) {
        for i in 0..self.agents.len() {
            let e = on(self.agents[i].id);
            if e != self.enabled[i] {
                self.enabled[i] = e;
                self.panel_dirty = true;
            }
        }
    }

    /// An agent's name and command anew (the custom agent's, from
    /// Settings); its process, if running, ends (the next prompt starts it
    /// again).
    pub fn set_command(&mut self, id: &str, name: &str, command: Result<AgentCommand, String>) {
        let Some(i) = self.agents.iter().position(|a| a.id == id) else {
            return;
        };
        let a = &mut self.agents[i];
        if a.name == name && a.command == command {
            return;
        }
        a.name = name.to_string();
        a.command = command;
        for slot in self.slots_of(i) {
            if let Some(rt) = self.runtimes[slot].take() {
                rt.client.shutdown();
            }
        }
        for c in self.chats.iter_mut().filter(|c| c.agent == i) {
            c.session = None;
            c.opening = None;
            c.turn = None;
            c.stopped = false;
            c.undo_load();
            c.loading = !c.record.id.is_empty();
        }
        self.panel_dirty = true;
    }

    /// Attach something to the chat last used (else a new one): Add to
    /// Agent Chat (D-261).
    pub fn add_to_chat(&mut self, tree: &mut WidgetTree, a: Attachment) -> Vec<Effect> {
        let at = self
            .last_chat
            .and_then(|w| self.chats.iter().position(|c| c.container == w))
            .or_else(|| self.last_with_tab());
        let (i, out) = match at {
            Some(i) => (i, vec![self.show_effect(i)]),
            None => {
                let out = self.new_session(tree, None);
                match self.last_with_tab() {
                    Some(i) => (i, out),
                    None => return out,
                }
            }
        };
        self.attach(i, a);
        tree.set_focus(Some(self.chats[i].composer));
        out
    }

    /// Attach `all` to the last chat (a new one if there's none) and put
    /// `prompt` in its message, focused: a task handed to an agent
    /// (Resolve with an agent, in the Conflicts dialog).
    pub fn ask_in_chat(
        &mut self,
        tree: &mut WidgetTree,
        all: Vec<Attachment>,
        prompt: &str,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        let mut all = all.into_iter();
        let Some(first) = all.next() else {
            return out;
        };
        out.extend(self.add_to_chat(tree, first));
        let Some(i) = self
            .last_chat
            .and_then(|w| self.chats.iter().position(|c| c.container == w))
            .or_else(|| self.last_with_tab())
        else {
            return out;
        };
        for a in all {
            self.attach(i, a);
        }
        self.insert_text(tree, i, prompt);
        out
    }

    /// Attach several to chat `i` and show it, its prompt focused (review
    /// notes, D-697).
    pub fn attach_and_show(
        &mut self,
        tree: &mut WidgetTree,
        i: usize,
        all: Vec<Attachment>,
    ) -> Vec<Effect> {
        if i >= self.chats.len() {
            return Vec::new();
        }
        for a in all {
            self.attach(i, a);
        }
        let out = vec![self.show_effect(i)];
        tree.set_focus(Some(self.chats[i].composer));
        out
    }

    /// The chat whose changes include `path`, the latest first (a review
    /// of an agent's changes, D-697).
    pub fn chat_for_change(&self, path: &Path) -> Option<usize> {
        self.chats
            .iter()
            .rposition(|c| c.changes.iter().any(|x| x.path == path))
            .or_else(|| {
                self.last_chat
                    .and_then(|w| self.chats.iter().position(|c| c.container == w))
            })
    }

    /// Chat `i`'s agent's skills (D-696), given the user's home.
    pub fn skills_of(&self, i: usize, home: &Path) -> Vec<Skill> {
        let Some(c) = self.chats.get(i) else {
            return Vec::new();
        };
        let root = self.cwd_of(i);
        self.agents[c.agent]
            .skills
            .map(|f| f(home, &root))
            .unwrap_or_default()
    }

    /// Chat `i`'s agent's name.
    pub fn agent_name_of(&self, i: usize) -> Option<String> {
        self.chats.get(i).map(|c| self.agents[c.agent].name.clone())
    }

    /// Attach to chat `i`'s next prompt (once).
    pub fn attach(&mut self, i: usize, a: Attachment) {
        if let Some(c) = self.chats.get_mut(i)
            && !c.attachments.contains(&a)
        {
            c.attachments.push(a);
        }
    }

    /// A file dropped on the window (from the Finder, D-277): attached to
    /// the next prompt of the chat it's dropped on, if it's on one shown
    /// (where it dropped unknown: the last chat used, if shown). Images
    /// and videos go as links to the file, as any file does.
    pub fn drop_file(&mut self, tree: &WidgetTree, path: PathBuf, pos: Option<(f32, f32)>) -> bool {
        // In the window (not a tab set aside), nothing over it hidden.
        let shown = |w: WidgetId| {
            let mut x = w;
            loop {
                if !tree.contains(x) || tree.is_hidden(x) {
                    return false;
                }
                match tree.parent(x) {
                    Some(p) => x = p,
                    None => return tree.root() == Some(x),
                }
            }
        };
        let target = match pos {
            Some((x, y)) => self.chats.iter().position(|c| {
                let f = tree.frame(c.container);
                x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h && shown(c.container)
            }),
            None => self
                .last_chat
                .and_then(|w| self.chats.iter().position(|c| c.container == w))
                .filter(|&i| shown(self.chats[i].container)),
        };
        let Some(i) = target else { return false };
        self.attach(i, Attachment::File(path));
        true
    }

    /// A session renamed (its menu's Rename…).
    pub fn rename(&mut self, id: &str, title: &str) {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        if let Some(r) = self.records.iter_mut().find(|r| r.id == id) {
            r.title = title.to_string();
        }
        for c in self.chats.iter_mut().filter(|c| c.record.id == id) {
            c.record.title = title.to_string();
        }
        self.save();
        self.panel_dirty = true;
    }

    /// Sessions deleted (Delete, in their menu or ⌫): forgotten, deleted
    /// from their agents too if they can, and their tabs closed. Saved
    /// once, however many.
    pub fn delete(&mut self, ids: &[String]) -> Vec<Effect> {
        let (gone, kept) = std::mem::take(&mut self.records)
            .into_iter()
            .partition(|r| ids.contains(&r.id));
        self.records = kept;
        let gone: Vec<Record> = gone;
        if gone.is_empty() {
            return Vec::new();
        }
        self.save();
        self.panel_dirty = true;
        let is_gone = |id: &str| gone.iter().any(|r| r.id == id);
        // Their worktrees and branches go with them (D-267).
        for c in self.chats.iter_mut().filter(|c| is_gone(&c.record.id)) {
            c.worktree = None;
        }
        self.drop_worktrees(gone.iter().filter_map(|r| r.worktree.clone()).collect());
        for r in &gone {
            let agent = self.agents.iter().position(|a| a.id == r.agent);
            if let Some(rt) = agent.and_then(|a| self.runtimes[a].as_ref())
                && rt.ready
                && rt.delete_session
            {
                rt.client.delete_session(&r.id);
            }
        }
        self.chats
            .iter()
            .filter(|c| is_gone(&c.record.id))
            .map(|c| Effect::CloseTab(c.container))
            .collect()
    }

    /// The sessions chosen in the list deleted, whichever projects they're
    /// of: each project's together.
    pub fn delete_sessions(&mut self, sessions: &[SessionRef]) -> Vec<Effect> {
        let mut by_project: Vec<(Option<&Path>, Vec<String>)> = Vec::new();
        for s in sessions {
            let project = s.project.as_deref();
            match by_project.iter_mut().find(|(p, _)| *p == project) {
                Some((_, ids)) => ids.push(s.id.clone()),
                None => by_project.push((project, vec![s.id.clone()])),
            }
        }
        let mut out = Vec::new();
        for (project, ids) in by_project {
            out.extend(match project {
                Some(root) => self.other_op(root, sessions::Op::Delete { ids }),
                None => self.delete(&ids),
            });
        }
        out
    }

    /// How many worktrees go with these sessions: those no session left
    /// works in.
    pub fn worktrees_of(&self, sessions: &[SessionRef]) -> usize {
        let records = |project: Option<&Path>| -> &[Record] {
            match project {
                None => &self.records,
                Some(root) => self
                    .others
                    .iter()
                    .find(|(p, _)| p == root)
                    .map_or(&[], |(_, r)| r),
            }
        };
        let mut paths: Vec<&Path> = Vec::new();
        for s in sessions {
            let project = s.project.as_deref();
            let all = records(project);
            let Some(w) = all
                .iter()
                .find(|r| r.id == s.id)
                .and_then(|r| r.worktree.as_ref())
            else {
                continue;
            };
            let stays = all.iter().any(|r| {
                sessions::works_in(r, w)
                    && !sessions
                        .iter()
                        .any(|s| s.project.as_deref() == project && s.id == r.id)
            });
            if !stays && !paths.contains(&w.tree.path.as_path()) {
                paths.push(&w.tree.path);
            }
        }
        paths.len()
    }

    /// The sessions among the list's selected rows, in its order (its
    /// projects', files' and subagents' rows left out).
    fn selected_sessions(&self, tree: &mut WidgetTree) -> Vec<SessionRef> {
        let list = self.panel.borrow().map(|p| p.1);
        let nodes = list
            .and_then(|l| tree.get_mut_quiet::<TreeView>(l))
            .map(|v| v.selected_rows())
            .unwrap_or_default();
        nodes
            .into_iter()
            .filter_map(|n| self.session_ref(self.panel_rows.get(n as usize)?))
            .collect()
    }

    /// The session a row of the list is, if it's one.
    fn session_ref(&self, row: &PanelRow) -> Option<SessionRef> {
        let (project, id, records) = match row {
            PanelRow::Session(id) => (None, id, &self.records),
            PanelRow::Other { root, id } => {
                let (_, records) = self.others.iter().find(|(p, _)| p == root)?;
                (Some(root.clone()), id, records)
            }
            _ => return None,
        };
        let r = records.iter().find(|r| r.id == *id)?;
        Some(SessionRef {
            project,
            id: r.id.clone(),
            title: r.title.clone(),
        })
    }

    /// Another project's session renamed (D-1077): by the window that
    /// owns its project if one's open in this process, else in its file.
    pub fn rename_in(&mut self, root: &Path, id: &str, title: &str) -> Vec<Effect> {
        self.other_op(
            root,
            sessions::Op::Rename {
                id: id.to_string(),
                title: title.to_string(),
            },
        )
    }

    fn other_op(&mut self, root: &Path, op: sessions::Op) -> Vec<Effect> {
        if root == self.root {
            return self.apply_op(op);
        }
        // An away chat of that session here (D-1084) follows.
        let mut out = Vec::new();
        match &op {
            sessions::Op::Rename { id, title } if !title.trim().is_empty() => {
                for c in self
                    .chats
                    .iter_mut()
                    .filter(|c| c.home.as_deref() == Some(root) && c.record.id == *id)
                {
                    c.record.title = title.trim().to_string();
                }
            }
            sessions::Op::Delete { ids } => {
                for c in self
                    .chats
                    .iter()
                    .filter(|c| c.home.as_deref() == Some(root) && ids.contains(&c.record.id))
                {
                    out.push(Effect::CloseTab(c.container));
                }
            }
            _ => {}
        }
        self.panel_dirty = true;
        out.extend(self.send_op(root, op));
        out
    }

    /// `op` done to `root`'s sessions: by the window that has them, else
    /// to their file.
    fn send_op(&mut self, root: &Path, op: sessions::Op) -> Vec<Effect> {
        if sessions::send_op(root, op.clone()) {
            return Vec::new();
        }
        let result = sessions::store_of(root)
            .ok_or_else(|| "no state folder".to_string())
            .and_then(|store| sessions::apply_to_file(&store, &op));
        match result {
            Ok(()) => Vec::new(),
            Err(e) => vec![Effect::Notice(format!("Can't change the session: {e}"))],
        }
    }

    fn save(&mut self) {
        self.records_rev = next_rev();
        if let Some(p) = &self.store {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(
                p,
                serde_json::to_string_pretty(&records_to_json(&self.records)).unwrap_or_default(),
            );
            // Other windows list these (D-1077); this one needn't read
            // the others again for its own save.
            let before = sessions::saves();
            sessions::saved();
            if self.others_seen == Some(before) {
                self.others_seen = Some(sessions::saves());
            }
        }
    }

    /// `op`, asked of this project's sessions by another window (or by
    /// this one).
    fn apply_op(&mut self, op: sessions::Op) -> Vec<Effect> {
        match op {
            sessions::Op::Rename { id, title } => {
                self.rename(&id, &title);
                Vec::new()
            }
            sessions::Op::Delete { ids } => self.delete(&ids),
            // An away chat's record, from the window that has it open
            // (D-1084).
            sessions::Op::Put(rec) => {
                let rec = *rec;
                match self.records.iter_mut().find(|r| r.id == rec.id) {
                    Some(r) => *r = rec,
                    None => self.records.push(rec),
                }
                self.save();
                self.panel_dirty = true;
                Vec::new()
            }
            // Another window asked for a session open here: shown, the
            // window brought forward.
            sessions::Op::Show { id } => match self.chats.iter().position(|c| c.record.id == id) {
                Some(i) => vec![self.show_effect(i), Effect::FocusWindow],
                None => Vec::new(),
            },
        }
    }

    /// The Agent Sessions tool window (right), as Air's: New Session (the
    /// default agent's; ▾ for another), the project with its sessions,
    /// newest first, and Settings at the bottom.
    pub fn tool_window(&self) -> ToolWindow {
        let (panel, clicks, new_button) = (
            self.panel.clone(),
            self.panel_clicks.clone(),
            self.new_button.clone(),
        );
        ToolWindow {
            controls: crate::Controls::default(),
            id: "agents".into(),
            title: "Agent Sessions".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::tool_window_agents().clone()),
            stripe_label: "AI".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let column = tree.add(Panel::new(fill(FlexDirection::Column)));
                let pad = LengthPercentage::length(8.0);
                let top = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad,
                            right: pad,
                            top: LengthPercentage::length(4.0),
                            bottom: pad,
                        },
                        ..row_style(6.0)
                    }),
                );
                // A glass split button: New Session, then ▾ (D-392, D-421).
                let (c, m) = (clicks.clone(), clicks.clone());
                let button = tree.add_child(
                    top,
                    oxide_ui::kit::widgets::Button::new("New Session")
                        .icon(oxide_ui::icons::tool_window_agents().clone())
                        .size(oxide_ui::kit::widgets::ButtonSize::Compact)
                        .not_focusable()
                        .menu_titled("Choose the agent")
                        .on_click(move |_| c.borrow_mut().push(PanelClick::New(usize::MAX)))
                        .menu(move |_| m.borrow_mut().push(PanelClick::AgentMenu)),
                );
                *new_button.borrow_mut() = Some(button);
                let c = clicks.clone();
                let mut list = TreeView::new(FileTree {
                    root: Default::default(),
                    nodes: vec![root_node(Vec::new())],
                    mounts: Vec::new(),
                })
                .on_open_node(move |_, n| {
                    if n > 0 {
                        c.borrow_mut().push(PanelClick::Open(n as usize));
                    }
                })
                // A session with subagents opens on a double-click too.
                .double_click_opens()
                // Several sessions, to delete together.
                .multi_select();
                let d = clicks.clone();
                list = list.on_delete(move |_| d.borrow_mut().push(PanelClick::Delete));
                let m = clicks.clone();
                list = list.on_menu(move |_, _, at| m.borrow_mut().push(PanelClick::Menu(at)));
                list.set_inset_top(3.0);
                // A hairline under New Session once the rows are scrolled
                // (D-1092), as the Project view's under its header.
                list.set_top_hairline(true);
                let list = tree.add_child(column, list);
                let bottom = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(6.0),
                            right: pad,
                            top: LengthPercentage::length(4.0),
                            bottom: LengthPercentage::length(6.0),
                        },
                        ..row_style(0.0)
                    }),
                );
                let c = clicks.clone();
                tree.add_child(
                    bottom,
                    FlatButton::new(
                        Some(oxide_ui::icons::general_settings().clone()),
                        vec![("Settings".into(), theme::UI_TEXT.into())],
                        move || c.borrow_mut().push(PanelClick::Configure),
                    ),
                );
                *panel.borrow_mut() = Some((top, list));
                column
            }),
        }
    }

    /// Start a session with `agent` (the first that can start, if `None`).
    pub fn new_session(&mut self, tree: &mut WidgetTree, agent: Option<usize>) -> Vec<Effect> {
        self.new_session_in(tree, None, agent)
    }

    /// Start a session with `agent` in project `root` (D-1116): this
    /// window's (`None`, or its own folder), or another, whose session
    /// works there with its agent's own process for that project and is
    /// kept with that project's sessions, as one opened from its list
    /// (D-1084).
    pub fn new_session_in(
        &mut self,
        tree: &mut WidgetTree,
        root: Option<&Path>,
        agent: Option<usize>,
    ) -> Vec<Effect> {
        self.open_new_session(tree, root, agent, false)
    }

    /// A new session's chat opened, its tab shown and its prompt focused,
    /// or (`behind`) its tab added behind the one shown, nothing moved.
    pub(crate) fn open_new_session(
        &mut self,
        tree: &mut WidgetTree,
        root: Option<&Path>,
        agent: Option<usize>,
        behind: bool,
    ) -> Vec<Effect> {
        let root = root.filter(|r| *r != self.root);
        let Some(agent) = agent.or_else(|| self.default_agent()) else {
            let on = (0..self.agents.len()).find(|&i| self.enabled[i]);
            return vec![Effect::Notice(match on.map(|i| &self.agents[i]) {
                Some(a) => format!(
                    "{} can't start: {}",
                    a.name,
                    a.command.as_ref().err().map_or("", |e| e.as_str())
                ),
                None => "No coding agent is on (Settings ▸ Tools ▸ AI Agents)".into(),
            })];
        };
        let record = Record {
            id: String::new(),
            agent: self.agents[agent].id.to_string(),
            title: "New Session".into(),
            created: now(),
            updated: now(),
            worktree: None,
            terminal: false,
            ..Default::default()
        };
        let slot = self.slot_for(agent, root);
        let i = self.open_chat(tree, slot, record, false);
        if let Some(root) = root {
            if !self.home_branches.contains_key(root) {
                self.ask_branch(root.to_path_buf());
            }
            self.panel_dirty = true;
        }
        if behind {
            return vec![self.add_effect(i)];
        }
        // Its prompt focused, to type in at once.
        tree.set_focus(Some(self.chats[i].composer));
        vec![self.show_effect(i)]
    }

    /// Chat `chat`'s tab, behind the one shown.
    fn add_effect(&mut self, chat: usize) -> Effect {
        let title = self.tab_title(chat);
        let c = &mut self.chats[chat];
        c.tab_title = title.clone();
        c.no_tab = None;
        Effect::AddTab {
            container: c.container,
            title,
            icon: self.agents[c.agent].icon.clone(),
        }
    }

    fn show_effect(&mut self, chat: usize) -> Effect {
        let title = self.tab_title(chat);
        let c = &mut self.chats[chat];
        c.tab_title = title.clone();
        c.no_tab = None;
        self.last_chat = Some(c.container);
        let icon = self.agents[c.agent].icon.clone();
        Effect::ShowTab {
            container: c.container,
            title,
            icon,
        }
    }

    /// A chat's tab: its session's title, as Air's (its icon the agent's).
    fn tab_title(&self, chat: usize) -> String {
        self.chats[chat].record.title.clone()
    }

    /// Open a chat's tab (`load`: a remembered session, replayed).
    fn open_chat(
        &mut self,
        tree: &mut WidgetTree,
        slot: usize,
        record: Record,
        load: bool,
    ) -> usize {
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let worktree = record.worktree.clone();
        let agent = self.agent_of(slot);
        let home = self.home_of(slot).map(Path::to_path_buf);
        let root = home.clone().unwrap_or_else(|| self.root.clone());
        let project = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let w = chat_widgets(tree, &clicks, &project, &self.agents[agent]);
        let mut chat = Chat {
            record,
            agent,
            slot,
            home,
            session: None,
            opening: None,
            needs_sign_in: false,
            turn: None,
            resumed: false,
            queued: Vec::new(),
            attachments: Vec::new(),
            commands: Vec::new(),
            changes: Vec::new(),
            changes_text: String::new(),
            usage: None,
            queue_box: w.queue_box,
            chips: w.chips,
            hint_popup: None,
            hint_names: Rc::default(),
            hint_dismissed: None,
            mention_popup: None,
            mention_paths: Rc::default(),
            shown_mentions: Vec::new(),
            mention_dismissed: None,
            meters: w.meters,
            shown_meters: Vec::new(),
            cost: None,
            pills: w.pills,
            pill_row: w.pill_row,
            jump: w.jump,
            assets: Vec::new(),
            assets_seen: 0,
            monitors: Vec::new(),
            monitors_dirty: false,
            monitors_wake: None,
            pane: w.pane,
            pane_hidden: false,
            last_turn: false,
            shown_pane: 0,
            add: w.add,
            header: w.header,
            divider: w.divider,
            branch_label: w.branch_label,
            review: w.review,
            changes_menu: w.changes_menu,
            scroll: w.scroll,
            log_area: w.log_area,
            skeleton: w.skeleton,
            asks: Vec::new(),
            unanswered: (u64::MAX, false),
            card: None,
            plans: Vec::new(),
            plan_card: None,
            question_slot: w.question_slot,
            spaces: w.spaces,
            context_row: w.context_row,
            dock: w.dock,
            composer_box: w.composer_box,
            field: w.field,
            field_rows: 2,
            inner: w.inner,
            spacer: w.spacer,
            waveform: None,
            below_branch: w.below_branch,
            stop: w.stop,
            shown_layout: None,
            shown_branch: None,
            shown_extra: Default::default(),
            loading: load,
            stopped: false,
            before_load: None,
            no_tab: None,
            container: w.container,
            doc: w.doc,
            composer: w.composer,
            send: w.send,
            mode: w.mode,
            model: w.model,
            status: w.status,
            log: Log::for_agent(&self.agents[agent].name),
            worktree,
            preparing: false,
            renaming: false,
            needs_worktree: false,
            place: w.place,
            rename_place: w.rename_place,
            git: None,
            git_rev: 0,
            git_asked: u64::MAX,
            git_busy: false,
            git_rows: Vec::new(),
            modes: None,
            config: Vec::new(),
            preset: None,
            clicks,
            shown: Default::default(),
            tab_title: String::new(),
            subs: (u64::MAX, Vec::new()),
            touched_key: 0,
            touched_paths: Default::default(),
            dropped: Default::default(),
            pending_ask: None,
        };
        if let Err(e) = &self.agents[agent].command {
            let e = format!("{} can't start: {e}", self.agents[agent].name);
            chat.log.push(Entry::Note {
                text: e,
                error: true,
            });
        }
        self.chats.push(chat);
        self.chats.len() - 1
    }

    /// Each frame: start agents and sessions as needed, take their events,
    /// clicks and typing, and keep the panel and the chats current.
    pub fn poll(
        &mut self,
        tree: &mut WidgetTree,
        wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        if wake.is_some() {
            self.wake = wake.clone();
        }
        // Thumbnails decoded for messages' pictures and videos (D-1137).
        media::arrived(tree, self.wake.as_ref());
        gallery::snapshot(tree);
        // References' titles that came in.
        if let Some(rx) = &self.title_answers {
            for (url, t) in rx.try_iter() {
                self.titles.insert(url, t);
            }
        }
        // Work done off the UI thread (D-267).
        let done: Vec<Job> = self
            .jobs
            .as_ref()
            .map(|(_, rx)| rx.try_iter().collect())
            .unwrap_or_default();
        for job in done {
            out.extend(self.job_done(tree, job));
        }
        // Chats whose tab was closed.
        self.chats.retain(|c| tree.contains(c.container));
        // This window owns its project's sessions (D-1077): what other
        // windows asked of them.
        if self.store.is_some() {
            if self.alive.is_none()
                && let Some(w) = &self.wake
            {
                let alive = std::sync::Arc::new(());
                sessions::register(&self.root, &alive, w.clone());
                self.alive = Some(alive);
            }
            for op in sessions::take_ops(&self.root) {
                out.extend(self.apply_op(op));
            }
            // Other projects' sessions, read again whenever a window saved
            // its own (while the list is shown, here or on phones).
            if (self.panel.borrow().is_some() || self.for_phones)
                && !self.others_busy
                && self.others_seen != Some(sessions::saves())
            {
                self.others_busy = true;
                let (root, saves) = (self.root.clone(), sessions::saves());
                self.spawn_job(move || {
                    let recent = crate::state::recent();
                    let trusted = crate::trust::load();
                    Job::Others {
                        saves,
                        others: sessions::read_others(&root, &recent),
                        projects: sessions::read_recent_projects(&root, &recent, |p| {
                            trusted.trusts(p)
                        }),
                    }
                });
            }
        }
        // The panel's clicks.
        let clicks: Vec<PanelClick> = self.panel_clicks.borrow_mut().drain(..).collect();
        for c in clicks {
            match c {
                PanelClick::New(a) => {
                    let a = Some(a).filter(|&a| a < self.agents.len());
                    out.extend(self.new_session(tree, a));
                }
                PanelClick::Open(n) => match self.panel_rows.get(n).cloned() {
                    Some(PanelRow::Session(id)) => {
                        if let Some(r) = self.sorted_records().iter().position(|r| r.id == id) {
                            out.extend(self.open_record(tree, r));
                        }
                    }
                    Some(PanelRow::Subagent { chat, launch }) => {
                        out.extend(self.open_subagent(tree, chat, &launch));
                    }
                    // Another project's: here (D-1084; its menu opens it
                    // in its own window).
                    Some(PanelRow::Other { root, id }) => {
                        out.extend(self.open_away(tree, &root, &id));
                    }
                    // Its edits as a diff while the session's open here
                    // (its tab shown), else the file.
                    Some(PanelRow::File { root, id, path }) => match self
                        .chats
                        .iter()
                        .position(|c| c.home == root && c.record.id == id)
                    {
                        Some(i) => {
                            out.push(self.show_effect(i));
                            self.chats[i]
                                .clicks
                                .borrow_mut()
                                .push(ChatClick::ReviewPath(path));
                        }
                        None if path.exists() => out.push(Effect::OpenFile(path)),
                        None => out.push(Effect::Notice(format!(
                            "{} isn't there any more",
                            path.display()
                        ))),
                    },
                    _ => {}
                },
                PanelClick::Configure => out.push(Effect::OpenSettings),
                PanelClick::AgentMenu => {
                    let button = *self.new_button.borrow();
                    let at = button.map_or((0.0, 0.0), |b| {
                        let f = tree.frame(b);
                        (f.x, f.y + f.h + 2.0)
                    });
                    let agents = (0..self.agents.len())
                        .filter(|&i| self.enabled[i])
                        .map(|i| {
                            let a = &self.agents[i];
                            (i, a.name.clone(), a.command.as_ref().err().cloned())
                        })
                        .collect();
                    out.push(Effect::AgentMenu { agents, at });
                }
                // ⌫: the selected sessions, once confirmed.
                PanelClick::Delete => {
                    let sessions = self.selected_sessions(tree);
                    if !sessions.is_empty() {
                        out.push(Effect::DeleteSessions(sessions));
                    }
                }
                // The row right-clicked is the main one selected; in a
                // selection of several sessions, the menu is for them all.
                PanelClick::Menu(at) => {
                    let sessions = self.selected_sessions(tree);
                    if sessions.len() > 1 {
                        out.push(Effect::SessionsMenu { sessions, at });
                        continue;
                    }
                    let list = self.panel.borrow().map(|p| p.1);
                    let row = list
                        .and_then(|l| tree.get_mut_quiet::<TreeView>(l))
                        .and_then(|v| self.panel_rows.get(v.selected_node() as usize));
                    match row {
                        // New sessions there (D-1116).
                        Some(PanelRow::Project(project)) => out.push(Effect::ProjectMenu {
                            project: project.clone(),
                            at,
                        }),
                        Some(row) => {
                            if let Some(s) = self.session_ref(row) {
                                out.push(Effect::SessionMenu {
                                    id: s.id,
                                    title: s.title,
                                    project: s.project,
                                    at,
                                });
                            }
                        }
                        None => {}
                    }
                }
            }
        }
        // Agents needed by an open chat: started (not in Safe Mode).
        if let Some(wake) = wake.filter(|_| !self.held) {
            for slot in 0..self.runtimes.len() {
                let i = self.agent_of(slot);
                // A chat's, a hidden session's, or Test Connection's (S21).
                let others = (slot == i && self.testing == Some(i)) || self.sides_want(slot);
                let wanted = others || self.chats.iter().any(|c| c.slot == slot);
                // Another project's (D-1084), once nothing needs it: it ends.
                if !wanted
                    && slot >= self.agents.len()
                    && let Some(rt) = self.runtimes[slot].take()
                {
                    rt.client.shutdown();
                    continue;
                }
                // Not for chats that couldn't open, until their next prompt.
                let start = others || self.chats.iter().any(|c| c.slot == slot && !c.stopped);
                if start
                    && self.runtimes[slot].is_none()
                    && let Ok(cmd) = &self.agents[i].command
                {
                    let w = wake.clone();
                    // Profiles' environment is this project's (a build
                    // folder): not for another project's sessions.
                    let home = self.home_of(slot).map(Path::to_path_buf);
                    let dir = home.clone().unwrap_or_else(|| self.root.clone());
                    // Worked out for the session's project now (D-1089):
                    // its package manager, not the one at the app's start.
                    let mut cmd = self.agents[i]
                        .resolve
                        .and_then(|r| r(&dir).ok())
                        .unwrap_or_else(|| cmd.clone());
                    if home.is_none() {
                        cmd.env.extend(self.env.iter().cloned());
                    }
                    // Its API key, when it signs in with one (S21).
                    if let (Some(var), Some(key)) = (
                        self.agents[i].api_key_env,
                        self.api_keys.get(self.agents[i].id),
                    ) {
                        cmd.env.push((var.into(), key.clone()));
                    }
                    // Its MCP servers know it runs in the IDE (D-693: the
                    // stdio bridge leaves the IDE's tools to the session).
                    cmd.env.push((SESSION_ENV.into(), "1".into()));
                    let started = match cant_open(&dir) {
                        Some(why) => Err(format!(
                            "the project's folder {why}: {}",
                            sessions::shown_path(&dir)
                        )),
                        None => AcpClient::spawn(&cmd, &dir, CLIENT, move || w())
                            .map_err(|e| e.to_string()),
                    };
                    self.runtimes[slot] = Some(match started {
                        Ok(client) => Runtime {
                            client: {
                                client.set_instructions(
                                    self.ask_questions.then(|| ASK_QUESTIONS.to_string()),
                                );
                                // The IDE's tools (D-368) work on this
                                // window's project: not offered to
                                // another project's sessions (D-1084).
                                if home.is_none() {
                                    client.set_mcp_servers(vec![(
                                        crate::agent_tools::SERVER_NAME.into(),
                                        crate::agent_tools::SERVER_ID.into(),
                                    )]);
                                }
                                // The user's MCP servers (D-694).
                                client.set_other_mcp_servers(
                                    self.other_mcp.0.clone(),
                                    home.is_none().then(|| self.other_mcp.1.clone()).flatten(),
                                );
                                client
                            },
                            ready: false,
                            load_session: false,
                            embedded_context: false,
                            delete_session: false,
                            fork_session: false,
                            auth_methods: Vec::new(),
                            auth_request: None,
                        },
                        Err(e) => {
                            let msg = format!("Can't start {}: {e}", self.agents[i].name);
                            // Once: what wanted it stops wanting it.
                            for k in 0..self.chats.len() {
                                if self.chats[k].slot == slot && !self.chats[k].stopped {
                                    out.extend(self.stop_chat(k, msg.clone()));
                                }
                            }
                            out.extend(self.sides_ended(slot));
                            if slot == i && self.testing == Some(i) {
                                self.testing = None;
                                out.push(Effect::Notice(msg));
                            }
                            continue;
                        }
                    });
                }
            }
        }
        // Their events.
        for a in 0..self.runtimes.len() {
            let events = match &self.runtimes[a] {
                Some(r) => r.client.events(),
                None => continue,
            };
            for e in events {
                out.extend(self.event(a, e));
            }
        }
        // Summaries and commit messages asked for (D-1077).
        out.extend(self.run_asks());
        // Sessions to open on a ready agent.
        for i in 0..self.chats.len() {
            let a = self.chats[i].slot;
            if !self.runtimes[a].as_ref().is_some_and(|r| r.ready) {
                continue;
            }
            let c = &self.chats[i];
            // In its worktree once it's made (D-267).
            if c.session.is_none()
                && c.opening.is_none()
                && !c.stopped
                && !c.preparing
                && !c.needs_sign_in
                && !(c.needs_worktree && c.worktree.is_none())
                && self.folder_opens(i, &mut out)
            {
                let cwd = self.cwd_of(i);
                let Some(rt) = self.runtimes[a].as_ref() else {
                    continue;
                };
                let c = &mut self.chats[i];
                c.opening = Some(if c.loading && rt.load_session && !c.record.id.is_empty() {
                    // Its replay takes the place of what's shown.
                    if !c.log.is_empty() {
                        c.before_load = Some(c.log.take_history());
                    }
                    rt.client.load_session(&c.record.id, &cwd)
                } else {
                    c.loading = false;
                    rt.client.new_session(&cwd)
                });
            }
        }
        // Queued prompts: the next, once the session is free (Air's queue).
        for i in 0..self.chats.len() {
            let c = &self.chats[i];
            if c.session.is_some()
                && c.turn.is_none()
                && c.opening.is_none()
                && !c.stopped
                && !c.preparing
                && !c.queued.is_empty()
                && self.folder_opens(i, &mut out)
            {
                let q = self.chats[i].queued.remove(0);
                self.send_now(i, q.text, q.attachments);
            }
        }
        // Chats' clicks and typing; their tabs' titles.
        for i in 0..self.chats.len() {
            out.extend(self.run_chat(tree, i));
            let title = self.tab_title(i);
            if title != self.chats[i].tab_title {
                self.chats[i].tab_title = title.clone();
                out.push(Effect::Retitle {
                    container: self.chats[i].container,
                    title,
                });
            }
        }
        // Agent Sessions shows each open session's state (D-474), in
        // every window (D-1084).
        let states: Vec<(Option<PathBuf>, String, ChatState)> = (0..self.chats.len())
            .map(|i| {
                let state = self.chats[i].state();
                let c = &self.chats[i];
                (c.home.clone(), c.record.id.clone(), state)
            })
            .collect();
        if states != self.shown_states {
            self.shown_states = states;
            self.panel_dirty = true;
            if let Some(alive) = &self.alive {
                let open = self
                    .shown_states
                    .iter()
                    .filter(|(_, id, _)| !id.is_empty())
                    .map(|(home, id, state)| {
                        let home = home.clone().unwrap_or_else(|| self.root.clone());
                        (home, id.clone(), *state)
                    })
                    .collect();
                sessions::publish(&self.root, alive, open);
            }
        }
        // Other windows' chats changed: the list shows their states.
        let changes = sessions::open_changes();
        if self.open_seen != Some(changes) {
            self.open_seen = Some(changes);
            self.panel_dirty = true;
        }
        // And each open session's subagents, found again when its log
        // changes.
        for c in &mut self.chats {
            if c.subs.0 != c.log.version {
                c.subs = (c.log.version, c.log.subagent_rows());
            }
        }
        let subs_changed = self.shown_subs.len() != self.chats.len()
            || self
                .chats
                .iter()
                .zip(&self.shown_subs)
                .any(|(c, s)| s.0 != c.record.id || s.1 != c.container || s.2 != c.subs.1);
        if subs_changed {
            self.shown_subs = self
                .chats
                .iter()
                .map(|c| (c.record.id.clone(), c.container, c.subs.1.clone()))
                .collect();
            self.panel_dirty = true;
        }
        out.extend(self.sync_subtabs(tree));
        for i in 0..self.chats.len() {
            self.update_touched(i);
        }
        self.sync_panel(tree);
        out
    }

    /// Chat `i`'s files as its session remembers them (D-1077), worked
    /// out again when its edits or its worktree's changes move on: its
    /// edits' files over those remembered, less those whose edits were
    /// undone; a worktree's from git.
    fn update_touched(&mut self, i: usize) {
        use std::hash::{Hash, Hasher};
        let c = &mut self.chats[i];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for ch in &c.changes {
            (&ch.path, ch.steps.len(), ch.steps.last().map(|s| s.1.len())).hash(&mut h);
        }
        (c.worktree.is_some(), c.git.is_some(), c.git_rev).hash(&mut h);
        let key = h.finish();
        if key == c.touched_key {
            return;
        }
        c.touched_key = key;
        let paths: std::collections::HashSet<PathBuf> =
            c.changes.iter().map(|ch| ch.path.clone()).collect();
        for gone in c.touched_paths.difference(&paths) {
            c.dropped.insert(gone.clone());
        }
        for p in &paths {
            c.dropped.remove(p);
        }
        c.touched_paths = paths;
        let files = match (&c.worktree, &c.git) {
            (Some(w), Some(g)) => sessions::touched_of_git(g, &w.tree.path),
            // Not known until git has been asked.
            (Some(_), None) => return,
            (None, _) => sessions::merge(
                &c.record.files,
                sessions::touched_of_edits(
                    c.changes
                        .iter()
                        .map(|ch| (ch.path.as_path(), ch.steps.as_slice())),
                ),
                &c.dropped,
            ),
        };
        if files == c.record.files {
            return;
        }
        c.record.files = files;
        // Remembered once it's a session someone's listed (its first
        // prompt adds it).
        let id = c.record.id.clone();
        if !id.is_empty() && (c.home.is_some() || self.records.iter().any(|r| r.id == id)) {
            self.keep(i);
        }
        self.panel_dirty = true;
    }

    fn open_record(&mut self, tree: &mut WidgetTree, r: usize) -> Vec<Effect> {
        let Some(record) = self.sorted_records().get(r).cloned() else {
            return Vec::new();
        };
        // A terminal session (S26): its tab, else the agent's own
        // interface again, continuing its last session.
        if record.terminal {
            let Some(cmd) = self
                .agents
                .iter()
                .find(|a| a.id == record.agent)
                .and_then(|a| a.terminal)
            else {
                return vec![Effect::Notice(format!(
                    "No agent \"{}\" installed",
                    record.agent
                ))];
            };
            let Some(program) = find_program(cmd.program) else {
                return vec![Effect::Notice(format!("{} isn't installed", cmd.program))];
            };
            let mut argv = vec![program.to_string_lossy().into_owned()];
            argv.extend(cmd.resume.iter().map(|s| s.to_string()));
            return vec![Effect::TerminalSession {
                title: record.title.clone(),
                argv,
                label: None,
            }];
        }
        if let Some(i) = self
            .chats
            .iter()
            .position(|c| c.home.is_none() && c.record.id == record.id)
        {
            return vec![self.show_effect(i)];
        }
        // Open in another window (as another project's, D-1084): there.
        let root = self.root.clone();
        if let Some(out) = self.show_elsewhere(&root, &record.id) {
            return out;
        }
        let Some(agent) = self.agents.iter().position(|a| a.id == record.agent) else {
            return vec![Effect::Notice(format!(
                "No agent \"{}\" installed",
                record.agent
            ))];
        };
        let i = self.open_chat(tree, agent, record, true);
        vec![self.show_effect(i)]
    }

    /// Subagent `launch` of the session in tab `chat`, in a tab of its
    /// own (D-765): what it was asked, its work and its report, following
    /// it while it runs.
    fn open_subagent(
        &mut self,
        tree: &mut WidgetTree,
        chat: WidgetId,
        launch: &str,
    ) -> Vec<Effect> {
        let icon = Some(oxide_ui::icons::tool_window_agents().clone());
        if let Some(t) = self
            .subtabs
            .iter()
            .find(|t| t.chat == chat && t.launch == launch)
        {
            return vec![Effect::ShowTab {
                container: t.container,
                title: t.title.clone(),
                icon,
            }];
        }
        let Some(i) = self.chats.iter().position(|c| c.container == chat) else {
            return Vec::new();
        };
        let cwd = self.cwd_of(i);
        let c = &self.chats[i];
        let mut log = Log::default();
        let Some((kind, asked, running)) = c.log.subagent_log(launch, &mut log) else {
            return Vec::new();
        };
        log.agent_name = kind.clone();
        log.asker = Some(self.agents[c.agent].name.clone());
        log.read_only = true;
        let seen = c.log.version;
        let container = tree.add(Panel::new(fill(FlexDirection::Column)).background(theme::BG));
        let scroll = tree.add_child(container, ScrollView::new().follows_end());
        let doc = tree.add_child(scroll, Panel::new(log_doc_style()));
        let title = one_line(&format!("{kind}: {asked}"), 40);
        self.subtabs.push(SubagentTab {
            chat,
            launch: launch.to_string(),
            container,
            doc,
            log,
            clicks: Rc::default(),
            seen,
            running,
            title: title.clone(),
            cwd,
        });
        vec![Effect::ShowTab {
            container,
            title,
            icon,
        }]
    }

    /// Subagents' tabs: those closed dropped, the rest following their
    /// session's log (a tab whose session closed keeps what it showed),
    /// their folds and copies done.
    fn sync_subtabs(&mut self, tree: &mut WidgetTree) -> Vec<Effect> {
        let mut out = Vec::new();
        self.subtabs.retain(|t| tree.contains(t.container));
        for t in &mut self.subtabs {
            let chat = self.chats.iter().find(|c| c.container == t.chat);
            let busy = chat.is_some_and(Chat::working);
            if let Some(c) = chat
                && c.log.version != t.seen
            {
                t.seen = c.log.version;
                if let Some((_, _, running)) = c.log.subagent_log(&t.launch, &mut t.log) {
                    t.running = running;
                }
            }
            let clicks: Vec<ChatClick> = t.clicks.borrow_mut().drain(..).collect();
            for click in clicks {
                match click {
                    ChatClick::Fold(key) => {
                        if !t.log.open.remove(&key) {
                            t.log.open.insert(key);
                        }
                        t.log.dirty = true;
                    }
                    ChatClick::Review(path, step) => out.push(Effect::Review {
                        path,
                        steps: vec![step],
                    }),
                    ChatClick::ReviewFiles(files) => out.push(Effect::ReviewAll(files)),
                    ChatClick::OpenLink(url) => out.extend(open_link(&url, &t.cwd)),
                    ChatClick::Message(i, MessageAct::Copy) => {
                        if let Some(Entry::User { text, .. } | Entry::Agent { text }) =
                            t.log.entries.get(i)
                        {
                            out.push(Effect::CopyText(text.clone()));
                        }
                    }
                    // Nothing to send, undo or fork from here: that's the
                    // session's.
                    _ => {}
                }
            }
            let root = chat.and_then(|c| c.home.as_deref()).unwrap_or(&self.root);
            t.log.sync(tree, t.doc, &t.clicks, t.running && busy, root);
        }
        out
    }

    /// The project's sessions, newest first.
    fn sorted_records(&self) -> Vec<Record> {
        let mut r = self.records.clone();
        r.sort_by_key(|r| std::cmp::Reverse(r.updated));
        r
    }

    /// The chat of an agent's session: its own, or one loading it (whose
    /// history the agent replays before it answers).
    fn chat_of(&self, agent: usize, session: &str) -> Option<usize> {
        self.chats.iter().position(|c| {
            c.slot == agent
                && (c.session.as_deref() == Some(session)
                    || (c.loading && c.opening.is_some() && c.record.id == session))
        })
    }

    /// Chat `i`'s questions closed unanswered (its turn ended): their
    /// requests, to answer `cancel` while the agent's there.
    fn close_questions(&mut self, i: usize) -> Vec<Value> {
        let c = &mut self.chats[i];
        let ids: Vec<Value> = c.asks.drain(..).map(|(id, _)| id).collect();
        for id in &ids {
            mark_question(&mut c.log, id, "Canceled");
        }
        ids
    }

    /// The question card (D-322): the oldest question shown above the
    /// composer, the keys on it unless you're typing a prompt; once
    /// answered or skipped, the answer sent and the next shown.
    fn sync_question(&mut self, tree: &mut WidgetTree, i: usize) {
        let a = self.chats[i].slot;
        let c = &mut self.chats[i];
        // Gone from the queue (withdrawn, cancelled): the card goes.
        if c.card
            .as_ref()
            .is_some_and(|k| c.asks.first().is_none_or(|(id, _)| *id != k.id))
            && let Some(k) = c.card.take()
        {
            k.remove(tree);
        }
        if c.card.is_none()
            && let Some((id, qs)) = c.asks.first()
        {
            let card = question::QuestionCard::build(tree, c.question_slot, id.clone(), qs.clone());
            let typing = tree
                .get_mut_quiet::<EditorView>(c.composer)
                .is_some_and(|e| e.buffer.len_chars() > 0);
            if !typing && c.no_tab.is_none() {
                tree.set_focus(Some(card.body()));
            }
            c.card = Some(card);
            tree.set_needs_layout();
        }
        let Some(card) = c.card.as_mut() else {
            return;
        };
        let Some(outcome) = card.sync(tree) else {
            return;
        };
        let card = c.card.take().unwrap();
        let id = card.id.clone();
        // The keys were on the card: back to the prompt.
        let slot = c.question_slot;
        let refocus = std::iter::successors(tree.focused(), |&f| tree.parent(f)).any(|w| w == slot);
        card.remove(tree);
        c.asks.retain(|(q, _)| *q != id);
        let (answer, record) = match outcome {
            question::Outcome::Submit(content, summary) => {
                (oxide_acp::ElicitAnswer::Accept(content), summary)
            }
            question::Outcome::Skip => (oxide_acp::ElicitAnswer::Decline, "Skipped".to_string()),
        };
        mark_question(&mut c.log, &id, &record);
        if refocus || (tree.focused().is_none() && c.no_tab.is_none()) {
            tree.set_focus(Some(c.composer));
        }
        if let Some(client) = self.client(a) {
            client.respond_elicitation(&id, answer);
        }
    }

    /// The plan card (D-323): the oldest plan waiting, once no question
    /// is; accepted with one of the agent's options, or changes requested
    /// (keep planning, your words queued to go once the agent stops).
    fn sync_plan(&mut self, tree: &mut WidgetTree, i: usize) {
        let a = self.chats[i].slot;
        let c = &mut self.chats[i];
        let current = c.plans.first().map(|p| p.id.clone());
        if c.plan_card
            .as_ref()
            .is_some_and(|k| Some(&k.id) != current.as_ref())
            && let Some(k) = c.plan_card.take()
        {
            k.remove(tree);
        }
        if c.plan_card.is_none()
            && c.card.is_none()
            && let Some(ask) = c.plans.first()
        {
            let clicks = c.clicks.clone();
            let card = plan::PlanCard::build(tree, c.question_slot, ask, move |url| {
                clicks
                    .borrow_mut()
                    .push(ChatClick::OpenLink(url.to_string()))
            });
            let typing = tree
                .get_mut_quiet::<EditorView>(c.composer)
                .is_some_and(|e| e.buffer.len_chars() > 0);
            if !typing
                && c.no_tab.is_none()
                && let Some(p) = card.primary()
            {
                tree.set_focus(Some(p));
            }
            c.plan_card = Some(card);
            tree.set_needs_layout();
        }
        let Some(card) = c.plan_card.as_mut() else {
            return;
        };
        let Some(outcome) = card.sync(tree) else {
            return;
        };
        let card = c.plan_card.take().unwrap();
        let id = card.id.clone();
        let slot = c.question_slot;
        let refocus = std::iter::successors(tree.focused(), |&f| tree.parent(f)).any(|w| w == slot);
        card.remove(tree);
        c.plans.retain(|p| p.id != id);
        let (option, record) = match outcome {
            plan::Outcome::Accept { option, label } => (Some(option), label),
            plan::Outcome::Changes { option, feedback } => {
                // Sent first once the agent has stopped planning.
                if !feedback.is_empty() {
                    c.queued.insert(0, Queued::new(feedback, Vec::new()));
                }
                (option, "Changes requested".to_string())
            }
        };
        mark_permission(&mut c.log, &id, &record);
        if refocus || (tree.focused().is_none() && c.no_tab.is_none()) {
            tree.set_focus(Some(c.composer));
        }
        if let Some(client) = self.client(a) {
            client.respond_permission(&id, option.as_deref());
        }
    }

    fn client(&self, agent: usize) -> Option<&AcpClient> {
        self.runtimes.get(agent)?.as_ref().map(|r| &r.client)
    }

    /// An agent's event.
    fn event(&mut self, a: usize, e: AcpEvent) -> Vec<Effect> {
        let mut out = Vec::new();
        match e {
            AcpEvent::Initialized {
                agent,
                load_session,
                embedded_context,
                delete_session,
                fork_session,
                auth_methods,
                ..
            } => {
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.ready = true;
                    rt.load_session = load_session;
                    rt.embedded_context = embedded_context;
                    rt.delete_session = delete_session;
                    rt.fork_session = fork_session;
                    rt.auth_methods = auth_methods;
                }
                self.infos.insert(self.agent_of(a), agent);
                // Test Connection (S21) answered.
                if self.testing == Some(a) {
                    self.testing = None;
                    out.push(Effect::Notice(self.connected_text(a)));
                }
                self.panel_dirty = true;
            }
            AcpEvent::Session {
                request,
                session_id,
                modes,
                config,
            } => {
                // A hidden session's (D-1077).
                if let Some(effects) =
                    self.side_opened(a, request, session_id.clone(), modes.as_ref())
                {
                    return effects;
                }
                let Some(i) = self
                    .chats
                    .iter()
                    .position(|c| c.slot == a && c.opening == Some(request))
                else {
                    return out;
                };
                let c = &mut self.chats[i];
                c.opening = None;
                // Nothing replayed: what was there stays.
                if c.log.is_empty() {
                    c.undo_load();
                }
                c.before_load = None;
                if let Some(id) = session_id {
                    c.session = Some(id);
                } else if c.loading {
                    c.session = Some(c.record.id.clone());
                }
                // Replayed: its summary, if it was summed up, after its
                // history (D-1077).
                if c.loading
                    && let Some(text) = c.record.summary.clone()
                {
                    c.log.push(Entry::Summary { text });
                }
                // Replayed: no background subagent still works (D-1091).
                if c.loading {
                    c.log.settle_background();
                }
                c.loading = false;
                c.modes = modes;
                c.config = config;
                // A preset's mode and options (S26), those the agent has.
                if let (Some(p), Some(s)) = (c.preset.take(), c.session.clone()) {
                    let changes = preset_changes(&p, c.modes.as_ref(), &c.config);
                    if let Some(client) = self.client(a) {
                        for (id, value) in &changes {
                            if id == "mode" {
                                client.set_mode(&s, value);
                            } else {
                                client.set_config_option(&s, id, value);
                            }
                        }
                    }
                    let c = &mut self.chats[i];
                    for (id, value) in changes {
                        if id == "mode" {
                            if let Some(ms) = c.modes.as_mut() {
                                ms.current = value;
                            }
                        } else if let Some(o) = c.config.iter_mut().find(|o| o.id == id) {
                            o.current = value;
                        }
                    }
                }
                let c = &mut self.chats[i];
                if c.record.id.is_empty()
                    && let Some(id) = &c.session
                {
                    c.record.id = id.clone();
                    // A fork has history: remembered at once.
                    if !c.log.is_empty() {
                        self.keep(i);
                    }
                }
                // Prompts typed while it opened go on the next poll.
            }
            AcpEvent::Update {
                session_id,
                update,
                meta,
                message_id,
            } => {
                if let Some(k) = self.side_of(a, &session_id) {
                    self.side_update(k, update);
                    return out;
                }
                if let Some(i) = self.chat_of(a, &session_id) {
                    let (id, input) = match &update {
                        SessionUpdate::ToolCall(c) => (Some(c.id.clone()), c.raw_input.as_ref()),
                        SessionUpdate::ToolCallUpdate(p) => {
                            (Some(p.id.clone()), p.raw_input.as_ref())
                        }
                        _ => (None, None),
                    };
                    let sub = self.agents[self.agent_of(a)]
                        .subagents
                        .map(|read| read(&meta, input))
                        .unwrap_or_default();
                    // A monitor started or a task stopped; not in a loaded
                    // session's history, whose tasks ended with its process.
                    let task = match (self.agents[self.agent_of(a)].tasks, &id) {
                        (Some(read), Some(id)) if !self.chats[i].loading => {
                            let had = input
                                .is_none()
                                .then(|| self.chats[i].log.call_input(id).cloned())
                                .flatten();
                            read(&meta, input.or(had.as_ref()))
                        }
                        _ => None,
                    };
                    if let Some(t) = task {
                        self.chats[i].task(t);
                    }
                    if sub.launches
                        && let Some(id) = &id
                    {
                        self.chats[i].log.mark_subagent(id);
                        if sub.background {
                            self.chats[i].log.mark_background(id);
                        }
                    }
                    match sub.parent {
                        // Its report, handed back: not a step (D-1091).
                        Some(parent) if sub.hands_back => {
                            self.chats[i].log.hand_back(&parent, sub.report);
                        }
                        // A subagent's: under its launch (D-368).
                        Some(parent) => {
                            let c = &mut self.chats[i];
                            if let Some(call) = c.log.child_update(&parent, update) {
                                note_changes(c, &call);
                            }
                        }
                        None => {
                            let ends = self.resume_or_end(a, i, &update);
                            // A new message: a new reply (D-1091).
                            self.chats[i].log.message(message_id.as_deref());
                            self.update(i, update);
                            if let Some(cause) = ends {
                                self.end_resumed(i, cause);
                            }
                        }
                    }
                }
            }
            AcpEvent::PromptDone {
                request,
                stop_reason,
            } => {
                if let Some(k) = self.side_request(a, request) {
                    return if stop_reason == "end_turn" {
                        self.side_done(k)
                    } else {
                        self.side_failed(k, &stop_reason)
                    };
                }
                if let Some(i) = self.chats.iter().position(|c| c.turn == Some(request)) {
                    self.chats[i].turn = None;
                    self.chats[i].log.end_turn();
                    // Its queue done (not stopped by the user): a sound
                    // (D-377).
                    if stop_reason != "cancelled" && self.chats[i].queued.is_empty() {
                        crate::sounds::event(crate::sounds::SoundEvent::AgentFinished);
                    }
                    let why = match stop_reason.as_str() {
                        "end_turn" => None,
                        "cancelled" => Some("Stopped"),
                        "max_tokens" => Some("Stopped: the reply hit its length limit"),
                        "max_turn_requests" => Some("Stopped: too many steps in one turn"),
                        "refusal" => Some("The agent declined to go on"),
                        _ => None,
                    };
                    if let Some(w) = why {
                        self.chats[i].log.push(Entry::Note {
                            text: w.into(),
                            error: false,
                        });
                    }
                    // Unanswered permission requests: cancelled.
                    let mut pending: Vec<Value> = Vec::new();
                    for e in &mut self.chats[i].log.entries {
                        if let Entry::Permission {
                            id,
                            answered: answered @ None,
                            ..
                        } = e
                        {
                            pending.push(id.clone());
                            *answered = Some("Canceled".into());
                        }
                    }
                    let asked = self.close_questions(i);
                    self.chats[i].plans.clear();
                    self.chats[i].log.dirty = true;
                    if let Some(c) = self.client(a) {
                        for id in pending {
                            c.respond_permission(&id, None);
                        }
                        for id in asked {
                            c.respond_elicitation(&id, oxide_acp::ElicitAnswer::Cancel);
                        }
                    }
                }
            }
            // Signed in (S21): its chats open now.
            AcpEvent::Done { request, .. }
                if self.runtimes[a]
                    .as_ref()
                    .is_some_and(|rt| rt.auth_request == Some(request)) =>
            {
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.auth_request = None;
                }
                for c in self.chats.iter_mut().filter(|c| c.slot == a) {
                    if c.needs_sign_in {
                        c.needs_sign_in = false;
                        c.log.push(Entry::Note {
                            text: "Signed in".into(),
                            error: false,
                        });
                    }
                }
                self.panel_dirty = true;
            }
            AcpEvent::Done { request: _, result } => {
                // A setting changed: its new state.
                let config = oxide_acp::config_options(&result["configOptions"]);
                if !config.is_empty() {
                    for c in self.chats.iter_mut().filter(|c| c.slot == a) {
                        c.config = config.clone();
                    }
                }
            }
            // A hidden session's request (D-1077).
            AcpEvent::RequestFailed {
                request, message, ..
            } if self.side_request(a, request).is_some() => {
                let k = self.side_request(a, request).expect("just seen");
                out.extend(self.side_failed(k, &message));
            }
            // A sign-in that failed (S21).
            AcpEvent::RequestFailed {
                request, message, ..
            } if self.runtimes[a]
                .as_ref()
                .is_some_and(|rt| rt.auth_request == Some(request)) =>
            {
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.auth_request = None;
                }
                out.push(Effect::Notice(format!(
                    "{} couldn't sign in: {message}",
                    self.agents[self.agent_of(a)].name
                )));
            }
            // A session that needs a sign-in first (S21): the chat waits,
            // and the ways to sign in are offered.
            AcpEvent::RequestFailed {
                request,
                message,
                code,
            } if code == oxide_acp::AUTH_REQUIRED
                && self
                    .chats
                    .iter()
                    .any(|c| c.slot == a && c.opening == Some(request)) =>
            {
                let name = self.agents[self.agent_of(a)].name.clone();
                for c in self.chats.iter_mut().filter(|c| c.slot == a) {
                    if c.opening == Some(request) {
                        c.opening = None;
                        c.undo_load();
                        c.needs_sign_in = true;
                        c.log.push(Entry::Note {
                            text: format!("{name} asks you to sign in first ({message})"),
                            error: true,
                        });
                    }
                }
                out.push(Effect::SignIn {
                    agent: a,
                    name: self.agents[self.agent_of(a)].name.clone(),
                    methods: self.runtimes[a]
                        .as_ref()
                        .map(|rt| rt.auth_methods.clone())
                        .unwrap_or_default(),
                });
            }
            AcpEvent::RequestFailed {
                request, message, ..
            } => {
                if let Some(i) = self.chats.iter().position(|c| {
                    c.slot == a && (c.turn == Some(request) || c.opening == Some(request))
                }) {
                    let c = &mut self.chats[i];
                    if c.opening == Some(request) {
                        c.opening = None;
                        // A remembered session the agent no longer has:
                        // a new one.
                        c.undo_load();
                        if c.loading {
                            c.loading = false;
                            c.log.push(Entry::Note {
                                text: format!(
                                    "Couldn't load this session ({message}); a new one starts"
                                ),
                                error: true,
                            });
                            return out;
                        }
                        // Nor a new one: not asked for again each poll.
                        out.extend(self.stop_chat(i, message));
                        return out;
                    }
                    if c.turn == Some(request) {
                        c.turn = None;
                        c.log.end_turn();
                        if c.queued.is_empty() {
                            crate::sounds::event(crate::sounds::SoundEvent::AgentFinished);
                        }
                    }
                    c.log.push(Entry::Note {
                        text: message,
                        error: true,
                    });
                }
            }
            AcpEvent::Permission {
                id,
                session_id,
                tool_call,
                options,
            } => match self.chat_of(a, &session_id) {
                Some(i) => {
                    let title = tool_call
                        .title
                        .clone()
                        .or_else(|| {
                            self.chats[i].log.entries.iter().find_map(|it| match it {
                                Entry::Tool { call, .. } if call.id == tool_call.id => {
                                    Some(call.title.clone())
                                }
                                _ => None,
                            })
                        })
                        .unwrap_or_else(|| "a tool".into());
                    // A plan to review (D-323): what the request says of its
                    // tool call over what the log has.
                    let mut call = self.chats[i]
                        .log
                        .entries
                        .iter()
                        .find_map(|it| match it {
                            Entry::Tool { call, .. } if call.id == tool_call.id => {
                                Some(call.clone())
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| oxide_acp::ToolCall {
                            id: tool_call.id.clone(),
                            title: String::new(),
                            kind: String::new(),
                            status: String::new(),
                            content: Vec::new(),
                            locations: Vec::new(),
                            raw_input: None,
                            output: None,
                            exit_code: None,
                        });
                    call.apply(&tool_call);
                    let plan = plan::plan_text(&call.kind, &call.content, call.raw_input.as_ref());
                    if let Some(p) = &plan {
                        self.chats[i].plans.push(plan::PlanAsk {
                            id: id.clone(),
                            title: title.clone(),
                            plan: p.clone(),
                            options: options.clone(),
                        });
                    }
                    self.chats[i].log.push(Entry::Permission {
                        id,
                        title,
                        options,
                        answered: None,
                        plan: plan.is_some(),
                    });
                    // A plan to review has a sound of its own (D-454).
                    crate::sounds::event(if plan.is_some() {
                        crate::sounds::SoundEvent::AgentPlanReady
                    } else {
                        crate::sounds::SoundEvent::AgentNeedsInput
                    });
                }
                None => {
                    if let Some(c) = self.client(a) {
                        c.respond_permission(&id, None);
                    }
                }
            },
            // The IDE's tool server (D-368): what it is and its tools here,
            // calls by the workbench.
            AcpEvent::McpRequest {
                id,
                session_id,
                server_id,
                method,
                params,
                ..
            } => {
                use crate::agent_tools as tools;
                let answer = match method.as_str() {
                    _ if server_id != tools::SERVER_ID => {
                        Some(Err((-32602, format!("no server {server_id}"))))
                    }
                    "server/discover" => Some(Ok(tools::discover())),
                    "tools/list" => Some(Ok(tools::list())),
                    "ping" => Some(Ok(json!({}))),
                    "tools/call" => {
                        let (name, arguments) = tools::call_of(&params);
                        out.push(Effect::Tool(tools::ToolCall {
                            from: tools::Caller::Agent(a),
                            // An agent that doesn't say, with one session
                            // open: that one.
                            session: match session_id.as_deref() {
                                Some(s) => self.chat_of(a, s),
                                None => {
                                    let mut of =
                                        (0..self.chats.len()).filter(|&i| self.chats[i].agent == a);
                                    of.next().filter(|_| of.next().is_none())
                                }
                            }
                            .map(|i| self.chats[i].record.id.clone())
                            .filter(|s| !s.is_empty()),
                            id: id.clone(),
                            name,
                            arguments,
                        }));
                        None
                    }
                    other => Some(Err((-32601, format!("Method not found: {other}")))),
                };
                if let Some(answer) = answer
                    && let Some(c) = self.client(a)
                {
                    c.respond_mcp(&id, answer);
                }
            }
            AcpEvent::ReadFile {
                id,
                path,
                line,
                limit,
                ..
            } => {
                if self.inside(a, &path) {
                    out.push(Effect::Read {
                        agent: a,
                        id,
                        path,
                        line,
                        limit,
                    });
                } else if let Some(c) = self.client(a) {
                    c.respond_error(&id, "outside the project");
                }
            }
            AcpEvent::WriteFile {
                id,
                session_id,
                path,
                content,
            } => {
                // A hidden session changes nothing (D-1077).
                if self.side_of(a, &session_id).is_some() {
                    if let Some(c) = self.client(a) {
                        c.respond_error(&id, "this session may not change files");
                    }
                } else if self.inside(a, &path) {
                    let chat = self.chat_of(a, &session_id);
                    out.push(Effect::Write {
                        agent: a,
                        id,
                        chat,
                        path,
                        content,
                    });
                } else if let Some(c) = self.client(a) {
                    c.respond_error(&id, "outside the project");
                }
            }
            AcpEvent::Elicitation {
                id,
                session_id,
                message,
                fields,
                ..
            } => {
                let qs = question::questions(&message, &fields);
                match self.chat_of(a, &session_id) {
                    Some(i) if !qs.is_empty() => {
                        crate::sounds::event(crate::sounds::SoundEvent::AgentQuestion);
                        let title = qs[0].text().to_string();
                        let c = &mut self.chats[i];
                        c.log.push(Entry::Question {
                            id: id.clone(),
                            title,
                            answered: None,
                        });
                        c.asks.push((id, qs));
                    }
                    _ => {
                        if let Some(c) = self.client(a) {
                            c.respond_elicitation(&id, oxide_acp::ElicitAnswer::Decline);
                        }
                    }
                }
            }
            // The agent took its question back (its turn was stopped).
            AcpEvent::Withdrawn { id } => {
                for c in self.chats.iter_mut().filter(|c| c.slot == a) {
                    if let Some(k) = c.asks.iter().position(|(q, _)| *q == id) {
                        c.asks.remove(k);
                        mark_question(&mut c.log, &id, "Canceled");
                    }
                    c.plans.retain(|p| p.id != id);
                    mark_permission(&mut c.log, &id, "Canceled");
                }
            }
            AcpEvent::Exited { stderr } => {
                out.extend(self.sides_ended(a));
                for i in 0..self.chats.len() {
                    if self.chats[i].slot == a {
                        self.close_questions(i);
                        self.chats[i].plans.clear();
                    }
                }
                let name = self.agents[self.agent_of(a)].name.clone();
                let msg = match stderr.lines().last() {
                    Some(l) if !l.trim().is_empty() => format!("{name} stopped: {l}"),
                    _ => format!("{name} stopped"),
                };
                // Not started again by itself: the next prompt does.
                self.runtimes[a] = None;
                for i in 0..self.chats.len() {
                    let c = &mut self.chats[i];
                    if c.slot != a {
                        continue;
                    }
                    c.turn = None;
                    c.session = None;
                    // Its monitors ended with it.
                    c.drop_monitors();
                    c.loading = !c.record.id.is_empty();
                    c.undo_load();
                    c.log.end_turn();
                    out.extend(self.stop_chat(i, msg.clone()));
                }
                self.panel_dirty = true;
            }
        }
        out
    }

    /// Whether runtime `slot`'s agent may touch `path`: inside the
    /// project it works in (this one, or another project's for an away
    /// chat's, D-1084), or a worktree of one of its sessions.
    fn inside(&self, slot: usize, path: &Path) -> bool {
        let root = self.home_of(slot).unwrap_or(&self.root);
        path.is_absolute()
            && (path.starts_with(root)
                || self
                    .chats
                    .iter()
                    .filter(|c| c.home.as_deref().unwrap_or(&self.root) == root)
                    .filter_map(|c| c.worktree.as_ref())
                    .any(|w| path.starts_with(&w.tree.path)))
    }

    /// The project of an away chat (D-1084) that `path` is in, where its
    /// agent's writes, and their undoing, go instead of this project.
    pub fn away_root_of(&self, path: &Path) -> Option<PathBuf> {
        self.chats
            .iter()
            .filter_map(|c| c.home.as_ref())
            .find(|h| path.starts_with(h))
            .cloned()
    }

    /// A turn the agent begins on its own (D-1114): its first output with
    /// no prompt open (and none on its way) starts a turn of its own in
    /// the transcript, and the chat works until the agent's update that
    /// ends it, whose cause this returns (`Some`: it ends with `u`).
    fn resume_or_end(
        &mut self,
        a: usize,
        i: usize,
        u: &SessionUpdate,
    ) -> Option<Option<&'static str>> {
        let read = self.agents[self.agent_of(a)].turn_end?;
        let c = &mut self.chats[i];
        if c.turn.is_some() || c.loading {
            return None;
        }
        if c.resumed {
            return read(u);
        }
        let output = matches!(
            u,
            SessionUpdate::AgentChunk(_)
                | SessionUpdate::ThoughtChunk(_)
                | SessionUpdate::ToolCall(_)
        );
        if !output {
            return None;
        }
        c.log.end_turn();
        c.log.push(Entry::User {
            text: RESUMED.into(),
            at: log::now_ms(),
            done: None,
            resumed: true,
        });
        c.resumed = true;
        c.record.updated = now();
        self.panel_dirty = true;
        None
    }

    /// The turn the agent began on its own ended (D-1114): its line names
    /// what began it, when the agent said, and the chat is done, with the
    /// sound a turn's end makes.
    fn end_resumed(&mut self, i: usize, cause: Option<&'static str>) {
        let c = &mut self.chats[i];
        if !std::mem::take(&mut c.resumed) {
            return;
        }
        if let Some(cause) = cause
            && let Some(Entry::User {
                text,
                resumed: true,
                ..
            }) = c
                .log
                .entries
                .iter_mut()
                .rev()
                .find(|e| matches!(e, Entry::User { .. }))
        {
            *text = format!("{RESUMED}: {cause}");
        }
        c.log.end_turn();
        if c.queued.is_empty() {
            crate::sounds::event(crate::sounds::SoundEvent::AgentFinished);
        }
        self.panel_dirty = true;
    }

    /// A session's update into its transcript.
    fn update(&mut self, i: usize, u: SessionUpdate) {
        // A picture in your message, inline (a replayed session's): kept
        // as a file and linked, as an attached one is (D-1137).
        let u = match u {
            SessionUpdate::UserImage { mime, data } => {
                SessionUpdate::UserChunk(media::link(&media::keep_inline(&mime, data)))
            }
            u => u,
        };
        let c = &mut self.chats[i];
        match u {
            // A compaction's line; the summary agents then send as your
            // message isn't shown (D-305).
            SessionUpdate::Compaction { id, status, error } => {
                c.log.compaction(&id, &status, error);
            }
            // Made a link above.
            SessionUpdate::UserImage { .. } => {}
            SessionUpdate::UserChunk(_) if !c.loading && c.log.after_compaction() => {}
            SessionUpdate::UserChunk(t) => {
                // Titled by its text, not a picture's link.
                let words = media::split(&t).0;
                if c.loading && c.record.title == "New Session" && !words.trim().is_empty() {
                    c.record.title = title_of(&words);
                }
                // A replayed message: its chunks are one entry.
                match c.log.entries.last_mut() {
                    Some(Entry::User { text, .. }) if c.loading => text.push_str(&t),
                    _ => {
                        // Replayed history has no times (0: unknown).
                        let at = if c.loading { 0 } else { log::now_ms() };
                        c.log.end_turn();
                        c.log.push(Entry::User {
                            text: t,
                            at,
                            done: c.loading.then_some(0),
                            resumed: false,
                        });
                    }
                }
            }
            SessionUpdate::AgentChunk(t) => c.log.stream(true, &t),
            // The agent's own picture, inline: kept as a file and shown
            // (D-1797660549).
            SessionUpdate::AgentImage { mime, data } => {
                c.log.show_media(vec![media::keep_inline(&mime, data)]);
            }
            SessionUpdate::ThoughtChunk(t) => c.log.stream(false, &t),
            SessionUpdate::ToolCall(call) => {
                note_changes(c, &call);
                let done =
                    (call.status == "completed" || call.status == "failed").then(log::now_ms);
                // What a replayed `show_media` showed is shown again (a live
                // one shows as the IDE runs it).
                let shown = if c.loading {
                    shown_media(&call, c.home.as_deref().unwrap_or(&self.root))
                } else {
                    Vec::new()
                };
                c.log.push(Entry::Tool {
                    call,
                    at: log::now_ms(),
                    done,
                });
                c.log.show_media(shown);
            }
            // In the log, or in a subagent's work (an update that didn't
            // say whose it is).
            SessionUpdate::ToolCallUpdate(p) => {
                if let Some(call) = c.log.apply_patch(&p) {
                    note_changes(c, &call);
                }
            }
            SessionUpdate::Plan(entries) => {
                match c
                    .log
                    .entries
                    .iter_mut()
                    .find(|e| matches!(e, Entry::Plan(_)))
                {
                    Some(plan) => *plan = Entry::Plan(entries),
                    None => c.log.push(Entry::Plan(entries)),
                }
                c.log.dirty = true;
            }
            SessionUpdate::ModeChanged(m) => {
                if let Some(modes) = &mut c.modes {
                    modes.current = m;
                }
            }
            SessionUpdate::ConfigChanged(cfg) => c.config = cfg,
            SessionUpdate::Title(Some(t)) => {
                c.record.title = t;
                // Remembered with it.
                let id = c.record.id.clone();
                if c.home.is_some() || self.records.iter().any(|r| r.id == id) {
                    self.keep(i);
                }
                self.panel_dirty = true;
            }
            SessionUpdate::Usage {
                used,
                size,
                cost,
                meta,
            } => {
                c.usage = Some((used, size));
                if cost.is_some() {
                    c.cost = cost;
                }
                let a = c.agent;
                if let Some(read) = self.agents[a].limits
                    && let Some(l) = read(&meta)
                {
                    self.limits[a] = Some(l);
                }
            }
            SessionUpdate::Commands(list) => c.commands = list,
            SessionUpdate::Title(None) | SessionUpdate::Other(_) => {}
        }
    }

    /// Whether a new session here can work in a worktree: the project is
    /// in a repository.
    pub fn can_make_worktrees(&self) -> bool {
        self.branch.is_some() && !self.no_worktrees
    }

    /// Where a new chat's session works (D-267): the project, or a new
    /// worktree made off the UI thread. Only before its first message.
    fn choose_place(&mut self, i: usize, k: usize) -> Vec<Effect> {
        let dir = self.worktrees_dir();
        let c = &mut self.chats[i];
        if !c.log.is_empty() || c.preparing {
            return Vec::new();
        }
        match (k, c.worktree.is_some()) {
            (1, false) => {
                c.preparing = true;
                let (root, chat) = (self.root.clone(), c.container);
                self.spawn_job(move || Job::Worktree {
                    chat,
                    made: make_worktree(&root, &dir),
                });
            }
            (0, true) => {
                let w = c.worktree.take();
                c.record.worktree = None;
                c.record.id.clear();
                c.session = None;
                c.opening = None;
                c.stopped = false;
                c.loading = false;
                c.git = None;
                c.git_rev += 1;
                c.shown_branch = None;
                if let Some(w) = w {
                    self.drop_worktree(w);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Whether chat `i`'s worktree can be renamed: it's a new session's,
    /// with nothing sent, and no other session works in it.
    fn can_rename_worktree(&self, i: usize) -> bool {
        let c = &self.chats[i];
        let Some(w) = &c.worktree else {
            return false;
        };
        c.log.is_empty()
            && c.queued.is_empty()
            && !c.loading
            && !c.preparing
            && !self.records.iter().any(|r| sessions::works_in(r, w))
            && !self.chats.iter().enumerate().any(|(k, o)| {
                k != i
                    && o.worktree
                        .as_ref()
                        .is_some_and(|x| x.tree.path == w.tree.path)
            })
    }

    /// The keys to chat `chat`'s prompt (a dialog about it closed).
    pub fn focus_prompt(&self, tree: &mut WidgetTree, chat: WidgetId) {
        if let Some(c) = self.chats.iter().find(|c| c.container == chat) {
            tree.set_focus(Some(c.composer));
        }
    }

    /// A new session's worktree renamed off the UI thread: its branch to
    /// `branch`, its folder after it. The session starts again in the new
    /// folder; what's sent meanwhile waits for it.
    pub fn rename_worktree(&mut self, chat: WidgetId, branch: &str) -> Vec<Effect> {
        let Some(i) = self.chats.iter().position(|c| c.container == chat) else {
            return Vec::new();
        };
        if !self.can_rename_worktree(i) {
            return vec![Effect::Notice(
                "A worktree can be renamed only before its session's first message".into(),
            )];
        }
        let c = &mut self.chats[i];
        let Some(was) = c.worktree.clone() else {
            return Vec::new();
        };
        c.preparing = true;
        c.renaming = true;
        let branch = branch.to_string();
        self.spawn_job(move || Job::Renamed {
            chat,
            now: rename_worktree(&was, &branch),
            was,
        });
        Vec::new()
    }

    /// A worktree's changes for your checkout (D-267): every file it
    /// changed since it started, with its text now (`None`: deleted),
    /// except files you changed in your checkout since then.
    fn accept(&mut self, i: usize) -> Vec<Effect> {
        let Some(w) = self.chats[i].worktree.clone() else {
            return Vec::new();
        };
        let changed = match oxide_git::worktree::changed_since_base(&w.tree) {
            Ok(c) => c,
            Err(e) => return vec![Effect::Notice(format!("Can't read the worktree: {e}"))],
        };
        let (mut files, mut skipped) = (Vec::new(), Vec::new());
        for f in changed {
            let mine = w.repo.join(&f.path);
            let base = oxide_git::worktree::show(&w.repo, &w.tree.base, &f.path);
            let now = std::fs::read_to_string(&mine).ok();
            let theirs = std::fs::read_to_string(w.tree.path.join(&f.path)).ok();
            if now == theirs {
                continue;
            }
            // Yours changed since the worktree started: left as it is.
            if now != base {
                skipped.push(mine);
                continue;
            }
            files.push((mine, theirs));
        }
        if files.is_empty() && skipped.is_empty() {
            return vec![Effect::Notice(
                "Nothing to accept: your checkout has it all".into(),
            )];
        }
        vec![Effect::Accept { files, skipped }]
    }

    /// A prompt sent now if the session's free, else queued.
    fn submit(&mut self, i: usize, text: String, att: Vec<Attachment>) {
        let c = &mut self.chats[i];
        // The worktree a phone asked for couldn't be made, and someone at
        // the Mac writes here: in the checkout then, as its header says.
        if !c.preparing && c.worktree.is_none() {
            c.needs_worktree = false;
        }
        // Its folder on the way: queued for the session there.
        let free = c.session.is_some() && c.turn.is_none() && c.queued.is_empty() && !c.preparing;
        // (Nothing's asked of an open session's chat to give effects.)
        if free && self.folder_opens(i, &mut Vec::new()) {
            self.chats[i].stopped = false;
            self.send_now(i, text, att);
            return;
        }
        self.chats[i].queued.push(Queued::new(text, att));
        // Kept to send once the folder is back.
        if !free {
            self.try_again(i);
        }
    }

    /// Queued prompt `k` to the front of chat `i`'s queue, the turn
    /// cancelled: once it ends, the queue sends it (D-279).
    fn send_queued_next(&mut self, i: usize, k: usize) {
        let c = &mut self.chats[i];
        if k >= c.queued.len() {
            return;
        }
        let q = c.queued.remove(k);
        c.queued.insert(0, q);
        self.try_again(i);
        let c = &self.chats[i];
        if c.working()
            && let (Some(s), Some(cl)) = (&c.session, self.client(c.slot))
        {
            cl.cancel(s);
        }
    }

    /// Earlier rows of chat `i`'s log, what's shown staying in place.
    fn show_earlier(&mut self, tree: &mut WidgetTree, i: usize) {
        let c = &mut self.chats[i];
        if !c.log.has_earlier() {
            return;
        }
        if let Some(v) = tree.get_mut_quiet::<ScrollView>(c.scroll) {
            v.keep_position_from_end();
        }
        c.log.limit += log::PAGE;
        c.log.dirty = true;
    }

    /// Fork chat `i`'s session into a new tab (`session/fork`, D-265): its
    /// log copied, the agent's copy of the session behind it.
    fn fork(&mut self, tree: &mut WidgetTree, i: usize) -> Vec<Effect> {
        let a = self.chats[i].slot;
        let (Some(session), Some(rt)) = (self.chats[i].session.clone(), self.runtimes[a].as_ref())
        else {
            return vec![Effect::Notice("The session isn't ready to fork".into())];
        };
        if !rt.fork_session {
            return vec![Effect::Notice(format!(
                "{} can't fork sessions",
                self.agents[self.agent_of(a)].name
            ))];
        }
        let cwd = self.cwd_of(i);
        let request = rt.client.fork_session(&session, &cwd);
        let record = Record {
            id: String::new(),
            agent: self.agents[self.agent_of(a)].id.to_string(),
            title: format!("Fork of {}", self.chats[i].record.title),
            created: now(),
            updated: now(),
            // In the same checkout as the session it's from.
            worktree: self.chats[i].worktree.clone(),
            terminal: false,
            ..Default::default()
        };
        let k = self.open_chat(tree, a, record, false);
        let entries = self.chats[i].log.entries.clone();
        let forked = &mut self.chats[k];
        forked.log.entries = entries;
        forked.log.dirty = true;
        forked.opening = Some(request);
        // Remembered now: it has a history already.
        vec![self.show_effect(k)]
    }

    /// Send `text` with its attachments in chat `i` now (the session is
    /// ready and free).
    fn send_now(&mut self, i: usize, text: String, att: Vec<Attachment>) {
        let embedded = self.runtimes[self.chats[i].slot]
            .as_ref()
            .is_some_and(|r| r.embedded_context);
        let c = &mut self.chats[i];
        if c.record.title == "New Session" {
            c.record.title = title_of(&text);
        }
        c.record.updated = now();
        let mut shown = text.clone();
        // Pictures and videos as links, shown as thumbnails (D-1137); the
        // rest named.
        let (media, rest): (Vec<&Attachment>, Vec<&Attachment>) = att
            .iter()
            .partition(|a| matches!(a, Attachment::File(p) if media::kind(p).is_some()));
        if !rest.is_empty() {
            let names: Vec<String> = rest.iter().map(|a| a.label()).collect();
            shown = oxide_companion_proto::msg::with_attached(&shown, &names);
        }
        if !media.is_empty() {
            let files: Vec<PathBuf> = media
                .iter()
                .filter_map(|a| match a {
                    Attachment::File(p) => Some(p.clone()),
                    _ => None,
                })
                .collect();
            self.shown_again(&files);
            let links: Vec<String> = files.iter().map(|p| media::link(p)).collect();
            shown.push_str(&format!("\n\n{}", links.join(" ")));
        }
        // A turn the agent began on its own ends as yours starts (D-1114).
        let c = &mut self.chats[i];
        if std::mem::take(&mut c.resumed) {
            c.log.end_turn();
        }
        c.log.push(Entry::User {
            text: shown,
            at: log::now_ms(),
            done: None,
            resumed: false,
        });
        let Some(session) = c.session.clone() else {
            return;
        };
        let mut blocks = vec![json!({ "type": "text", "text": text })];
        blocks.extend(att.iter().map(|a| a.block(embedded)));
        let a = c.slot;
        let turn = self.client(a).map(|cl| cl.prompt_blocks(&session, blocks));
        self.chats[i].turn = turn;
        // Remembered from its first prompt.
        self.keep(i);
    }

    /// `paths` are being shown, perhaps not for the first time
    /// ([`media::shown_again`]). A phone knows a file that has changed by
    /// another id now, so every chat with one is given to it again.
    fn shown_again(&mut self, paths: &[PathBuf]) {
        let changed = media::shown_again(paths);
        if changed.is_empty() {
            return;
        }
        for c in &mut self.chats {
            let has = c.log.entries.iter().any(|e| match e {
                Entry::User { text, .. } => {
                    media::split(text).1.iter().any(|p| changed.contains(p))
                }
                Entry::Media { paths } => paths.iter().any(|p| changed.contains(p)),
                _ => false,
            });
            c.log.dirty |= has;
        }
    }

    /// Chat `i`'s pictures and videos shown over the window, from `path`
    /// on (D-1797942146): every one in its messages, oldest first, each
    /// once, as the phone's gallery has them.
    fn open_gallery(&mut self, tree: &mut WidgetTree, i: usize, path: PathBuf) -> Option<Effect> {
        if !path.exists() {
            return Some(Effect::Notice(format!(
                "{} isn't there any more",
                path.display()
            )));
        }
        let mut items: Vec<PathBuf> = Vec::new();
        for e in &self.chats[i].log.entries {
            let files = match e {
                Entry::User { text, .. } => media::split(text).1,
                Entry::Media { paths } => paths.clone(),
                _ => continue,
            };
            for f in files {
                if !items.contains(&f) {
                    items.push(f);
                }
            }
        }
        let at = match items.iter().position(|p| *p == path) {
            Some(at) => at,
            None => {
                items = vec![path];
                0
            }
        };
        // The gallery reads the files as they are now: so do the thumbnails
        // it opens out of, and the phones.
        self.shown_again(&items);
        let clicks = self.chats[i].clicks.clone();
        let back = tree.focused();
        gallery::Gallery::show(tree, items, at, back, move |act| {
            clicks.borrow_mut().push(ChatClick::Gallery(act))
        });
        None
    }

    /// A chat's clicks, typing, and its pickers and button kept current.
    fn run_chat(&mut self, tree: &mut WidgetTree, i: usize) -> Vec<Effect> {
        let mut out = Vec::new();
        let clicks: Vec<ChatClick> = self.chats[i].clicks.borrow_mut().drain(..).collect();
        let submitted = tree
            .get_mut_quiet::<EditorView>(self.chats[i].composer)
            .is_some_and(|e| e.take_submit());
        let mut actions = clicks;
        if submitted {
            actions.push(ChatClick::Send);
        }
        if tree.focused() == Some(self.chats[i].composer) {
            self.last_chat = Some(self.chats[i].container);
        }
        for click in actions {
            let a = self.chats[i].slot;
            let session = self.chats[i].session.clone();
            match click {
                // Sent now, or queued while the session starts or the agent
                // works (Air's queue, D-261).
                ChatClick::Send => {
                    let composer = self.chats[i].composer;
                    // Still being spoken: once the last words are in.
                    if self.speaking.as_ref().is_some_and(|s| s.target == composer) {
                        out.push(Effect::SendSpoken(composer));
                        continue;
                    }
                    let text = tree
                        .get_mut_quiet::<EditorView>(composer)
                        .map(|e| e.buffer.text())
                        .unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    set_composer(tree, composer, "");
                    let text = text.trim_end().to_string();
                    let att = std::mem::take(&mut self.chats[i].attachments);
                    self.submit(i, text, att);
                    // Sent: back to the end of the log.
                    if let Some(v) = tree.get_mut::<ScrollView>(self.chats[i].scroll) {
                        v.jump_to_end();
                    }
                }
                ChatClick::Voice => {
                    tree.set_focus(Some(self.chats[i].composer));
                    out.push(Effect::VoiceInput);
                }
                ChatClick::Attach => {
                    let f = tree.frame(self.chats[i].add);
                    out.push(Effect::AttachMenu {
                        chat: i,
                        at: (f.x, f.y + f.h + 2.0),
                    });
                }
                ChatClick::RemoveChip(k) => {
                    let c = &mut self.chats[i];
                    if k < c.attachments.len() {
                        c.attachments.remove(k);
                    }
                }
                ChatClick::RemoveQueued(k) => {
                    let c = &mut self.chats[i];
                    if k < c.queued.len() {
                        c.queued.remove(k);
                    }
                }
                ChatClick::PasteFiles(paths) => {
                    for p in paths {
                        self.attach(i, Attachment::File(p));
                    }
                }
                // Saved where the agent can read it, then attached as any
                // file (D-285).
                ChatClick::OpenMedia(path) => out.extend(self.open_gallery(tree, i, path)),
                ChatClick::Gallery(act) => out.extend(gallery_act(act)),
                // Relative to where the session works: its worktree's
                // files, not the checkout's.
                ChatClick::OpenLink(url) => out.extend(open_link(&url, &self.cwd_of(i))),
                ChatClick::PasteImage(png) => match save_pasted_image(&png) {
                    Ok(path) => self.attach(i, Attachment::File(path)),
                    Err(e) => out.push(Effect::Notice(format!("Can't attach the image: {e}"))),
                },
                // Out of the queue into the prompt box with its
                // attachments; anything typed there stays, after it (D-284).
                ChatClick::EditQueued(k) => {
                    if k < self.chats[i].queued.len() {
                        let Queued {
                            text,
                            attachments: att,
                            ..
                        } = self.chats[i].queued.remove(k);
                        let composer = self.chats[i].composer;
                        let typed = tree
                            .get_mut_quiet::<EditorView>(composer)
                            .map(|e| e.buffer.text())
                            .unwrap_or_default();
                        let joined = if typed.trim().is_empty() {
                            text
                        } else {
                            format!("{text}\n\n{typed}")
                        };
                        set_composer(tree, composer, &joined);
                        for a in att {
                            self.attach(i, a);
                        }
                        tree.set_focus(Some(composer));
                    }
                }
                ChatClick::Interrupt(k) => self.send_queued_next(i, k),
                ChatClick::Mention(path) => {
                    let composer = self.chats[i].composer;
                    if let Some(e) = tree.get_mut::<EditorView>(composer)
                        && let Some((range, _)) = mention_at(e)
                    {
                        let at = range.start;
                        e.buffer.apply_edits(vec![(range, String::new())], at);
                    }
                    self.chats[i].mention_dismissed = None;
                    self.attach(i, Attachment::File(path));
                    tree.set_focus(Some(composer));
                }
                ChatClick::StartMention => {
                    let composer = self.chats[i].composer;
                    if let Some(e) = tree.get_mut::<EditorView>(composer) {
                        // A space first unless at a line's start or after one.
                        let caret = e.buffer.caret();
                        let before = (caret > 0)
                            .then(|| e.buffer.rope().char(caret - 1))
                            .filter(|c| !c.is_whitespace());
                        e.buffer.insert(if before.is_some() { " @" } else { "@" });
                    }
                    self.chats[i].mention_dismissed = None;
                    tree.set_focus(Some(composer));
                }
                ChatClick::Complete(name) => {
                    let composer = self.chats[i].composer;
                    set_composer(tree, composer, &format!("/{name} "));
                    tree.set_focus(Some(composer));
                }
                ChatClick::ReviewAll => {
                    let all = self.chats[i]
                        .changes
                        .iter()
                        .map(|ch| (ch.path.clone(), ch.steps.clone()))
                        .collect();
                    out.push(Effect::ReviewAll(all));
                }
                ChatClick::Monitors => {
                    let c = &self.chats[i];
                    let items = panes::monitor_items(&c.monitors);
                    let f = tree.frame(c.pills);
                    out.push(Effect::AssetsMenu {
                        chat: i,
                        at: (f.x, f.y - 4.0 - 28.0 * (items.len() as f32 + 1.0).min(8.0)),
                        items,
                    });
                }
                ChatClick::Assets(refs) => {
                    let c = &self.chats[i];
                    let items = panes::asset_items(&c.assets, refs, &self.root, &self.titles);
                    let f = tree.frame(c.pills);
                    out.push(Effect::AssetsMenu {
                        chat: i,
                        at: (f.x, f.y - 4.0 - 28.0 * (items.len() as f32 + 1.0).min(8.0)),
                        items,
                    });
                }
                ChatClick::Place(k) => out.extend(self.choose_place(i, k)),
                ChatClick::RenameWorktree if self.can_rename_worktree(i) => {
                    let c = &self.chats[i];
                    if let Some(w) = &c.worktree {
                        out.push(Effect::RenameWorktree {
                            chat: c.container,
                            branch: w.tree.branch.clone(),
                        });
                    }
                }
                ChatClick::RenameWorktree => {}
                ChatClick::Accept => out.extend(self.accept(i)),
                // A worktree's changes are git's: asked again. A session's
                // are the agent's edits: those whose file is back as it was
                // before them, or gone again after the agent made it, go
                // (D-292).
                ChatClick::RefreshChanges => {
                    let c = &mut self.chats[i];
                    if c.worktree.is_some() {
                        c.git_asked = u64::MAX;
                    } else {
                        c.changes.retain(|ch| !undone(ch));
                        c.changes_text = changes_text(&c.changes);
                    }
                    c.shown_pane = 0;
                }
                ChatClick::RollbackAll => {
                    let c = &self.chats[i];
                    let n = match (&c.worktree, &c.git) {
                        (Some(_), Some(g)) => g.uncommitted.len() + g.commits.len(),
                        _ => c.changes.len(),
                    };
                    if n > 0 {
                        out.push(Effect::ConfirmRollback {
                            chat: i,
                            path: None,
                            files: n,
                        });
                    }
                }
                ChatClick::TogglePane => {
                    let c = &mut self.chats[i];
                    c.pane_hidden = oxide_ui::kit::widgets::is_pane_visible(tree, c.pane.split);
                    let show = !c.pane_hidden;
                    panes::show_pane(tree, &c.pane, show);
                }
                ChatClick::ChangesMode(last) => {
                    let c = &mut self.chats[i];
                    c.last_turn = last;
                    c.shown_pane = 0;
                }
                // A worktree's file: against its start (D-267).
                ChatClick::ReviewFile(k) if self.chats[i].worktree.is_some() => {
                    let c = &self.chats[i];
                    if let (Some(w), Some(Some(rel))) = (&c.worktree, c.git_rows.get(k)) {
                        let before = oxide_git::worktree::show(&w.tree.path, &w.tree.base, rel)
                            .unwrap_or_default();
                        out.push(Effect::ReviewText {
                            path: w.tree.path.join(rel),
                            before,
                        });
                    }
                }
                ChatClick::ReviewFile(k) => {
                    let c = &self.chats[i];
                    if let Some((path, steps)) =
                        panes::listed(&c.changes, c.last_turn).into_iter().nth(k)
                    {
                        out.push(Effect::Review { path, steps });
                    }
                }
                ChatClick::FileMenu(at) => {
                    let c = &self.chats[i];
                    let node = tree
                        .get_mut_quiet::<TreeView>(c.pane.list)
                        .map(|v| v.selected_node())
                        .filter(|&n| n > 0);
                    if let (Some(n), Some(w)) = (node, &c.worktree) {
                        if let Some(Some(rel)) = c.git_rows.get(n as usize - 1) {
                            out.push(Effect::ChangeMenu {
                                chat: i,
                                path: w.tree.path.join(rel),
                                at,
                            });
                        }
                    } else if let Some(n) = node
                        && let Some((path, _)) = panes::listed(&c.changes, c.last_turn)
                            .into_iter()
                            .nth(n as usize - 1)
                    {
                        out.push(Effect::ChangeMenu { chat: i, path, at });
                    }
                }
                ChatClick::ReviewPath(path) if self.chats[i].worktree.is_some() => {
                    let w = self.chats[i].worktree.clone().unwrap();
                    if let Ok(rel) = path.strip_prefix(&w.tree.path) {
                        let before = oxide_git::worktree::show(&w.tree.path, &w.tree.base, rel)
                            .unwrap_or_default();
                        out.push(Effect::ReviewText {
                            path: path.clone(),
                            before,
                        });
                    }
                }
                ChatClick::ReviewPath(path) => {
                    if let Some(ch) = self.chats[i].changes.iter().find(|ch| ch.path == path) {
                        out.push(Effect::Review {
                            path,
                            steps: ch.steps.clone(),
                        });
                    }
                }
                // A worktree's file back as it started (D-267).
                ChatClick::UndoFile(path) if self.chats[i].worktree.is_some() => {
                    let c = &mut self.chats[i];
                    let w = c.worktree.clone().unwrap();
                    if let Ok(rel) = path.strip_prefix(&w.tree.path)
                        && let Err(e) = oxide_git::worktree::rollback_file(&w.tree, rel)
                    {
                        out.push(Effect::Notice(format!("Can't roll back: {e}")));
                    }
                    c.git_asked = u64::MAX;
                }
                ChatClick::UndoFile(path) => {
                    let c = &mut self.chats[i];
                    if let Some(k) = c.changes.iter().position(|ch| ch.path == path) {
                        let ch = c.changes.remove(k);
                        c.changes_text = changes_text(&c.changes);
                        out.push(Effect::Undo {
                            path: ch.path,
                            steps: ch.steps,
                        });
                    }
                }
                ChatClick::ShowEarlier => self.show_earlier(tree, i),
                ChatClick::MessageMenu(entry, at) => {
                    let c = &self.chats[i];
                    let user = matches!(
                        c.log.entries.get(entry),
                        Some(Entry::User { resumed: false, .. })
                    );
                    out.push(Effect::MessageMenu {
                        chat: i,
                        entry,
                        user,
                        can_fork: c.log.can_fork,
                        at,
                    });
                }
                ChatClick::Message(entry, act) => {
                    let text = match self.chats[i].log.entries.get(entry) {
                        Some(Entry::User { text, .. } | Entry::Agent { text }) => text.clone(),
                        Some(Entry::Summary { text }) if act == MessageAct::Copy => {
                            out.push(Effect::CopyText(text.clone()));
                            continue;
                        }
                        _ => continue,
                    };
                    // Without its pictures' and videos' links (D-1137).
                    let (text, files) = media::split(&text);
                    match act {
                        MessageAct::Copy => out.push(Effect::CopyText(text)),
                        MessageAct::Quote => {
                            let quoted: String = text.lines().map(|l| format!("> {l}\n")).collect();
                            self.insert_text(tree, i, &format!("{quoted}\n"));
                        }
                        MessageAct::Edit => {
                            let composer = self.chats[i].composer;
                            // Without the attachments' line it was sent with;
                            // its pictures and videos attached again.
                            let text = oxide_companion_proto::msg::split_attached(&text).0;
                            set_composer(tree, composer, text);
                            for f in files.into_iter().filter(|f| f.exists()) {
                                self.attach(i, Attachment::File(f));
                            }
                            tree.set_focus(Some(composer));
                        }
                        MessageAct::RunAgain => {
                            let text = oxide_companion_proto::msg::split_attached(&text)
                                .0
                                .to_string();
                            let att = files
                                .into_iter()
                                .filter(|f| f.exists())
                                .map(Attachment::File)
                                .collect();
                            self.submit(i, text, att);
                        }
                        MessageAct::Fork => out.extend(self.fork(tree, i)),
                    }
                }
                ChatClick::SendText(text) => self.submit(i, text, Vec::new()),
                ChatClick::SendWith(text, att) => self.submit(i, text, att),
                ChatClick::ContextMenu => {
                    let f = tree.frame(self.chats[i].meters);
                    out.push(Effect::ContextMenu {
                        chat: i,
                        at: (f.x, f.y - 70.0),
                    });
                }
                ChatClick::JumpToLatest => {
                    let scroll = self.chats[i].scroll;
                    if let Some(v) = tree.get_mut::<ScrollView>(scroll) {
                        v.jump_to_end();
                    }
                    tree.set_needs_layout();
                }
                ChatClick::Fold(key) => {
                    let log = &mut self.chats[i].log;
                    if !log.open.remove(&key) {
                        log.open.insert(key);
                    }
                    log.dirty = true;
                }
                ChatClick::ChangesMenu => {
                    let f = tree.frame(self.chats[i].changes_menu);
                    out.push(Effect::ChangesMenu {
                        chat: i,
                        at: (f.x + f.w - 180.0, f.y + f.h + 2.0),
                    });
                }
                ChatClick::UndoAll if self.chats[i].worktree.is_some() => {
                    let c = &mut self.chats[i];
                    let w = c.worktree.clone().unwrap();
                    if let Err(e) = oxide_git::worktree::rollback_all(&w.tree) {
                        out.push(Effect::Notice(format!("Can't roll back: {e}")));
                    }
                    c.changes.clear();
                    c.changes_text = changes_text(&c.changes);
                    c.git_asked = u64::MAX;
                }
                ChatClick::UndoAll => {
                    let c = &mut self.chats[i];
                    for ch in c.changes.drain(..) {
                        out.push(Effect::Undo {
                            path: ch.path,
                            steps: ch.steps,
                        });
                    }
                    c.changes_text = changes_text(&c.changes);
                }
                ChatClick::Stop => {
                    if let (Some(s), Some(c)) = (&session, self.client(a)) {
                        c.cancel(s);
                    }
                    // A turn the agent began on its own has no prompt to
                    // answer the cancel: it ends here (D-1114).
                    let c = &mut self.chats[i];
                    if c.turn.is_none() && std::mem::take(&mut c.resumed) {
                        c.log.end_turn();
                        c.log.push(Entry::Note {
                            text: "Stopped".into(),
                            error: false,
                        });
                    }
                }
                ChatClick::Permission(k, option, name) => {
                    if let Some(Entry::Permission {
                        id,
                        options,
                        answered,
                        ..
                    }) = self.chats[i].log.entries.get_mut(k)
                        && answered.is_none()
                    {
                        if let Some(c) = self.runtimes[a].as_ref().map(|r| &r.client) {
                            c.respond_permission(id, Some(&option));
                        }
                        // "Allowed: git push", as OpenIDEA keeps it.
                        let kind = options
                            .iter()
                            .find(|o| o.id == option)
                            .map_or("", |o| o.kind.as_str());
                        *answered = Some(if kind.starts_with("reject") {
                            "Rejected".into()
                        } else if kind.starts_with("allow") {
                            "Allowed".into()
                        } else {
                            name
                        });
                        self.chats[i].log.dirty = true;
                    }
                }
                // From the diff the agent reported (it may have written the
                // file itself).
                ChatClick::Review(path, step) => {
                    out.push(Effect::Review {
                        path,
                        steps: vec![step],
                    });
                }
                ChatClick::ReviewFiles(files) => match <[_; 1]>::try_from(files) {
                    Ok([(path, steps)]) => out.push(Effect::Review { path, steps }),
                    Err(files) => out.push(Effect::ReviewAll(files)),
                },
                // Those edits no longer among the session's changes.
                ChatClick::UndoFiles(files) => {
                    let c = &mut self.chats[i];
                    for (path, steps) in files {
                        if let Some(ch) = c.changes.iter_mut().find(|ch| ch.path == path) {
                            for step in &steps {
                                if let Some(k) = ch.steps.iter().position(|s| s == step) {
                                    ch.steps.remove(k);
                                    ch.turns.remove(k);
                                }
                            }
                        }
                        out.push(Effect::Undo { path, steps });
                    }
                    c.changes.retain(|ch| !ch.steps.is_empty());
                    c.changes_text = changes_text(&c.changes);
                }
                // That edit no longer among the session's changes.
                ChatClick::Undo(path, step) => {
                    let c = &mut self.chats[i];
                    if let Some(ch) = c.changes.iter_mut().find(|ch| ch.path == path)
                        && let Some(k) = ch.steps.iter().position(|s| *s == step)
                    {
                        ch.steps.remove(k);
                        ch.turns.remove(k);
                    }
                    c.changes.retain(|ch| !ch.steps.is_empty());
                    c.changes_text = changes_text(&c.changes);
                    out.push(Effect::Undo {
                        path,
                        steps: vec![step],
                    });
                }
                ChatClick::Mode(m) => {
                    let id = self.chats[i]
                        .modes
                        .as_ref()
                        .and_then(|ms| ms.available.get(m))
                        .map(|m| m.id.clone());
                    if let (Some(id), Some(s), Some(c)) = (id, &session, self.client(a)) {
                        c.set_mode(s, &id);
                        if let Some(ms) = self.chats[i].modes.as_mut() {
                            ms.current = id;
                        }
                    }
                }
                ChatClick::Model(m) => {
                    let pick = self.chats[i]
                        .config
                        .iter()
                        .find(|o| o.category.as_deref() == Some("model"))
                        .and_then(|o| Some((o.id.clone(), o.choices.get(m)?.0.clone())));
                    if let (Some((id, value)), Some(s), Some(c)) = (pick, &session, self.client(a))
                    {
                        c.set_config_option(s, &id, &value);
                    }
                }
            }
        }
        self.sync_chat(tree, i);
        out
    }

    /// A chat's pickers, button and status kept current.
    fn sync_chat(&mut self, tree: &mut WidgetTree, i: usize) {
        let can_rename = self.can_rename_worktree(i);
        {
            let can_fork = self.runtimes[self.chats[i].slot]
                .as_ref()
                .is_some_and(|r| r.fork_session);
            let c = &mut self.chats[i];
            if c.log.can_fork != can_fork {
                c.log.can_fork = can_fork;
                c.log.dirty = true;
            }
            let busy = c.working();
            let root = c.home.as_deref().unwrap_or(&self.root);
            c.log.sync(tree, c.doc, &c.clicks, busy, root);
        }
        self.sync_extras(tree, i);
        self.sync_question(tree, i);
        self.sync_plan(tree, i);
        self.sync_around(tree, i);
        self.sync_voice(tree, i);
        let c = &mut self.chats[i];
        let (modes, mode) = match &c.modes {
            Some(m) => (
                m.available
                    .iter()
                    .map(|m| m.name.clone())
                    .collect::<Vec<_>>(),
                m.available
                    .iter()
                    .position(|x| x.id == m.current)
                    .unwrap_or(0),
            ),
            None => (Vec::new(), 0),
        };
        let model_opt = c
            .config
            .iter()
            .find(|o| o.category.as_deref() == Some("model"));
        let (models, model) = match model_opt {
            Some(o) => (
                o.choices.iter().map(|ch| ch.1.clone()).collect::<Vec<_>>(),
                o.choices
                    .iter()
                    .position(|ch| ch.0 == o.current)
                    .unwrap_or(0),
            ),
            None => (Vec::new(), 0),
        };
        let shown = (modes.clone(), mode, models.clone(), model);
        if shown != c.shown {
            for (w, opts, sel) in [(c.mode, modes, mode), (c.model, models, model)] {
                tree.set_hidden(w, opts.is_empty() || c.waveform.is_some());
                if let Some(p) = tree.get_mut::<PopUpButton>(w) {
                    p.set_options(opts);
                    p.set_selected(sel);
                }
            }
            // The mode's padlock: shut where the agent asks first, open
            // where it edits (or does more) on its own (D-272).
            let asks = c
                .modes
                .as_ref()
                .is_some_and(|m| matches!(m.current.as_str(), "default" | "plan"));
            if let Some(p) = tree.get_mut::<PopUpButton>(c.mode) {
                p.set_icon(Some(if asks {
                    oxide_ui::icons::lock().clone()
                } else {
                    oxide_ui::icons::unlock().clone()
                }));
            }
            c.shown = shown;
            tree.set_needs_layout();
        }
        let working = c.working();
        let status = if c.renaming {
            "Renaming worktree…"
        } else if c.preparing {
            "Creating worktree…"
        } else if c.opening.is_some()
            || (c.session.is_none()
                && !c
                    .log
                    .entries
                    .iter()
                    .any(|e| matches!(e, Entry::Note { .. })))
        {
            "Starting…"
        } else {
            // While working, the log's last line says what's going on.
            ""
        };
        if let Some(l) = tree.get_mut_quiet::<Label>(c.status)
            && l.text() != status
        {
            l.set_text(status);
            let f = tree.frame(c.status);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        // The field as tall as its text, two to five rows (D-300).
        if let Some(e) = tree.get_mut_quiet::<EditorView>(c.composer) {
            let rows = e.row_count().clamp(2, 5);
            let line = e.line_height();
            if rows != c.field_rows {
                c.field_rows = rows;
                if let Some(p) = tree.get_mut::<Panel>(c.field) {
                    p.style.size.height = Dimension::length((rows as f32 * line).ceil());
                }
                let f = tree.frame(c.composer_box);
                tree.invalidate(f);
                tree.set_needs_layout();
            }
        }
        // ↑ sends, dimmed with nothing to send (D-273); while it's spoken
        // into, what's still to come counts.
        let nothing = c.attachments.is_empty()
            && c.waveform.is_none()
            && tree
                .get_mut_quiet::<EditorView>(c.composer)
                .is_some_and(|e| {
                    let n = e.buffer.len_chars();
                    n == 0 || (n <= 256 && e.buffer.text().trim().is_empty())
                });
        let changed = tree
            .get_mut_quiet::<FlatButton>(c.send)
            .is_some_and(|b| b.disabled != nothing);
        if changed && let Some(b) = tree.get_mut::<FlatButton>(c.send) {
            b.set_disabled(nothing);
        }
        // ■ stops while a turn runs, beside ↑, which queues then (D-280).
        if tree.is_hidden(c.stop) == working {
            tree.set_hidden(c.stop, !working);
            // What's typed now queues: the placeholder says so.
            if tree
                .get_mut_quiet::<EditorView>(c.composer)
                .is_some_and(|e| {
                    e.set_placeholder(if working { PROMPT_QUEUE } else { PROMPT_IDLE })
                })
            {
                let f = tree.frame(c.composer);
                tree.invalidate(f);
            }
            if let Some(b) = tree.get_mut_quiet::<FlatButton>(c.send) {
                b.set_tip(if working {
                    "Queue (Enter): sent when the agent is done"
                } else {
                    "Send (Enter)"
                });
            }
            let f = tree.frame(c.composer_box);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        // Empty: the composer centred, Air's new session; else the header
        // over the transcript and the composer at the bottom.
        let loading = c.loading && !c.stopped;
        let empty = c.log.is_empty() && c.queued.is_empty() && !loading;
        // Loading: the skeleton in the transcript's place, the replay
        // shown whole once it's in (D-321).
        if tree.is_hidden(c.skeleton) == loading {
            tree.set_hidden(c.skeleton, !loading);
            tree.set_hidden(c.scroll, loading || empty);
            tree.set_hidden(c.log_area, loading || empty);
            let f = tree.frame(c.container);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        let focused = tree.focused() == Some(c.composer);
        if c.shown_layout != Some((empty, focused)) {
            if c.shown_layout.is_none_or(|(e, _)| e != empty) {
                for w in [c.header, c.divider] {
                    tree.set_hidden(w, empty);
                }
                tree.set_hidden(c.scroll, empty || loading);
                tree.set_hidden(c.log_area, empty || loading);
                for w in [c.spaces[0], c.spaces[1], c.context_row] {
                    tree.set_hidden(w, !empty);
                }
                if let Some(p) = tree.get_mut::<Panel>(c.dock) {
                    // Empty: Air's narrower centred prompt; else the log's
                    // column (D-271).
                    p.style.max_size.width =
                        LengthPercentageAuto::length(if empty { 640.0 } else { LOG_WIDTH });
                }
                tree.set_needs_layout();
            }
            // A control's focus border, eased (D-276).
            if let Some(p) = tree.get_mut_quiet::<Panel>(c.composer_box) {
                p.set_focus_shown(focused);
            }
            let f = tree.frame(c.composer_box);
            tree.invalidate(f);
            c.shown_layout = Some((empty, focused));
        }
        let branch = c
            .worktree
            .as_ref()
            .map(|w| Some(w.tree.branch.clone()))
            .unwrap_or_else(|| match &c.home {
                // Another project's (D-1084): its branch.
                Some(h) => self.home_branches.get(h).cloned().flatten(),
                None => self.branch.clone(),
            });
        // Where a new session works: Local or New Worktree (in a
        // repository; D-267), Air's picker above the prompt.
        let place = usize::from(c.worktree.is_some() || c.preparing);
        if let Some(p) = tree.get_mut_quiet::<PopUpButton>(c.place)
            && p.selected() != place
        {
            tree.get_mut::<PopUpButton>(c.place)
                .unwrap()
                .set_selected(place);
        }
        // Another project's session works in its project (D-1084): its
        // worktrees are made from its own window.
        let no_place = self.branch.is_none() || self.no_worktrees || c.home.is_some();
        if tree.is_hidden(c.place) != no_place {
            tree.set_hidden(c.place, no_place);
            tree.set_needs_layout();
        }
        if tree.is_hidden(c.rename_place) == can_rename {
            tree.set_hidden(c.rename_place, !can_rename);
            tree.set_needs_layout();
        }
        if c.shown_branch != branch {
            c.shown_branch = branch.clone();
            let b = branch.unwrap_or_default();
            if let Some(l) = tree.get_mut::<Label>(c.branch_label) {
                l.set_text(b.clone());
            }
            if let Some(l) = tree.get_mut::<Label>(c.below_branch) {
                l.set_text(b.clone());
            }
            if let Some(row) = tree.parent(c.below_branch) {
                tree.set_hidden(row, b.is_empty());
            }
            // Its icon with it.
            if let Some(&row) = tree.children(c.header).get(1) {
                tree.set_hidden(row, b.is_empty());
            }
            tree.set_needs_layout();
        }
    }

    /// The queue, the chips, the slash hints, the changes bar and the
    /// context used: each rebuilt only when what it shows changed.
    fn sync_extras(&mut self, tree: &mut WidgetTree, i: usize) {
        let c = &mut self.chats[i];
        // Each prompt's first line whole: its label cuts it with "…" only
        // where the row's buttons begin (D-295).
        let mut queue: Vec<String> = c
            .queued
            .iter()
            .map(|q| {
                let line = q
                    .text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim();
                match q.attachments.len() {
                    0 => line.to_string(),
                    n => format!("{line} (+{n})"),
                }
            })
            .collect();
        // Interrupt shows while the agent works (D-279).
        let working = c.working();
        if !queue.is_empty() {
            queue.push(format!("working:{working}"));
        }
        if queue != c.shown_extra.0 {
            rebuild(tree, c.queue_box, |tree, parent| {
                for (k, q) in queue.iter().take(queue.len().saturating_sub(1)).enumerate() {
                    // On a slight tint, as a card (D-279).
                    let row = tree.add_child(
                        parent,
                        Panel::new(Style {
                            flex_shrink: 0.0,
                            padding: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentage::length(10.0),
                                right: LengthPercentage::length(4.0),
                                top: LengthPercentage::length(3.0),
                                bottom: LengthPercentage::length(3.0),
                            },
                            ..row_style(6.0)
                        })
                        .background(QUEUED_BG)
                        .rounded(6.0),
                    );
                    // A clock rather than the word (D-294); it still says
                    // "Queued" on hover and to accessibility.
                    tree.add_child(
                        row,
                        LabeledIcon {
                            icon: oxide_ui::icons::queued().clone(),
                            name: "Queued",
                        },
                    );
                    tree.add_child(row, Label::new(q.clone()).color(theme::UI_TEXT).elide());
                    tree.add_child(row, Panel::new(spacer()));
                    // Edit, Interrupt (↑, while it works) and remove, as
                    // icons (D-284), side by side in one bar (D-296).
                    let mut icons = vec![(oxide_ui::icons::edit().clone(), "Edit".to_string())];
                    if working {
                        icons.push((
                            oxide_ui::icons::arrow_up().clone(),
                            "Interrupt: stop the agent and send this now".into(),
                        ));
                    }
                    icons.push((
                        oxide_ui::icons::close_small().clone(),
                        "Remove from the queue".into(),
                    ));
                    let cl = c.clicks.clone();
                    tree.add_child(
                        row,
                        IconBar::new(icons).on_click(move |_, b| {
                            cl.borrow_mut().push(match (b, working) {
                                (0, _) => ChatClick::EditQueued(k),
                                (1, true) => ChatClick::Interrupt(k),
                                _ => ChatClick::RemoveQueued(k),
                            })
                        }),
                    );
                }
            });
            c.shown_extra.0 = queue;
        }
        let chips: Vec<String> = c.attachments.iter().map(Attachment::label).collect();
        if chips != c.shown_extra.1 {
            rebuild(tree, c.chips, |tree, parent| {
                // A chip: the name on a rounded tint, then remove.
                for (k, label) in chips.iter().enumerate() {
                    let chip = tree.add_child(
                        parent,
                        Panel::new(Style {
                            padding: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentage::length(8.0),
                                right: LengthPercentage::length(0.0),
                                top: LengthPercentage::length(0.0),
                                bottom: LengthPercentage::length(0.0),
                            },
                            ..row_style(2.0)
                        })
                        .background(oxide_ui::theme::FILL)
                        .rounded(6.0),
                    );
                    tree.add_child(chip, Label::new(label.clone()).color(theme::UI_TEXT));
                    let cl = c.clicks.clone();
                    tree.add_child(
                        chip,
                        remove_button("Remove", move || {
                            cl.borrow_mut().push(ChatClick::RemoveChip(k))
                        }),
                    );
                }
            });
            c.shown_extra.1 = chips;
        }
        // Slash commands matching what's typed (`/` and no space yet): a
        // lookup under the prompt's line (above it where there's no room),
        // as Air's (D-270, D-275).
        let typed = tree
            .get_mut_quiet::<EditorView>(c.composer)
            .filter(|e| e.buffer.len_chars() <= 64)
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        let focused = tree.focused() == Some(c.composer);
        let hints = slash_matches(&c.commands, &typed);
        // Closed by Escape or a click elsewhere: away until the text changes.
        if let Some((popup, _)) = c.hint_popup
            && !tree.is_overlay(popup)
        {
            c.hint_popup = None;
            c.hint_dismissed = Some(typed.clone());
            c.shown_extra.2.clear();
        }
        if c.hint_dismissed.as_ref().is_some_and(|d| *d != typed) {
            c.hint_dismissed = None;
        }
        let show = focused && !hints.is_empty() && c.hint_dismissed.is_none();
        if !show {
            if let Some((popup, _)) = c.hint_popup.take() {
                tree.close_overlay(popup);
            }
            c.shown_extra.2.clear();
        } else if hints != c.shown_extra.2 || c.hint_popup.is_none() {
            let items: Vec<PopupItem> = hints
                .iter()
                .map(|h| PopupItem {
                    label: format!("/{}", h.name),
                    hint: h.hint.clone(),
                    // Set off from the name (the list puts it right after).
                    label_detail: format!("  {}", one_line(&h.description, 200)),
                    ..Default::default()
                })
                .collect();
            *c.hint_names.borrow_mut() = hints.iter().map(|h| h.name.clone()).collect();
            // Under the prompt's first line, its rows' text under the
            // prompt's.
            let f = tree.frame(c.composer);
            let anchor = Rect::new(f.x - 8.0, f.y, f.w, 20.0);
            match c.hint_popup {
                Some((popup, list)) => {
                    if let Some(l) = tree.get_mut::<PopupList>(list) {
                        l.set_items(items, 0);
                        l.set_selected(0);
                    }
                    tree.move_overlay(popup, anchor);
                }
                None => {
                    let popup = tree.show_overlay(
                        Popup::default(),
                        anchor,
                        OverlayOptions {
                            placement: Placement::Below,
                            gap: 6.0,
                            takes_keys_first: true,
                            dismiss_on_outside_click: true,
                            window: Default::default(),
                        },
                    );
                    let head = tree.add_child(popup, Panel::new(pad_style(4.0, 8.0, 4.0)));
                    tree.add_child(head, Label::new("Commands").color(theme::UI_TEXT_SECONDARY));
                    let (names, clicks) = (c.hint_names.clone(), c.clicks.clone());
                    let mut list = PopupList::new(items, 0)
                        .ui_font()
                        .max_rows(10)
                        .max_width(560.0)
                        .colors(theme::UI_TEXT, theme::UI_TEXT_SECONDARY)
                        .on_accept(move |_, i| {
                            if let Some(n) = names.borrow().get(i) {
                                clicks.borrow_mut().push(ChatClick::Complete(n.clone()));
                            }
                        });
                    list.overlay = Some(popup);
                    let list = tree.add_child(popup, list);
                    let foot = tree.add_child(
                        popup,
                        Panel::new(Style {
                            gap: oxide_ui::kit::taffy::Size {
                                width: LengthPercentage::length(4.0),
                                height: LengthPercentage::length(0.0),
                            },
                            align_items: AlignItems::CENTER,
                            ..pad_style(8.0, 8.0, 4.0)
                        }),
                    );
                    for (i, (keys, what)) in [
                        (&["\u{2191}", "\u{2193}"][..], "Navigate"),
                        (&["\u{21b5}"][..], "Insert"),
                        (&["esc"][..], "Close"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        for k in keys {
                            keycap(tree, foot, k);
                        }
                        tree.add_child(foot, Label::new(what).color(theme::UI_TEXT_SECONDARY));
                        if i < 2 {
                            // Apart from the next key.
                            tree.add_child(
                                foot,
                                Panel::new(Style {
                                    size: oxide_ui::kit::taffy::Size {
                                        width: Dimension::length(10.0),
                                        height: Dimension::auto(),
                                    },
                                    ..Default::default()
                                }),
                            );
                        }
                    }
                    c.hint_popup = Some((popup, list));
                }
            }
            c.shown_extra.2 = hints;
        }
        // `@` and what's typed after it: project files in a lookup under
        // the prompt's line, the open ones first (D-287). Escape or a
        // click elsewhere puts it away until the token changes.
        let token = if focused {
            tree.get_mut_quiet::<EditorView>(c.composer)
                .and_then(|e| mention_at(e))
                .map(|(_, q)| q)
        } else {
            None
        };
        if let Some((popup, _)) = c.mention_popup
            && !tree.is_overlay(popup)
        {
            c.mention_popup = None;
            c.mention_dismissed = token.clone();
            c.shown_mentions.clear();
        }
        if c.mention_dismissed.is_some() && c.mention_dismissed != token {
            c.mention_dismissed = None;
        }
        let files: Vec<PathBuf> = match &token {
            Some(q) if c.mention_dismissed.is_none() => {
                let lower = q.to_lowercase();
                // Another project's session (D-1084): its project's files
                // open in editors (the file index is this project's).
                let home = c.home.clone();
                let open = self.open_files.iter().filter(|p| {
                    home.as_ref().is_none_or(|h| p.starts_with(h))
                        && (lower.is_empty()
                            || p.file_name().is_some_and(|n| {
                                n.to_string_lossy().to_lowercase().contains(&lower)
                            }))
                });
                let limit = if home.is_some() { 20 } else { 5 };
                let mut out: Vec<PathBuf> = open.take(limit).cloned().collect();
                if let Some(m) = self.file_matcher.as_ref().filter(|_| home.is_none()) {
                    for p in m(q, 20) {
                        if !out.contains(&p) {
                            out.push(p);
                        }
                    }
                }
                out.truncate(20);
                out
            }
            _ => Vec::new(),
        };
        if files.is_empty() {
            if let Some((popup, _)) = c.mention_popup.take() {
                tree.close_overlay(popup);
            }
            c.shown_mentions.clear();
        } else if files != c.shown_mentions || c.mention_popup.is_none() {
            let root = c.home.clone().unwrap_or_else(|| self.root.clone());
            let items: Vec<PopupItem> = files
                .iter()
                .map(|p| {
                    let rel = p.strip_prefix(&root).unwrap_or(p);
                    let name = rel
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    let dir = rel
                        .parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    PopupItem {
                        label: name,
                        label_detail: if dir.is_empty() {
                            String::new()
                        } else {
                            format!("  {dir}")
                        },
                        ..Default::default()
                    }
                })
                .collect();
            *c.mention_paths.borrow_mut() = files.clone();
            let f = tree.frame(c.composer);
            let anchor = Rect::new(f.x - 8.0, f.y, f.w, 20.0);
            match c.mention_popup {
                Some((popup, list)) => {
                    if let Some(l) = tree.get_mut::<PopupList>(list) {
                        l.set_items(items, 0);
                        l.set_selected(0);
                    }
                    tree.move_overlay(popup, anchor);
                }
                None => {
                    let popup = tree.show_overlay(
                        Popup::default(),
                        anchor,
                        OverlayOptions {
                            placement: Placement::Below,
                            gap: 6.0,
                            takes_keys_first: true,
                            dismiss_on_outside_click: true,
                            window: Default::default(),
                        },
                    );
                    let head = tree.add_child(popup, Panel::new(pad_style(4.0, 8.0, 4.0)));
                    tree.add_child(head, Label::new("Files").color(theme::UI_TEXT_SECONDARY));
                    let (paths, clicks) = (c.mention_paths.clone(), c.clicks.clone());
                    let mut list = PopupList::new(items, 0)
                        .ui_font()
                        .max_rows(10)
                        .max_width(560.0)
                        .colors(theme::UI_TEXT, theme::UI_TEXT_SECONDARY)
                        .on_accept(move |_, i| {
                            if let Some(p) = paths.borrow().get(i) {
                                clicks.borrow_mut().push(ChatClick::Mention(p.clone()));
                            }
                        });
                    list.overlay = Some(popup);
                    let list = tree.add_child(popup, list);
                    c.mention_popup = Some((popup, list));
                }
            }
            c.shown_mentions = files;
        }
        if c.changes_text != c.shown_extra.3 {
            let none = c.changes.is_empty();
            tree.set_hidden(c.review, none);
            tree.set_hidden(c.changes_menu, none);
            let (_, added, removed) = changes_counts(&c.changes);
            if let Some(b) = tree.get_mut::<FlatButton>(c.review) {
                b.set_runs(vec![
                    ("Review Code".into(), theme::UI_TEXT.into()),
                    (format!("+{added}"), ADDED.into()),
                    (format!("\u{2212}{removed}"), REMOVED.into()),
                ]);
            }
            c.shown_extra.3 = c.changes_text.clone();
            tree.set_needs_layout();
        }
    }

    /// The meters, the pills and the Changes sidebar kept current (D-264).
    fn sync_around(&mut self, tree: &mut WidgetTree, i: usize) {
        let limits = self.limits[self.chats[i].agent].clone();
        let root = self.root_of(i).to_path_buf();
        let c = &mut self.chats[i];
        let m = panes::meters(c.usage, limits.as_ref(), c.cost.as_ref(), c.log.work_ms());
        let shown: Vec<String> = m
            .iter()
            .map(|x| format!("{}{}{:?}{}", x.0, x.2, x.1, x.3))
            .collect();
        // The same meters with new readings (the time worked ticks every
        // second while the agent works): updated in place, so a tooltip
        // showing for one stays where it is (D-278).
        let existing = tree.children(c.meters).to_vec();
        let in_place = shown != c.shown_meters
            && existing.len() == m.len()
            && existing.iter().enumerate().all(|(k, &w)| {
                tree.get_mut_quiet::<panes::Meter>(w)
                    .is_some_and(|x| x.clickable() == (k == 0 && c.usage.is_some()))
            });
        if in_place {
            for (&w, (label, fraction, value, what)) in existing.iter().zip(&m) {
                let changed = tree
                    .get_mut_quiet::<panes::Meter>(w)
                    .is_some_and(|x| x.set(label, *fraction, value, what));
                if changed {
                    let f = tree.frame(w);
                    tree.invalidate(f);
                }
            }
            c.shown_meters = shown;
            tree.set_needs_layout();
        } else if shown != c.shown_meters {
            for w in existing {
                tree.remove(w);
            }
            for (k, (label, fraction, value, what)) in m.iter().enumerate() {
                let mut meter = panes::Meter::new(label, *fraction, value, what);
                // The context meter: its usage or Compact (D-265).
                if k == 0 && c.usage.is_some() {
                    let cl = c.clicks.clone();
                    meter = meter.on_click(move || cl.borrow_mut().push(ChatClick::ContextMenu));
                }
                tree.add_child(c.meters, meter);
            }
            c.shown_meters = shown;
            tree.set_needs_layout();
        }
        // Monitors that timed out go; a frame comes when the next does.
        // Only when the list changed or one is due (D-367: not each frame).
        let mut pills = false;
        if c.monitors_dirty
            || c.monitors_wake
                .is_some_and(|w| w <= std::time::Instant::now())
        {
            let now = std::time::Instant::now();
            c.monitors_dirty = false;
            c.monitors.retain(|m| m.expires.is_none_or(|e| e > now));
            let next = c.monitors.iter().filter_map(|m| m.expires).min();
            if next != c.monitors_wake {
                c.monitors_wake = next;
                if let Some(at) = next {
                    let f = tree.frame(c.pills);
                    tree.invalidate_at(f, at);
                }
            }
            pills = true;
        }
        if c.assets_seen != c.log.version {
            c.assets_seen = c.log.version;
            let assets = log::assets(&c.log.entries, &root);
            if assets != c.assets {
                c.assets = assets;
                pills = true;
            }
            // Titles for new references, ten at a time, off the UI thread.
            let wanted: Vec<String> = c
                .assets
                .iter()
                .filter_map(|a| match a {
                    log::Asset::Reference { url, .. } if !self.titles.contains_key(url) => {
                        Some(url.clone())
                    }
                    _ => None,
                })
                .take(10)
                .collect();
            if !wanted.is_empty() {
                if self.title_sender.is_none() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.title_sender = Some(tx);
                    self.title_answers = Some(rx);
                }
                for url in &wanted {
                    self.titles.insert(url.clone(), None);
                }
                if let Some(tx) = self.title_sender.clone() {
                    let wake = self.wake.clone();
                    std::thread::spawn(move || {
                        for url in wanted {
                            let t = oxide_git::forge::item(&url)
                                .and_then(|item| oxide_git::forge::title(&item));
                            if tx.send((url, t)).is_err() {
                                return;
                            }
                        }
                        if let Some(w) = wake {
                            w();
                        }
                    });
                }
            }
        }
        let c = &mut self.chats[i];
        if pills {
            panes::sync_pills(tree, c.pills, &c.assets, c.monitors.len(), &c.clicks);
        }
        // Jump to Latest while scrolled away from the end; earlier rows
        // when scrolled to the top (D-265).
        let (at_end, top) = tree
            .get_mut_quiet::<ScrollView>(c.scroll)
            .map_or((true, false), |v| (v.is_at_end(), v.offset().1 < 60.0));
        // It fades in and out (D-536), and gives up its room once faded
        // out (each frame while it fades redraws, so this sees the end).
        if tree
            .get_mut_quiet::<oxide_ui::kit::widgets::Fade>(c.jump)
            .is_some_and(|f| f.is_shown() == at_end)
            && let Some(f) = tree.get_mut::<oxide_ui::kit::widgets::Fade>(c.jump)
        {
            f.set_shown(!at_end);
        }
        let gone = at_end
            && tree
                .get_mut_quiet::<oxide_ui::kit::widgets::Fade>(c.jump)
                .is_none_or(|f| f.is_faded_out());
        if tree.is_hidden(c.jump) != gone {
            tree.set_hidden(c.jump, gone);
            tree.set_needs_layout();
        }
        let pills_empty = tree.is_hidden(c.pills);
        if tree.is_hidden(c.pill_row) != (pills_empty && gone) {
            tree.set_hidden(c.pill_row, pills_empty && gone);
            tree.set_needs_layout();
        }
        if top && !at_end && c.log.has_earlier() {
            self.show_earlier(tree, i);
        }
        let c = &mut self.chats[i];
        // A worktree's sidebar is git's (D-267): asked again off the UI
        // thread whenever the log moved on.
        if let Some(w) = c.worktree.clone() {
            if !c.git_busy && c.git_asked != c.log.version {
                c.git_asked = c.log.version;
                c.git_busy = true;
                let (chat, tree_of) = (c.container, w.tree.clone());
                self.spawn_job(move || Job::Changes {
                    chat,
                    changes: oxide_git::worktree::changes(&tree_of),
                });
            }
            let c = &mut self.chats[i];
            // Never 0 (asked again: rebuilt).
            let sig = (c.git_rev << 1) | 1;
            if sig != c.shown_pane {
                c.shown_pane = sig;
                let empty = oxide_git::worktree::Changes::default();
                let g = c.git.as_ref().unwrap_or(&empty);
                c.git_rows = panes::sync_git(tree, &c.pane, g, &w, &c.clicks);
                let any = !g.uncommitted.is_empty() || !g.commits.is_empty();
                if !c.pane_hidden {
                    panes::show_pane(tree, &c.pane, any);
                }
            }
            return;
        }
        // The sidebar: shown once there are changes, unless you hid it.
        let files = panes::listed(&c.changes, c.last_turn);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(c.last_turn, c.changes.len(), &c.changes_text), &mut h);
        for (p, steps) in &files {
            std::hash::Hash::hash(&(p, steps.len()), &mut h);
        }
        let sig = std::hash::Hasher::finish(&h) | 1;
        if sig != c.shown_pane {
            c.shown_pane = sig;
            panes::sync_changes(
                tree,
                &c.pane,
                &files,
                c.changes.len(),
                c.last_turn,
                &root,
                &c.clicks,
            );
            if !c.pane_hidden {
                panes::show_pane(tree, &c.pane, !c.changes.is_empty());
            }
        }
    }

    /// Answer an agent's file request (from the workbench): the text read,
    /// or what it was before a write (`Ok(None)`: a new file), or why not.
    pub fn answer(&mut self, effect: &Effect, result: Result<Option<String>, String>) {
        match effect {
            Effect::Read { agent, id, .. } => {
                if let Some(c) = self.client(*agent) {
                    match result {
                        Ok(text) => c.respond(id, json!({ "content": text.unwrap_or_default() })),
                        Err(e) => c.respond_error(id, &e),
                    }
                }
            }
            Effect::Write {
                agent,
                id,
                chat,
                path,
                ..
            } => {
                if let Some(c) = self.client(*agent) {
                    match &result {
                        Ok(_) => c.respond(id, json!({})),
                        Err(e) => c.respond_error(id, e),
                    }
                }
                // Among the session's changes, for Review and Undo.
                if let (Ok(before), Some(i)) = (result, chat)
                    && let Some(chat) = self.chats.get_mut(*i)
                    && let Effect::Write { content, .. } = effect
                {
                    add_step(chat, path, (before, content.clone()));
                }
            }
            _ => {}
        }
    }

    /// The panel: New Session's icon (the default agent's), then the
    /// project and its sessions, newest first, each with its agent's icon
    /// and how long ago.
    fn sync_panel(&mut self, tree: &mut WidgetTree) {
        let Some((_, list)) = *self.panel.borrow() else {
            return;
        };
        if !self.panel_dirty {
            return;
        }
        self.panel_dirty = false;
        let icon = self
            .default_agent()
            .and_then(|a| self.agents[a].icon.clone())
            .unwrap_or_else(|| oxide_ui::icons::tool_window_agents().clone());
        if let Some(b) = *self.new_button.borrow()
            && let Some(w) = tree.get_mut::<oxide_ui::kit::widgets::Button>(b)
        {
            w.set_icon(Some(icon));
        }
        let mut b = PanelTree::default();
        // This project, then each other recent one with sessions
        // (D-1077), as Air lists every project's.
        let name = |root: &Path| {
            root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let here = b.project(
            &name(&self.root),
            "Opened as project",
            PanelRow::Project(None),
        );
        let sparkle = oxide_ui::icons::tool_window_agents().clone();
        // A session's state while it's open (D-474), here or in another
        // window (D-1084), on its icon (D-1039); its subagents while it's
        // open here, each under the session or the subagent that
        // launched it.
        let state_of = |home: Option<&Path>, id: &str| -> ChatState {
            if id.is_empty() {
                return ChatState::Idle;
            }
            let here = self
                .shown_states
                .iter()
                .find(|(h, i, _)| h.as_deref() == home && i == id)
                .map(|(_, _, s)| *s);
            here.or_else(|| {
                let alive = self.alive.as_ref()?;
                sessions::open_elsewhere(alive, home.unwrap_or(&self.root), id).map(|o| o.1)
            })
            .unwrap_or(ChatState::Idle)
        };
        let add_subs = |b: &mut PanelTree, n: u32, home: Option<&Path>, id: &str, busy: bool| {
            let open = self
                .chats
                .iter()
                .zip(&self.shown_subs)
                .find(|(c, s)| !id.is_empty() && c.home.as_deref() == home && s.0 == id);
            let Some((_, (_, chat, subs))) = open else {
                return;
            };
            b.open_sessions.push(n);
            // The node at each depth so far: the session's, then the
            // latest subagent's at each.
            let mut path = vec![n];
            for sub in subs {
                let d = sub.depth as usize;
                path.truncate(d);
                let Some(&parent) = path.last() else { continue };
                // Working: a spinner; failed: the error icon; done: a
                // check (D-1039).
                let (icon, state) = if sub.failed {
                    (oxide_ui::icons::status_error(), "Failed")
                } else if sub.running && busy {
                    (&sparkle, "Working")
                } else if sub.running {
                    (&sparkle, "")
                } else {
                    (oxide_ui::icons::actions_checked(), "Done")
                };
                let k = b.node(
                    parent,
                    &sub.title,
                    Some(icon.clone()),
                    PanelRow::Subagent {
                        chat: *chat,
                        launch: sub.launch.clone(),
                    },
                );
                b.states[k as usize] = (!state.is_empty()).then(|| NodeState {
                    spinning: state == "Working",
                    dot: None,
                    text: state.into(),
                });
                // Open, the subagents it launches show (once it has).
                b.open_sessions.push(k);
                path.push(k);
            }
        };
        for r in self.sorted_records() {
            let state = state_of(None, &r.id);
            let n = b.session(
                here,
                &r,
                self.agent_icon(&r.agent),
                PanelRow::Session(r.id.clone()),
            );
            b.states[n as usize] = state.node_state();
            add_subs(&mut b, n, None, &r.id, state != ChatState::Idle);
            // The files it changed (D-1077), from the folder it works in.
            let base = r
                .worktree
                .as_ref()
                .map_or(self.root.as_path(), |w| w.cwd.as_path());
            for f in &r.files {
                b.file(n, f, base, self.icon_for.as_deref(), None, &r.id);
            }
        }
        for (root, records) in &self.others {
            let p = b.project(
                &name(root),
                &sessions::shown_path(root),
                PanelRow::Project(Some(root.clone())),
            );
            for r in records {
                let state = state_of(Some(root), &r.id);
                let n = b.session(
                    p,
                    r,
                    self.agent_icon(&r.agent),
                    PanelRow::Other {
                        root: root.clone(),
                        id: r.id.clone(),
                    },
                );
                b.states[n as usize] = state.node_state();
                add_subs(&mut b, n, Some(root), &r.id, state != ChatState::Idle);
                let base = r
                    .worktree
                    .as_ref()
                    .map_or(root.as_path(), |w| w.cwd.as_path());
                for f in &r.files {
                    b.file(n, f, base, self.icon_for.as_deref(), Some(root), &r.id);
                }
            }
        }
        // Projects and open sessions open by themselves the first time
        // they're listed; after that they stay as you leave them.
        let mut open_now: Vec<u32> = Vec::new();
        for n in b.projects.iter().chain(&b.open_sessions) {
            // Not until it has something to show.
            if b.nodes[*n as usize].children.is_empty() {
                continue;
            }
            let key = b.key(*n);
            if self.opened_once.insert(key) {
                open_now.push(*n);
            }
        }
        let old = std::mem::replace(&mut self.panel_rows, b.rows);
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            let was = v.row_selection();
            // Not rooted at the project's folder: the workbench takes a
            // tree rooted there for a Project view (and mounts Scratches
            // and Consoles in it). Its rows are named and opened by node.
            v.set_hide_root(true);
            v.set_tree(FileTree {
                root: PathBuf::new(),
                nodes: b.nodes,
                mounts: Vec::new(),
            });
            v.set_node_icons(b.icons);
            v.set_node_spans(b.spans);
            v.set_node_states(b.states);
            v.set_node_tiles(b.tiles);
            v.set_node_details(b.details);
            v.set_node_detail_colors(b.colors);
            for n in open_now {
                v.expand_node(n);
            }
            // The same sessions stay selected as the list changes under
            // them: by what the rows are, as sessions' titles repeat.
            let now = |n: u32| {
                let row = old.get(n as usize)?;
                Some(self.panel_rows.iter().position(|r| r == row)? as u32)
            };
            let mut others: Vec<u32> = was.others.into_iter().filter_map(now).collect();
            // The main one gone: another selected takes its place, never a
            // row that wasn't selected.
            let main = now(was.main).or_else(|| others.pop());
            if let Some(main) = main {
                v.set_row_selection(RowSelection {
                    main,
                    others,
                    anchor: was.anchor.and_then(now),
                });
            }
        }
        tree.set_needs_layout();
    }

    /// An agent's icon by its id.
    fn agent_icon(&self, id: &str) -> Option<Icon> {
        self.agents
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.icon.clone())
    }
}

/// Agent Sessions' tree as it's built: its nodes and, by node, what each
/// row is and how it shows.
#[derive(Default)]
struct PanelTree {
    nodes: Vec<Node>,
    rows: Vec<PanelRow>,
    details: Vec<Option<Vec<String>>>,
    colors: Vec<Option<Vec<Option<oxide_ui::theme::Paint>>>>,
    icons: Vec<Option<Icon>>,
    states: Vec<Option<NodeState>>,
    tiles: Vec<Option<oxide_ui::tree::NodeTile>>,
    spans: Vec<Option<oxide_ui::tree::NodeSpans>>,
    /// The projects' nodes, and open sessions'.
    projects: Vec<u32>,
    open_sessions: Vec<u32>,
}

impl PanelTree {
    /// A node under `parent` (the root, hidden, made first).
    fn node(&mut self, parent: u32, name: &str, icon: Option<Icon>, row: PanelRow) -> u32 {
        if self.nodes.is_empty() {
            self.nodes.push(root_node(Vec::new()));
            self.rows.push(PanelRow::Root);
            self.details.push(None);
            self.colors.push(None);
            self.icons.push(None);
            self.states.push(None);
            self.tiles.push(None);
            self.spans.push(None);
        }
        let n = self.nodes.len() as u32;
        // One below its parent's, the hidden root's (0) included: the
        // list draws each row a level shallower with the root hidden, so
        // projects are at 1 and their sessions, at 2, are indented.
        let depth = self.nodes[parent as usize].depth + 1;
        self.nodes[parent as usize].children.push(n);
        self.nodes[parent as usize].is_dir = true;
        self.nodes.push(Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir: false,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        self.rows.push(row);
        self.details.push(None);
        self.colors.push(None);
        self.icons.push(icon);
        self.states.push(None);
        self.tiles.push(None);
        self.spans.push(None);
        n
    }

    /// A project: its tile (its initials on its colour, as the title
    /// bar's project picker shows it), its name in bold, then `detail`
    /// (where it is, or that it's this window's).
    fn project(&mut self, name: &str, detail: &str, row: PanelRow) -> u32 {
        let text = format!("{name}  {detail}");
        let n = self.node(0, &text, Some(oxide_ui::icons::folder().clone()), row);
        self.nodes[n as usize].is_dir = true;
        self.tiles[n as usize] = Some(oxide_ui::tree::NodeTile {
            text: crate::welcome::recent::initials(name),
            fill: theme::PROJECT_ICONS[crate::welcome::recent::colour_index(name)].into(),
        });
        self.spans[n as usize] = Some(vec![
            (
                0..name.len(),
                oxide_render::SpanStyle {
                    color: theme::UI_TEXT.get(),
                    bold: true,
                    ..Default::default()
                },
            ),
            (
                name.len()..text.len(),
                oxide_render::SpanStyle {
                    color: theme::UI_TEXT_SECONDARY.get(),
                    ..Default::default()
                },
            ),
        ]);
        self.projects.push(n);
        n
    }

    /// A session: its agent's icon, its title, how long ago (at the
    /// right, the files' second column).
    fn session(&mut self, project: u32, r: &Record, icon: Option<Icon>, row: PanelRow) -> u32 {
        let n = self.node(project, &r.title, icon, row);
        self.details[n as usize] = Some(vec![String::new(), ago(r.updated)]);
        n
    }

    /// A file a session changed: its name, the folder it's in from
    /// `base` (muted), lines added and removed at the right.
    fn file(
        &mut self,
        session: u32,
        f: &Touched,
        base: &Path,
        icon_for: Option<&dyn Fn(&str) -> Icon>,
        root: Option<&PathBuf>,
        id: &str,
    ) {
        let name = f.path.file_name().map_or_else(
            || f.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let dir = f
            .path
            .parent()
            .map(|d| d.strip_prefix(base).unwrap_or(d).display().to_string())
            .unwrap_or_default();
        let text = if dir.is_empty() {
            name.clone()
        } else {
            format!("{name}  {dir}")
        };
        let icon = icon_for.map_or_else(|| oxide_ui::icons::doc_edit().clone(), |f| f(&name));
        let n = self.node(
            session,
            &text,
            Some(icon),
            PanelRow::File {
                root: root.cloned(),
                id: id.to_string(),
                path: f.path.clone(),
            },
        );
        // Its name coloured as the Changes view colours a file's status:
        // made, deleted, changed.
        let color = if f.created {
            theme::VCS_ADDED.get()
        } else if f.deleted {
            theme::VCS_DELETED.get()
        } else {
            theme::VCS_MODIFIED.get()
        };
        let mut spans = vec![(
            0..name.len(),
            oxide_render::SpanStyle {
                color,
                strikethrough: f.deleted,
                ..Default::default()
            },
        )];
        if text.len() > name.len() {
            spans.push((
                name.len()..text.len(),
                oxide_render::SpanStyle {
                    color: theme::UI_TEXT_SECONDARY.get(),
                    ..Default::default()
                },
            ));
        }
        self.spans[n as usize] = Some(spans);
        // Right-aligned: what's there in the last column.
        let (a, r) = (format!("+{}", f.added), format!("\u{2212}{}", f.removed));
        let (cols, colors) = match (f.added > 0, f.removed > 0) {
            (true, true) => (vec![a, r], vec![Some(ADDED.into()), Some(REMOVED.into())]),
            (true, false) => (vec![String::new(), a], vec![None, Some(ADDED.into())]),
            (false, true) => (vec![String::new(), r], vec![None, Some(REMOVED.into())]),
            (false, false) => (Vec::new(), Vec::new()),
        };
        self.details[n as usize] = (!cols.is_empty()).then_some(cols);
        self.colors[n as usize] = (!colors.is_empty()).then_some(colors);
    }

    /// A row's place, by names from the top ("proj/Fix the build"), for
    /// remembering which opened by themselves.
    fn key(&self, mut n: u32) -> String {
        let mut parts = Vec::new();
        while n != 0 {
            parts.push(self.nodes[n as usize].name.to_string());
            n = self.nodes[n as usize].parent;
        }
        parts.reverse();
        parts.join("/")
    }
}

/// How long ago, as Air's list: "now", "5m", "3h", "2d", "4w".
fn ago(t: u64) -> String {
    let d = now().saturating_sub(t);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{}m", d / 60),
        3600..86_400 => format!("{}h", d / 3600),
        86_400..604_800 => format!("{}d", d / 86_400),
        _ => format!("{}w", d / 604_800),
    }
}

/// A finished tool call's diffs among the chat's changes.
fn note_changes(c: &mut Chat, call: &ToolCall) {
    if call.status != "completed" {
        return;
    }
    for content in &call.content {
        if let ToolContent::Diff { path, old, new } = content {
            add_step(c, path, (old.clone(), new.clone()));
        }
    }
}

/// An edit among the chat's changes (not twice: an update repeating its
/// call, or a write the agent also reports as a diff).
fn add_step(c: &mut Chat, path: &Path, step: Step) {
    let turn = c
        .log
        .entries
        .iter()
        .filter(|e| matches!(e, Entry::User { .. }))
        .count();
    match c.changes.iter_mut().find(|ch| ch.path == path) {
        Some(ch) if ch.steps.last().is_some_and(|s| s.1 == step.1) => return,
        Some(ch) => {
            ch.steps.push(step);
            ch.turns.push(turn);
        }
        None => c.changes.push(Change {
            path: path.to_path_buf(),
            steps: vec![step],
            turns: vec![turn],
        }),
    }
    c.changes_text = changes_text(&c.changes);
}

/// "2 files changed  +14 −3" (lines, over each edit).
fn changes_text(changes: &[Change]) -> String {
    if changes.is_empty() {
        return String::new();
    }
    let (n, added, removed) = changes_counts(changes);
    let files = if n == 1 { "file" } else { "files" };
    format!("{n} {files} changed  +{added} −{removed}")
}

/// Files changed, lines added and removed (over each edit).
fn changes_counts(changes: &[Change]) -> (usize, usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for (old, new) in changes.iter().flat_map(|c| &c.steps) {
        let old = old.as_deref().unwrap_or("");
        for ch in oxide_vcs::line_changes(old, new) {
            removed += ch.old.len();
            added += ch.new.len();
        }
    }
    (changes.len(), added, removed)
}

/// Added and removed counts' colours (Air's green and red).
const ADDED: oxide_ui::theme::Token = oxide_ui::theme::AGENT_ADDED;
const REMOVED: oxide_ui::theme::Token = oxide_ui::theme::AGENT_REMOVED;

/// The slash commands for what's typed (`/` and a word, no space yet):
/// names starting with it first, then names containing it, as Claude
/// Code's own picker (D-270).
fn slash_matches(commands: &[SlashCommand], typed: &str) -> Vec<SlashCommand> {
    let Some(p) = typed.strip_prefix('/') else {
        return Vec::new();
    };
    if p.contains(char::is_whitespace) {
        return Vec::new();
    }
    let p = p.to_lowercase();
    let mut first: Vec<SlashCommand> = Vec::new();
    let mut then: Vec<SlashCommand> = Vec::new();
    for c in commands {
        let name = c.name.to_lowercase();
        if name == p {
            continue;
        }
        if name.starts_with(&p) {
            first.push(c.clone());
        } else if name.contains(&p) {
            then.push(c.clone());
        }
    }
    first.extend(then);
    first
}

/// A row padded `top`, `side` (both) and `bottom`.
fn pad_style(top: f32, side: f32, bottom: f32) -> Style {
    Style {
        padding: oxide_ui::kit::taffy::Rect {
            left: LengthPercentage::length(side),
            right: LengthPercentage::length(side),
            top: LengthPercentage::length(top),
            bottom: LengthPercentage::length(bottom),
        },
        ..Default::default()
    }
}

/// A key as a key cap (`↵`, `esc`), as Air's lookups' footers show them.
fn keycap(tree: &mut WidgetTree, parent: WidgetId, key: &str) {
    let cap = tree.add_child(
        parent,
        Panel::new(Style {
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(18.0),
                height: LengthPercentageAuto::length(18.0),
            },
            justify_content: oxide_ui::kit::taffy::JustifyContent::CENTER,
            align_items: AlignItems::CENTER,
            ..pad_style(0.0, 4.0, 0.0)
        })
        .background(oxide_ui::theme::FILL)
        .rounded(4.0),
    );
    tree.add_child(
        cap,
        Label::new(key).color(theme::UI_TEXT_SECONDARY).size(11.0),
    );
}

/// `text`'s first line, cut to `max` characters with "…".
/// `text`'s first line, at most `max` characters (an ellipsis after).
pub fn one_line_pub(text: &str, max: usize) -> String {
    one_line(text, max)
}

fn one_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() <= max {
        line.to_string()
    } else {
        let cut: String = line.chars().take(max - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// The composer's text set (its caret at the end), not an edit to save.
fn set_composer(tree: &mut WidgetTree, composer: WidgetId, text: &str) {
    if let Some(e) = tree.get_mut::<EditorView>(composer) {
        let n = e.buffer.len_chars();
        e.apply_edits_keeping_caret(vec![(0..n, text.to_string())]);
        let end = e.buffer.len_chars();
        e.select_range(end..end);
        e.buffer.mark_saved();
    }
}

/// `parent`'s children made anew by `build`; hidden when it makes none.
fn rebuild(tree: &mut WidgetTree, parent: WidgetId, build: impl FnOnce(&mut WidgetTree, WidgetId)) {
    for c in tree.children(parent).to_vec() {
        tree.remove(c);
    }
    build(tree, parent);
    let empty = tree.children(parent).is_empty();
    tree.set_hidden(parent, empty);
    tree.set_needs_layout();
}

/// A small ✕ button (`title` its tooltip).
/// The `@` token the caret ends (D-287): from an `@` at the text's start
/// or after whitespace up to the caret, nothing else selected; its range
/// (chars) and what's typed after the `@`.
fn mention_at(e: &EditorView) -> Option<(std::ops::Range<usize>, String)> {
    let b = &e.buffer;
    if b.selections().len() != 1 || !b.selected_range().is_empty() {
        return None;
    }
    let caret = b.caret();
    let rope = b.rope();
    let from = caret.saturating_sub(100);
    let before: Vec<char> = rope.slice(from..caret).chars().collect();
    let at = before
        .iter()
        .rposition(|c| c.is_whitespace() || *c == '@')?;
    if before[at] != '@' || (at > 0 && !before[at - 1].is_whitespace()) {
        // An `@` at the window's start is taken only at the text's start.
        if !(at == 0 && from == 0 && before[at] == '@') {
            return None;
        }
    }
    let query: String = before[at + 1..].iter().collect();
    Some((from + at..caret, query))
}

/// Whether a session's change to a file has been undone outside it
/// (D-292): the file is gone again though the agent made it, or its text
/// is again exactly what it was before the agent's first edit. Anything
/// else (edited since, or a partial edit) keeps the change listed.
fn undone(change: &Change) -> bool {
    let Some((before, _)) = change.steps.first() else {
        return true;
    };
    match (before, std::fs::read_to_string(&change.path).ok()) {
        (None, None) => !change.path.exists(),
        (Some(before), Some(now)) => *before == now,
        _ => false,
    }
}

/// A pasted image saved for the agent to read: `oxide-pasted/` in the
/// temporary folder, named by the time (D-285).
pub fn save_pasted_image(png: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("oxide-pasted");
    std::fs::create_dir_all(&dir)?;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("pasted-{ms}.png"));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// A queued prompt's tint: a step up from the chat's background.
const QUEUED_BG: oxide_ui::theme::Token = oxide_ui::theme::POPUP;

fn remove_button(title: &str, f: impl FnMut() + 'static) -> IconBar {
    icon_button(oxide_ui::icons::close_small(), title, f)
}

/// One icon button, its title as its tooltip.
fn icon_button(icon: &Icon, title: &str, mut f: impl FnMut() + 'static) -> IconBar {
    IconBar::new(vec![(icon.clone(), title.to_string())]).on_click(move |_, _| f())
}

/// Space taking what's left in a row.
fn spacer() -> Style {
    Style {
        flex_grow: 1.0,
        ..Default::default()
    }
}

/// A row, its items `gap` apart and centred.
fn row_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn fill(dir: FlexDirection) -> Style {
    Style {
        flex_direction: dir,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

fn root_node(children: Vec<u32>) -> Node {
    Node {
        name: "".into(),
        parent: 0,
        children,
        is_dir: true,
        depth: 0,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }
}

/// A 16 px icon.
struct IconView(Icon);

impl Widget for IconView {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(16.0),
                height: Dimension::length(16.0),
            },
            ..Default::default()
        }
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (16.0, 16.0)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.text.paint_icon(cx.scene, &self.0, (b.x, b.y), 16.0, 1.0);
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
    }
    oxide_ui::impl_as_any!();
}

/// An icon that says what it means: its name as its tooltip and its
/// accessibility label (a queued prompt's clock, D-294).
struct LabeledIcon {
    icon: Icon,
    name: &'static str,
}

impl Widget for LabeledIcon {
    fn style(&self) -> Style {
        IconView(self.icon.clone()).style()
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (16.0, 16.0)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.text
            .paint_icon(cx.scene, &self.icon, (b.x, b.y), 16.0, 1.0);
    }
    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.name.to_string())
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(self.name.to_string());
    }
    oxide_ui::impl_as_any!();
}

/// The prompt's placeholder: at rest, and while the agent works, when
/// what's typed waits its turn (D-322).
const PROMPT_IDLE: &str = "Describe a task, use / for commands";
const PROMPT_QUEUE: &str = "Queue a follow-up: it's sent when the agent is done";

/// The log's column at its widest, padding included (900 px of content,
/// OpenIDEA's); the composer below keeps to it too (D-271).
const LOG_WIDTH: f32 = 960.0;

/// The pills' and Jump to Latest's row over the log's foot (D-468), and
/// the room under it.
const LOG_FADE_FOOT: f32 = 6.0;
const LOG_PILLS_H: f32 = 24.0;
/// The fade's opacity at its foot: the log is still faintly there under
/// the pills (D-536).
const LOG_FADE_PEAK: f32 = 0.9;
/// How far the log fades out into the background at its foot (D-535): from
/// the composer's top to the row's top and as much room again above it,
/// eased all the way.
const LOG_FADE: f32 = LOG_FADE_FOOT + LOG_PILLS_H + LOG_FADE_FOOT;
/// More room between the log's last message and the fade (D-537), as
/// much as between messages.
const LOG_END_GAP: f32 = 12.0;

/// The chat's header and the Changes sidebar's title row: one height, so
/// their hairlines line up (D-303).
const HEADER_H: f32 = 36.0;

/// A chat tab's widgets.
struct ChatWidgets {
    container: WidgetId,
    doc: WidgetId,
    composer: WidgetId,
    send: WidgetId,
    stop: WidgetId,
    mode: WidgetId,
    model: WidgetId,
    status: WidgetId,
    queue_box: WidgetId,
    chips: WidgetId,
    meters: WidgetId,
    pills: WidgetId,
    pill_row: WidgetId,
    jump: WidgetId,
    pane: panes::ChangesPane,
    add: WidgetId,
    header: WidgetId,
    divider: WidgetId,
    branch_label: WidgetId,
    review: WidgetId,
    changes_menu: WidgetId,
    scroll: WidgetId,
    log_area: WidgetId,
    skeleton: WidgetId,
    question_slot: WidgetId,
    spaces: [WidgetId; 2],
    context_row: WidgetId,
    dock: WidgetId,
    composer_box: WidgetId,
    place: WidgetId,
    rename_place: WidgetId,
    below_branch: WidgetId,
    field: WidgetId,
    inner: WidgetId,
    spacer: WidgetId,
}

/// A transcript's column (a chat's, a subagent's tab's).
fn log_doc_style() -> Style {
    let pad = |v: f32| LengthPercentage::length(v);
    let doc_style = Style {
        flex_direction: FlexDirection::Column,
        padding: oxide_ui::kit::taffy::Rect {
            left: pad(30.0),
            right: pad(30.0),
            top: pad(8.0),
            // Its end clear of the fade (D-468), and a gap more above the
            // pills (D-537).
            bottom: pad(LOG_FADE + LOG_END_GAP),
        },
        gap: oxide_ui::kit::taffy::Size {
            width: pad(0.0),
            height: pad(12.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    };
    // A column at most 900 px wide, centred (OpenIDEA's).
    Style {
        max_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(LOG_WIDTH),
            height: LengthPercentageAuto::auto(),
        },
        margin: oxide_ui::kit::taffy::Rect {
            left: LengthPercentageAuto::auto(),
            right: LengthPercentageAuto::auto(),
            top: LengthPercentageAuto::length(0.0),
            bottom: LengthPercentageAuto::length(0.0),
        },
        gap: oxide_ui::kit::taffy::Size {
            width: pad(0.0),
            height: pad(16.0),
        },
        ..doc_style
    }
}

/// A chat tab, as JetBrains Air's (D-262). Empty, the composer is centred
/// with the project above it and the agent, model and mode under it.
/// Then: a header (the project, its branch; Review Code with the changes'
/// counts and ▾), the transcript (following its end), the queued prompts,
/// and the composer at the bottom: chips, slash hints, the field, + to add
/// context and ↑ to send (■ to stop) inside its box; the model, the mode
/// and the context used under it.
fn chat_widgets(
    tree: &mut WidgetTree,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
    project: &str,
    agent: &AgentContribution,
) -> ChatWidgets {
    // The conversation, beside the Changes sidebar (D-264).
    let container = tree.add(Panel::new(fill(FlexDirection::Row)).background(theme::BG));
    let conv = tree.add(Panel::new(fill(FlexDirection::Column)).background(theme::BG));
    let pad = |v: f32| LengthPercentage::length(v);
    let side = |v: f32| LengthPercentageAuto::length(v);
    // The header.
    let header = tree.add_child(
        conv,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(HEADER_H),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(16.0),
                right: pad(10.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(10.0)
        }),
    );
    // Divided from the log by a hairline (D-276).
    let divider = tree.add_child(conv, oxide_ui::kit::widgets::Hairline(theme::SHELL.into()));
    tree.add_child(
        header,
        Label::new(project.to_string()).color(theme::UI_TEXT),
    );
    let branch_row = tree.add_child(header, Panel::new(row_style(4.0)));
    tree.add_child(branch_row, IconView(oxide_ui::icons::vcs_branch().clone()));
    let branch_label = tree.add_child(branch_row, Label::new("").color(theme::UI_TEXT));
    tree.set_hidden(branch_row, true);
    tree.add_child(header, Panel::new(spacer()));
    let rc = clicks.clone();
    let review = tree.add_child(
        header,
        FlatButton::new(
            Some(oxide_ui::icons::vcs_diff().clone()),
            vec![("Review Code".into(), theme::UI_TEXT.into())],
            move || rc.borrow_mut().push(ChatClick::TogglePane),
        ),
    );
    let mc = clicks.clone();
    let changes_menu = tree.add_child(
        header,
        FlatButton::new(
            Some(oxide_ui::icons::chevron_down().clone()),
            Vec::new(),
            move || mc.borrow_mut().push(ChatClick::ChangesMenu),
        )
        .titled("Changes"),
    );
    tree.set_hidden(review, true);
    tree.set_hidden(changes_menu, true);
    // The transcript, fading out at its foot under the pills and Jump to
    // Latest laid over it (D-468).
    let log_area = tree.add_child(
        conv,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }),
    );
    let scroll = tree.add_child(
        log_area,
        ScrollView::new()
            .follows_end()
            .fade_bottom(LOG_FADE, theme::BG, LOG_FADE_PEAK),
    );
    let doc_style = log_doc_style();
    let doc = tree.add_child(scroll, Panel::new(doc_style));
    let _ = scroll_view;
    // While the session loads, a skeleton in the transcript's place.
    let skeleton = tree.add_child(conv, log::Skeleton::new());
    tree.set_hidden(skeleton, true);
    let space = |tree: &mut WidgetTree| {
        tree.add_child(
            conv,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        )
    };
    let top_space = space(tree);
    // The dock: the project (empty), the queue, the composer, its pickers.
    let dock = tree.add_child(
        conv,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            align_self: Some(AlignItems::CENTER),
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            max_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(640.0),
                height: LengthPercentageAuto::auto(),
            },
            // Room under the meters' row, clear of the window's foot
            // (D-293; was 6 px).
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(30.0),
                right: pad(30.0),
                top: pad(0.0),
                bottom: pad(16.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(6.0),
            },
            ..Default::default()
        }),
    );
    let context_row = tree.add_child(dock, Panel::new(row_style(4.0)));
    // Where the session works (D-267): the project, or a worktree of its
    // own (Air's "Local" picker).
    let pc = clicks.clone();
    let place = tree.add_child(
        context_row,
        PopUpButton::new(vec!["Local".into(), "New Worktree".into()], 0)
            .flat()
            .on_change(move |_, k| pc.borrow_mut().push(ChatClick::Place(k))),
    );
    // Its worktree's new name, once it has one.
    let rc = clicks.clone();
    let rename_place = tree.add_child(
        context_row,
        IconBar::new(vec![(
            oxide_ui::icons::edit().clone(),
            "Rename Worktree…".into(),
        )])
        .small_hover()
        .on_click(move |_, _| rc.borrow_mut().push(ChatClick::RenameWorktree)),
    );
    tree.set_hidden(rename_place, true);
    tree.add_child(context_row, IconView(oxide_ui::icons::folder().clone()));
    tree.add_child(
        context_row,
        Label::new(project.to_string()).color(theme::UI_TEXT),
    );
    let queue_box = tree.add_child(
        dock,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::STRETCH,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(4.0),
            },
            ..Default::default()
        }),
    );
    tree.set_hidden(queue_box, true);
    // References and artifacts (D-264), and Jump to Latest at the right
    // while the log is scrolled up (D-265): over the log's faded foot,
    // which isn't blitted as it scrolls (D-468), in the dock's column.
    // Pulled up over the foot by its own height and the room under it, so
    // it takes no room of its own; the mouse goes through it to the log
    // but for the buttons.
    let strip = tree.add_child(
        log_area,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(LOG_PILLS_H),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: side(0.0),
                right: side(0.0),
                top: side(-(LOG_PILLS_H + LOG_FADE_FOOT)),
                bottom: side(LOG_FADE_FOOT),
            },
            justify_content: oxide_ui::kit::taffy::JustifyContent::CENTER,
            ..Default::default()
        })
        .pass_through(),
    );
    let pill_row = tree.add_child(
        strip,
        Panel::new(Style {
            flex_grow: 1.0,
            max_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(LOG_WIDTH),
                height: LengthPercentageAuto::auto(),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(30.0),
                right: pad(30.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(6.0)
        })
        .pass_through(),
    );
    tree.set_hidden(pill_row, true);
    let pills = tree.add_child(pill_row, Panel::new(row_style(6.0)).pass_through());
    tree.set_hidden(pills, true);
    tree.add_child(pill_row, Panel::new(spacer()).pass_through());
    let jc = clicks.clone();
    // Faded in and out (D-536), hidden once faded out.
    let jump = tree.add_child(
        pill_row,
        oxide_ui::kit::widgets::Fade::new(Style {
            flex_shrink: 0.0,
            ..Default::default()
        })
        .hidden()
        .labeled("Jump to Latest"),
    );
    tree.add_child(
        jump,
        FlatButton::new(
            Some(oxide_ui::icons::general_scroll_down().clone()),
            vec![("Jump to Latest".into(), theme::UI_TEXT.into())],
            move || jc.borrow_mut().push(ChatClick::JumpToLatest),
        )
        .glass(false),
    );
    tree.set_hidden(jump, true);
    // The agent's question, when it asks one (D-322).
    let question_slot = tree.add_child(
        dock,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    let composer_box = tree.add_child(
        dock,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(8.0),
                bottom: pad(6.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(4.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .border(1.0, theme::BORDER)
        .rounded(8.0)
        .focus_frame(),
    );
    let chips = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
            ..row_style(6.0)
        }),
    );
    tree.set_hidden(chips, true);
    // ⌘V with files or an image on the clipboard attaches them (D-285):
    // files copied in the Finder first (they come with their names as
    // text), then an image, only when there's no text (apps that copy
    // text with a picture of it still paste text).
    let pc = clicks.clone();
    let mut editor = EditorView::new("", None, Box::new(|_| Vec::new()))
        .on_paste(move || {
            let files = oxide_ui::clipboard::files();
            if !files.is_empty() {
                pc.borrow_mut().push(ChatClick::PasteFiles(files));
                return true;
            }
            if oxide_ui::clipboard::get().is_none_or(|t| t.is_empty())
                && let Some(png) = oxide_ui::clipboard_png()
            {
                pc.borrow_mut().push(ChatClick::PasteImage(png));
                return true;
            }
            false
        })
        .plain(PROMPT_IDLE)
        .no_scroll_past_end()
        .submit_on_enter();
    editor.set_soft_wrap(true);
    // Two lines at first (D-272), growing with the text to five (D-300);
    // longer text scrolls inside.
    let field_h = (2.0 * editor.line_height()).ceil();
    let field = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(field_h),
            },
            ..Default::default()
        }),
    );
    let composer = tree.add_child(field, editor);
    // Inside the box, under the field (D-272, as Air's): the model and
    // the permission mode at the left; the status, + and send (■ while
    // working) at the right.
    let inner = tree.add_child(composer_box, Panel::new(row_style(4.0)));
    let (mc, oc) = (clicks.clone(), clicks.clone());
    let model = tree.add_child(
        inner,
        PopUpButton::new(Vec::new(), 0)
            .flat()
            .chevron()
            .on_change(move |_, i| oc.borrow_mut().push(ChatClick::Model(i))),
    );
    tree.set_hidden(model, true);
    let mode = tree.add_child(
        inner,
        PopUpButton::new(Vec::new(), 0)
            .flat()
            .chevron()
            .on_change(move |_, i| mc.borrow_mut().push(ChatClick::Mode(i))),
    );
    tree.set_hidden(mode, true);
    let gap = tree.add_child(inner, Panel::new(spacer()));
    let status = tree.add_child(inner, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    let ac = clicks.clone();
    let add = tree.add_child(
        inner,
        IconBar::new(vec![
            (oxide_ui::icons::general_add().clone(), "Add Context".into()),
            (oxide_ui::icons::microphone().clone(), "Voice Input".into()),
        ])
        .on_click(move |_, b| {
            ac.borrow_mut().push(if b == 1 {
                ChatClick::Voice
            } else {
                ChatClick::Attach
            })
        }),
    );
    // ■ beside ↑ while the agent works, not instead of it: what's sent
    // then is queued (D-280).
    let tc = clicks.clone();
    let stop = tree.add_child(
        inner,
        FlatButton::new(
            Some(oxide_ui::icons::run_stop().clone()),
            Vec::new(),
            move || tc.borrow_mut().push(ChatClick::Stop),
        )
        .glass(false)
        .titled("Stop")
        .tip("Stop"),
    );
    tree.set_hidden(stop, true);
    let sc = clicks.clone();
    let send = tree.add_child(
        inner,
        FlatButton::new(
            Some(oxide_ui::icons::arrow_up().clone()),
            Vec::new(),
            move || sc.borrow_mut().push(ChatClick::Send),
        )
        .glass(true)
        .titled("Send")
        .tip("Send (Enter)"),
    );
    // Under the box: the agent (empty), the model, the mode; the context
    // used at the right.
    let below = tree.add_child(
        dock,
        Panel::new(Style {
            margin: oxide_ui::kit::taffy::Rect {
                left: side(0.0),
                right: side(0.0),
                top: side(0.0),
                bottom: side(0.0),
            },
            // Meters that don't fit go to a line of their own.
            flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
            ..row_style(2.0)
        }),
    );
    let agent_row = tree.add_child(
        below,
        Panel::new(Style {
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(4.0),
                right: pad(4.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(4.0)
        }),
    );
    if let Some(icon) = &agent.icon {
        tree.add_child(agent_row, IconView(icon.clone()));
    }
    tree.add_child(
        agent_row,
        Label::new(agent.name.clone()).color(theme::TEXT_MUTED),
    );
    // The branch the session works on (its worktree's, D-267).
    let below_branch_row = tree.add_child(
        below,
        Panel::new(Style {
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(4.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(4.0)
        }),
    );
    tree.add_child(
        below_branch_row,
        IconView(oxide_ui::icons::vcs_branch().clone()),
    );
    let below_branch = tree.add_child(below_branch_row, Label::new("").color(theme::TEXT_MUTED));
    tree.set_hidden(below_branch_row, true);
    tree.add_child(below, Panel::new(spacer()));
    // The meters (D-264): context, limits, cost, time worked; wrapping
    // under the pickers when the chat is narrow.
    let meters = tree.add_child(
        below,
        Panel::new(Style {
            flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
            ..row_style(10.0)
        }),
    );
    let bottom_space = space(tree);
    let pane = panes::changes_pane(tree, container, conv, clicks);
    ChatWidgets {
        container,
        doc,
        composer,
        send,
        stop,
        mode,
        model,
        status,
        queue_box,
        chips,
        meters,
        pills,
        pill_row,
        jump,
        pane,
        add,
        header,
        divider,
        branch_label,
        review,
        changes_menu,
        scroll,
        log_area,
        skeleton,
        question_slot,
        spaces: [top_space, bottom_space],
        context_row,
        dock,
        composer_box,
        place,
        rename_place,
        below_branch,
        field,
        inner,
        spacer: gap,
    }
}

/// A flat button (Air's "Review Code +5 −5", New Session, Settings): an
/// optional icon, then text runs in their colours; tinted when hovered.
struct FlatButton {
    pub icon: Option<Icon>,
    /// A ▾ after the text (a pill that opens a menu, D-272).
    trailing: Option<Icon>,
    /// Glass (Send, Stop, Jump to Latest over the log's foot), as
    /// `Button` is, else tinted on hover; `Some(true)`: the default's blue.
    glass: Option<bool>,
    look: GlassLook,
    pressed: bool,
    /// Nothing to do yet (send with nothing typed, D-273): dimmed, clicks
    /// ignored.
    disabled: bool,
    runs: Vec<(String, oxide_ui::theme::Paint)>,
    on_click: Box<dyn FnMut()>,
    /// Its name for accessibility and an icon-only one.
    title: String,
    /// Shown when the mouse rests on it (D-280).
    tip: Option<String>,
    shaped: Option<(f32, Vec<oxide_render::ShapedLine>)>,
}

const FLAT_H: f32 = 24.0;
const FLAT_PAD: f32 = 6.0;
const FLAT_GAP: f32 = 5.0;

impl FlatButton {
    fn new(
        icon: Option<Icon>,
        runs: Vec<(String, oxide_ui::theme::Paint)>,
        f: impl FnMut() + 'static,
    ) -> Self {
        let title = runs
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            icon,
            trailing: None,
            glass: None,
            look: GlassLook::default(),
            pressed: false,
            disabled: false,
            runs,
            on_click: Box::new(f),
            title,
            tip: None,
            shaped: None,
        }
    }

    /// A tooltip (D-280).
    fn tip(mut self, tip: &str) -> Self {
        self.tip = Some(tip.to_string());
        self
    }

    /// A new tooltip; returns whether it changed.
    fn set_tip(&mut self, tip: &str) -> bool {
        if self.tip.as_deref() == Some(tip) {
            return false;
        }
        self.tip = Some(tip.to_string());
        true
    }

    /// Enabled or not; returns whether that changed (repaint it then).
    fn set_disabled(&mut self, disabled: bool) -> bool {
        std::mem::replace(&mut self.disabled, disabled) != disabled
    }

    /// Glass, the default button's blue or plain.
    fn glass(mut self, default: bool) -> Self {
        self.glass = Some(default);
        self
    }

    fn glass_at(&self, b: Rect) -> Option<oxide_render::Glass> {
        let default = self.glass?;
        Some(self.look.at(b, GLASS_RADIUS, default, !self.disabled))
    }

    fn titled(mut self, title: &str) -> Self {
        self.title = title.to_string();
        self
    }

    /// Through `tree.get_mut` (re-measures it).
    fn set_runs(&mut self, runs: Vec<(String, oxide_ui::theme::Paint)>) {
        self.title = runs
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self.runs = runs;
        self.shaped = None;
    }

    fn lines(
        &mut self,
        text: &mut oxide_render::TextSystem,
        s: f32,
    ) -> &[oxide_render::ShapedLine] {
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let style = oxide_ui::kit::widgets::ui_style(theme::UI_FONT_SIZE);
            let lines = self
                .runs
                .iter()
                .map(|(t, c)| text.shape_line(t, &[], c.get(), &style, s))
                .collect();
            self.shaped = Some((s, lines));
        }
        &self.shaped.as_ref().unwrap().1
    }

    fn width(&mut self, text: &mut oxide_render::TextSystem, s: f32) -> f32 {
        let icon = if self.icon.is_some() { 16.0 } else { 0.0 };
        let lines = self.lines(text, s);
        let texts: f32 = lines.iter().map(|l| l.width / s).sum();
        let gaps = (lines.len() + usize::from(icon > 0.0)).saturating_sub(1) as f32 * FLAT_GAP;
        let trailing = if self.trailing.is_some() {
            12.0 + FLAT_GAP
        } else {
            0.0
        };
        icon + texts + gaps + trailing + 2.0 * FLAT_PAD
    }
}

impl Widget for FlatButton {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let pad = if self.runs.is_empty() { -2.0 } else { 0.0 };
        (self.width(cx.text, cx.scale) + pad, FLAT_H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let mut grown = false;
        if self.glass.is_some() {
            let live = !self.disabled;
            if self
                .look
                .follow(cx.is_hovered() && live, self.pressed && live)
            {
                cx.set_needs_display_at(std::time::Instant::now() + theme::motion::FRAME);
            }
            if let Some(glass) = self.glass_at(b) {
                cx.scene.glass(glass);
                // Its content grows with it, as one image (as `Button`'s).
                if glass.grow > 0.0 {
                    let mid = (b.x + b.w / 2.0, b.y + b.h / 2.0);
                    cx.scene
                        .push_group_scaled(b, 1.0, (0.0, 0.0), 1.0 + glass.grow, mid);
                    grown = true;
                }
            }
        } else if cx.is_hovered() {
            cx.scene
                .quad(oxide_render::Quad::fill(b, oxide_ui::theme::FILL.get()).rounded(4.0));
        }
        let mut x = b.x
            + if self.runs.is_empty() {
                (b.w - 16.0) / 2.0
            } else {
                FLAT_PAD
            };
        if let Some(icon) = &self.icon {
            let alpha = if self.disabled { 0.4 } else { 1.0 };
            let at = (x, b.y + (b.h - 16.0) / 2.0);
            if self.glass == Some(true) && !self.disabled {
                // Its own grey vanishes on the default's blue.
                let c = theme::BUTTON_DEFAULT_TEXT.get();
                cx.text.paint_icon_in(cx.scene, icon, at, 16.0, c);
            } else {
                cx.text.paint_icon(cx.scene, icon, at, 16.0, alpha);
            }
            x += 16.0 + FLAT_GAP;
        }
        let lines = self.lines(cx.text, s).to_vec();
        for l in &lines {
            let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, l, (x, y));
            x += l.width / s + FLAT_GAP;
        }
        if let Some(icon) = &self.trailing {
            cx.text
                .paint_icon(cx.scene, icon, (x, b.y + (b.h - 12.0) / 2.0), 12.0, 0.8);
        }
        if grown {
            cx.scene.pop_group();
        }
    }

    /// Pressed, glass grows.
    fn overdraw(&self) -> f32 {
        self.glass.map_or(0.0, |_| GLASS_OVERDRAW)
    }

    /// Glass reads past its frame: anything changing there changes it.
    fn backdrop_area(&self, frame: Rect) -> Option<Rect> {
        self.glass_at(frame).map(|g| g.area())
    }

    fn event(&mut self, cx: &mut oxide_ui::kit::EventCx, event: &oxide_ui::kit::Event) -> bool {
        use oxide_ui::kit::Event;
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                false
            }
            Event::MouseDown { .. } => {
                if !self.disabled {
                    if self.glass.is_some() {
                        self.pressed = true;
                        cx.set_needs_display();
                    }
                    (self.on_click)();
                }
                true
            }
            Event::MouseUp { .. } => {
                if std::mem::take(&mut self.pressed) {
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.tip.clone()
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.clone());
        if let Some(t) = &self.tip {
            cx.node.set_description(t.clone());
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

/// A rounded card in the transcript (a column inside a border).
fn card(tree: &mut WidgetTree, parent: WidgetId, edge: theme::Token) -> WidgetId {
    card_on(tree, parent, edge, None)
}

/// A card, filled with `fill` if given.
fn card_on(
    tree: &mut WidgetTree,
    parent: WidgetId,
    edge: theme::Token,
    fill: Option<theme::Token>,
) -> WidgetId {
    let pad = LengthPercentage::length(10.0);
    let mut panel = Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        padding: oxide_ui::kit::taffy::Rect {
            left: pad,
            right: pad,
            top: LengthPercentage::length(8.0),
            bottom: LengthPercentage::length(8.0),
        },
        gap: oxide_ui::kit::taffy::Size {
            width: pad,
            height: LengthPercentage::length(6.0),
        },
        ..Default::default()
    })
    .border(1.0, edge)
    .rounded(8.0)
    .clipping();
    panel.background = fill.map(Into::into);
    tree.add_child(parent, panel)
}

/// A line of the agent's own (stopped, failed…), red if an error; each of
/// its lines on one of its own.
fn note(tree: &mut WidgetTree, doc: WidgetId, text: &str, error: bool) -> WidgetId {
    let color = if error {
        oxide_ui::theme::ERROR
    } else {
        theme::TEXT_MUTED
    };
    if !text.contains('\n') {
        return tree.add_child(doc, Label::new(text.to_string()).color(color));
    }
    let lines = tree.add_child(
        doc,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        }),
    );
    for line in text.lines() {
        tree.add_child(lines, Label::new(line.to_string()).color(color));
    }
    lines
}

/// A row: an icon, then text.
fn icon_row(
    tree: &mut WidgetTree,
    parent: WidgetId,
    icon: &Icon,
    text: &str,
    muted: Option<&str>,
) -> WidgetId {
    let row = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(row, IconView(icon.clone()));
    tree.add_child(row, Label::new(text.to_string()).color(theme::UI_TEXT));
    if let Some(m) = muted {
        tree.add_child(
            row,
            Label::new(m.to_string())
                .color(theme::TEXT_MUTED)
                .size(12.0),
        );
    }
    row
}

fn status_icon(status: &str) -> &'static Icon {
    match status {
        "completed" => oxide_ui::icons::test_passed(),
        "failed" => oxide_ui::icons::test_error(),
        _ => oxide_ui::icons::test_not_run(),
    }
}

/// A permission request: what for, and a button per option.
fn permission_card(
    tree: &mut WidgetTree,
    doc: WidgetId,
    title: &str,
    options: &[PermissionOption],
    item: usize,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let c = card(tree, doc, oxide_ui::theme::ACCENT);
    tree.add_child(
        c,
        Label::new(format!("Allow {title}?"))
            .color(theme::UI_TEXT)
            .bold(),
    );
    let row = tree.add_child(
        c,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    for o in options {
        let cl = clicks.clone();
        let (id, name) = (o.id.clone(), o.name.clone());
        let n = name.clone();
        let mut b = Button::new(name).on_click(move |_| {
            cl.borrow_mut()
                .push(ChatClick::Permission(item, id.clone(), n.clone()))
        });
        if o.kind == "allow_once" {
            b = b.default_button();
        }
        tree.add_child(row, b);
    }
    c
}

/// The agent's plan: each step with its status.
fn plan_card(tree: &mut WidgetTree, doc: WidgetId, entries: &[PlanEntry]) -> WidgetId {
    let c = card(tree, doc, theme::SHELL);
    tree.add_child(c, Label::new("Plan").color(theme::UI_TEXT).bold());
    for e in entries {
        icon_row(tree, c, status_icon(&e.status), &e.content, None);
    }
    c
}

/// A compact diff: the file's name, then its changed lines (removed in
/// red, added in green), at most `MAX_DIFF` of them.
struct DiffView {
    title: String,
    lines: Vec<(char, String)>,
    more: usize,
    bounds: Rect,
}

const MAX_DIFF: usize = 14;
const DIFF_LINE: f32 = 17.0;

impl DiffView {
    fn new(path: &Path, old: &str, new: &str) -> Self {
        let mut lines = Vec::new();
        let (o, n): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let mut added = 0;
        let mut removed = 0;
        for ch in oxide_vcs::line_changes(old, new) {
            for l in &o[ch.old.start.min(o.len())..ch.old.end.min(o.len())] {
                lines.push(('-', (*l).to_string()));
                removed += 1;
            }
            for l in &n[ch.new.start.min(n.len())..ch.new.end.min(n.len())] {
                lines.push(('+', (*l).to_string()));
                added += 1;
            }
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let more = lines.len().saturating_sub(MAX_DIFF);
        lines.truncate(MAX_DIFF);
        Self {
            title: format!("{name}  +{added} −{removed}"),
            lines,
            more,
            bounds: Rect::default(),
        }
    }

    fn height(&self) -> f32 {
        let extra = if self.more > 0 { 1 } else { 0 };
        (self.lines.len() + 1 + extra) as f32 * DIFF_LINE + 8.0
    }
}

impl Widget for DiffView {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.height()),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        cx.scene
            .quad(oxide_render::Quad::fill(b, oxide_ui::theme::CODE_BLOCK.get()).rounded(6.0));
        cx.scene.push_clip(b);
        let mono = oxide_render::TextStyle {
            family: theme::MONO_FONT.into(),
            size: theme::UI_FONT_SIZE - 0.5,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let ui = oxide_ui::kit::widgets::ui_style(12.0);
        let mut y = b.y + 4.0;
        let head = cx
            .text
            .shape_line(&self.title, &[], theme::TEXT_MUTED.get(), &ui, s);
        cx.text.paint_line(
            cx.scene,
            &head,
            (b.x + 8.0, y + (DIFF_LINE - head.height / s) / 2.0),
        );
        y += DIFF_LINE;
        for (k, text) in &self.lines {
            let (bg, fg) = if *k == '+' {
                (
                    oxide_ui::theme::AGENT_DIFF_ADDED,
                    oxide_ui::theme::AGENT_DIFF_ADDED_TEXT,
                )
            } else {
                (
                    oxide_ui::theme::AGENT_DIFF_REMOVED,
                    oxide_ui::theme::AGENT_DIFF_REMOVED_TEXT,
                )
            };
            cx.scene.quad(oxide_render::Quad::fill(
                Rect::new(b.x, y, b.w, DIFF_LINE),
                bg.get(),
            ));
            let line = cx
                .text
                .shape_line(&format!("{k} {text}"), &[], fg.get(), &mono, s);
            cx.text.paint_line(
                cx.scene,
                &line,
                (b.x + 8.0, y + (DIFF_LINE - line.height / s) / 2.0),
            );
            y += DIFF_LINE;
        }
        if self.more > 0 {
            let l = cx.text.shape_line(
                &format!("… {} more lines", self.more),
                &[],
                theme::TEXT_MUTED.get(),
                &ui,
                s,
            );
            cx.text.paint_line(
                cx.scene,
                &l,
                (b.x + 8.0, y + (DIFF_LINE - l.height / s) / 2.0),
            );
        }
        cx.scene.pop_clip();
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.title.clone());
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Send is glass: the default's blue, plain and dimmed with nothing to
    /// send; a flat button without `glass` has none to repaint with what's
    /// around it.
    #[test]
    fn send_is_glass() {
        let f = Rect::new(40.0, 40.0, 26.0, FLAT_H);
        let mut send = FlatButton::new(None, Vec::new(), || {}).glass(true);
        let ready = send.glass_at(f).unwrap();
        assert_eq!(send.backdrop_area(f), Some(ready.area()));
        assert!(send.set_disabled(true));
        let idle = send.glass_at(f).unwrap();
        assert!(idle.tint != ready.tint && idle.strength < ready.strength);
        let flat = FlatButton::new(None, Vec::new(), || {});
        assert_eq!((flat.backdrop_area(f), flat.overdraw()), (None, 0.0));
    }

    /// A project in Agent Sessions shows its tile, as the title bar's
    /// project picker does: its initials on its colour, the same for the
    /// same name; its sessions don't.
    #[test]
    fn projects_show_their_tile() {
        let mut b = PanelTree::default();
        let p = b.project("my-app", "Opened as project", PanelRow::Project(None));
        let tile = b.tiles[p as usize].clone().expect("a tile");
        assert_eq!(tile.text, "MA");
        let colour = crate::welcome::recent::colour_index("my-app");
        assert_eq!(tile.fill, theme::PROJECT_ICONS[colour].into());
        let other = b.project("oxide", "~/code/oxide", PanelRow::Project(None));
        assert_eq!(b.tiles[other as usize].as_ref().unwrap().text, "OX");
        let n = b.node(p, "A session", None, PanelRow::Root);
        assert_eq!(b.tiles[n as usize], None);
        assert_eq!(b.tiles.len(), b.nodes.len());
    }

    /// A session's state is its icon's in Agent Sessions (D-1039): a
    /// spinner while it starts or works, the attention dot when it waits
    /// for you, the agent's icon alone when idle; its words for the
    /// tooltip and screen readers.
    #[test]
    fn session_states_show_on_the_icon() {
        assert_eq!(ChatState::Idle.node_state(), None);
        for s in [ChatState::Starting, ChatState::Working] {
            let n = s.node_state().unwrap();
            assert!(n.spinning && n.dot.is_none());
            assert_eq!(n.text, s.label());
        }
        let n = ChatState::NeedsInput.node_state().unwrap();
        assert!(!n.spinning);
        assert_eq!(n.dot, Some(oxide_ui::theme::ATTENTION.into()));
        assert_eq!(n.text, "Needs input");
    }

    /// A session in the agent's own interface (S26): listed and kept as
    /// any, its Terminal tab asked for with a Local History label; opened
    /// again, the agent's program continues its last session.
    #[test]
    fn terminal_sessions() {
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            // A program every Unix machine has.
            terminal: Some(TerminalCommand {
                program: "sh",
                resume: &["-l"],
            }),
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        if find_program("sh").is_none() {
            return;
        }
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        assert_eq!(agents.terminal_agents().len(), 1);
        let fx = agents.new_terminal_session(0);
        let Some(Effect::TerminalSession { title, argv, label }) = fx.first() else {
            panic!("{fx:?}");
        };
        assert_eq!(title, "Fake in Terminal #1");
        assert!(argv[0].ends_with("sh"));
        assert_eq!(label.as_deref(), Some("Fake in Terminal #1 started"));
        let id = agents.records[0].id.clone();
        assert!(agents.is_terminal_session(&id));
        // Kept, and read back.
        let back = records_from_json(&records_to_json(&agents.records));
        assert!(back[0].terminal);
        let fx = agents.open_session(&mut tree, &id);
        let Some(Effect::TerminalSession { argv, label, .. }) = fx.first() else {
            panic!("{fx:?}");
        };
        assert_eq!(argv[1], "-l");
        assert!(label.is_none());
        assert!(agents.chats.is_empty(), "no chat tab for it");
    }

    /// Presets (S26): read from and written as a line, and applied as
    /// only what the agent offers and isn't so already.
    #[test]
    fn presets() {
        let p = Preset::parse("Careful review: agent=my-agent; mode=plan; model=opus; effort=high")
            .unwrap();
        assert_eq!(
            (p.name.as_str(), p.agent.as_str(), p.mode.as_deref()),
            ("Careful review", "my-agent", Some("plan"))
        );
        assert_eq!(
            p.options,
            [
                ("model".to_string(), "opus".to_string()),
                ("effort".to_string(), "high".to_string())
            ]
        );
        assert_eq!(Preset::parse(&p.line()).unwrap(), p);
        assert!(Preset::parse("no agent: mode=plan").is_none());
        assert!(Preset::parse("nothing").is_none());
        let modes = Modes {
            current: "default".into(),
            available: vec![
                oxide_acp::Mode {
                    id: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                oxide_acp::Mode {
                    id: "plan".into(),
                    name: "Plan".into(),
                    description: None,
                },
            ],
        };
        let option = |id: &str, current: &str, choices: &[&str]| ConfigOption {
            id: id.into(),
            name: id.into(),
            category: None,
            current: current.into(),
            choices: choices
                .iter()
                .map(|c| (c.to_string(), c.to_string(), None))
                .collect(),
        };
        let config = vec![
            option("model", "sonnet", &["sonnet", "opus"]),
            option("effort", "high", &["low", "high"]),
        ];
        assert_eq!(
            preset_changes(&p, Some(&modes), &config),
            [
                ("mode".to_string(), "plan".to_string()),
                ("model".to_string(), "opus".to_string())
            ]
        );
        let odd = Preset::parse("x: agent=my-agent; mode=yolo; model=gpt").unwrap();
        assert!(preset_changes(&odd, Some(&modes), &config).is_empty());
    }

    /// Slash commands: names starting with what's typed first, then names
    /// containing it; none past a space or for the whole name; one line of
    /// description, cut (D-270).
    #[test]
    fn slash_commands_match_what_is_typed() {
        let c = |n: &str| SlashCommand {
            name: n.to_string(),
            description: format!("about {n}"),
            hint: String::new(),
        };
        let cmds = [c("review"), c("code-review"), c("debug"), c("init")];
        let names = |typed: &str| -> Vec<String> {
            slash_matches(&cmds, typed)
                .into_iter()
                .map(|x| x.name)
                .collect()
        };
        assert_eq!(names("/re"), ["review", "code-review"]);
        assert_eq!(names("/"), ["review", "code-review", "debug", "init"]);
        assert!(
            names("/review").iter().all(|n| n != "review"),
            "typed in full"
        );
        assert!(names("/re x").is_empty() && names("re").is_empty());
        assert_eq!(one_line("Short.", 72), "Short.");
        assert_eq!(one_line("abcdef ghij\nsecond", 8), "abcdef…");
    }

    #[test]
    fn records_round_trip_and_titles_come_from_the_first_line() {
        let r = vec![Record {
            id: "s1".into(),
            agent: "agent".into(),
            title: "Fix the build".into(),
            created: 1,
            updated: 2,
            terminal: false,
            worktree: Some(SessionWorktree {
                tree: oxide_git::worktree::Worktree {
                    path: "/w/agent-1".into(),
                    branch: "oxide/agent-1".into(),
                    base: "abc".into(),
                },
                cwd: "/w/agent-1/app".into(),
                repo: "/p".into(),
            }),
            files: vec![Touched {
                path: "/w/agent-1/app/main.rs".into(),
                added: 3,
                removed: 1,
                created: false,
                deleted: false,
            }],
            summary: Some("Fixed the build.".into()),
        }];
        assert_eq!(records_from_json(&records_to_json(&r)), r);
        assert_eq!(title_of("\n  Fix the build\nplease"), "Fix the build");
        assert_eq!(title_of(&"x".repeat(80)).chars().count(), 61);
        assert_eq!(title_of("  "), "New Session");
        let t = now();
        assert_eq!(
            [t, t - 120, t - 7200, t - 3 * 86_400, t - 28 * 86_400].map(ago),
            ["now", "2m", "2h", "3d", "4w"]
        );
    }

    /// Undo and Review (D-261): a whole file's edit gives back what it
    /// was; a part (Claude Code's Edit) is swapped back where it's found
    /// once; edits undo last first; a file the agent made goes; a file
    /// changed since can't be.
    #[test]
    fn reverts_whole_files_and_parts() {
        let s = |o: Option<&str>, n: &str| (o.map(str::to_string), n.to_string());
        assert_eq!(
            revert(Some("b\n"), &[s(Some("a\n"), "b\n")]),
            Ok(Some("a\n".into()))
        );
        let steps = [s(Some("one"), "two"), s(Some("x = 1"), "x = 2")];
        assert_eq!(
            revert(Some("fn f() { two; x = 2 }"), &steps),
            Ok(Some("fn f() { one; x = 1 }".into()))
        );
        assert_eq!(revert(Some("new"), &[s(None, "new")]), Ok(None));
        assert!(revert(Some("two two"), &[s(Some("one"), "two")]).is_err());
        assert!(revert(Some("edited"), &[s(None, "new")]).is_err());
        assert!(revert(None, &[s(Some("a"), "b")]).is_err());
    }

    /// A custom agent's command: the program and its arguments, quotes
    /// grouping words; none set says where to set it.
    #[test]
    fn custom_commands_split_into_words() {
        let c = custom_command(r#"/bin/sh -c "echo hi" --acp"#).unwrap();
        assert_eq!(c.program, "/bin/sh");
        assert_eq!(c.args, ["-c", "echo hi", "--acp"]);
        assert!(custom_command("  ").unwrap_err().contains("Settings"));
        assert!(
            custom_command("/no/such/agent").is_ok(),
            "a path is taken as given"
        );
    }

    /// Attachments' chips and blocks: a file is a link; a selection is
    /// embedded where the agent takes that, else quoted.
    #[test]
    fn attachments_as_chips_and_blocks() {
        let f = Attachment::File("/p/src/main.rs".into());
        assert_eq!(f.label(), "main.rs");
        assert_eq!(f.block(true)["type"], "resource_link");
        let sel = Attachment::Selection {
            path: "/p/src/main.rs".into(),
            lines: (3, 9),
            text: "fn main() {}".into(),
        };
        assert_eq!(sel.label(), "main.rs:3-9");
        let b = sel.block(true);
        assert_eq!(b["type"], "resource");
        assert_eq!(b["resource"]["text"], "fn main() {}");
        assert!(b["resource"]["uri"].as_str().unwrap().ends_with("#L3-L9"));
        let t = sel.block(false);
        assert_eq!(t["type"], "text");
        assert!(t["text"].as_str().unwrap().contains("lines 3-9"));
    }

    /// A compaction mid-turn (D-305): one line that follows its status,
    /// the summary sent after it as your message not shown, every earlier
    /// message kept; your next message shows again.
    /// A subagent's work (D-368): its updates, which the agent's
    /// contribution says are a subagent's, go under the tool call that
    /// launched it, not into the log's flow; a change to one of its calls
    /// finds it there; and the launch shows as a subagent, its work
    /// folded under it.
    #[test]
    fn a_subagents_work_goes_under_its_launch() {
        fn read(meta: &Value, _: Option<&Value>) -> Subagent {
            Subagent {
                parent: meta["parent"].as_str().map(str::to_string),
                launches: meta["launch"].as_bool().unwrap_or(false),
                background: meta["background"].as_bool().unwrap_or(false),
                hands_back: meta["hands_back"].as_bool().unwrap_or(false),
                report: meta["report"].as_str().map(str::to_string),
            }
        }
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: Some(read),
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].session = Some("s".into());
        let call = |id: &str, title: &str, status: &str| ToolCall {
            id: id.into(),
            title: title.into(),
            kind: "read".into(),
            status: status.into(),
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(
                json!({ "subagent_type": "explore", "description": "Find the parser" }),
            ),
            output: None,
            exit_code: None,
        };
        let send = |agents: &mut Agents, update: SessionUpdate, meta: Value| {
            agents.event(
                0,
                AcpEvent::Update {
                    session_id: "s".into(),
                    update,
                    meta,
                    message_id: None,
                },
            );
        };
        send(
            &mut agents,
            SessionUpdate::UserChunk("look".into()),
            Value::Null,
        );
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("launch", "Find the parser", "in_progress")),
            json!({ "launch": true }),
        );
        let theirs = json!({ "parent": "launch" });
        send(
            &mut agents,
            SessionUpdate::AgentChunk("Looking ".into()),
            theirs.clone(),
        );
        send(
            &mut agents,
            SessionUpdate::AgentChunk("around.".into()),
            theirs.clone(),
        );
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("r1", "Read lib.rs", "in_progress")),
            theirs.clone(),
        );
        // A change to its call that doesn't say whose it is.
        send(
            &mut agents,
            SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                id: "r1".into(),
                status: Some("completed".into()),
                ..Default::default()
            }),
            Value::Null,
        );
        let log = &agents.chats[0].log;
        // The log has your message and the launch only (after the note
        // that this test's agent can't start).
        assert!(matches!(
            log.entries.as_slice(),
            [Entry::Note { .. }, Entry::User { .. }, Entry::Tool { call, .. }] if call.id == "launch"
        ));
        assert!(log.subagents.contains("launch"));
        let theirs = &log.children["launch"];
        assert!(matches!(&theirs[0], Entry::Agent { text } if text == "Looking around."));
        assert!(matches!(
            &theirs[1],
            Entry::Tool { call, done: Some(_), .. } if call.status == "completed"
        ));
        // Drawn: one row for the launch, as a subagent; open, its work.
        let doc = tree.add(Panel::new(Style::default()));
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let log = &mut agents.chats[0].log;
        log.sync(&mut tree, doc, &clicks, true, &std::env::temp_dir());
        let labels = log::tests::all_labels(&mut tree, doc);
        assert!(
            labels
                .iter()
                .any(|l| l.contains("Explore") && l.contains("Find the parser")),
            "{labels:?}"
        );
        assert!(
            !labels.iter().any(|l| l.contains("Read lib.rs")),
            "folded: {labels:?}"
        );
        log.open.insert("sub:launch".into());
        log.dirty = true;
        log.sync(&mut tree, doc, &clicks, true, &std::env::temp_dir());
        let labels = log::tests::all_labels(&mut tree, doc);
        assert!(
            labels.iter().any(|l| l.contains("Read lib.rs")),
            "open: {labels:?}"
        );
    }

    /// Agent Sessions lists an open session's subagents under it, a
    /// nested one under its launcher (D-765); opening one gives it a tab
    /// of its own: what it was asked, its work, then its report, kept
    /// current as the session's log changes.
    #[test]
    fn subagents_are_listed_and_open_in_their_own_tab() {
        // Its lines and its messages' text.
        fn texts(tree: &mut WidgetTree, w: WidgetId) -> Vec<String> {
            let mut out = log::tests::all_labels(tree, w);
            let mut todo = vec![w];
            while let Some(w) = todo.pop() {
                if let Some(d) = tree.get_mut_quiet::<DocPopup>(w) {
                    out.push(d.plain_text());
                }
                todo.extend(tree.children(w).iter().copied());
            }
            out
        }
        fn read(meta: &Value, _: Option<&Value>) -> Subagent {
            Subagent {
                parent: meta["parent"].as_str().map(str::to_string),
                launches: meta["launch"].as_bool().unwrap_or(false),
                background: meta["background"].as_bool().unwrap_or(false),
                hands_back: meta["hands_back"].as_bool().unwrap_or(false),
                report: meta["report"].as_str().map(str::to_string),
            }
        }
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: Some(read),
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        // The panel's list, as its tool window makes it.
        let list = tree.add(TreeView::new(FileTree {
            root: Default::default(),
            nodes: vec![root_node(Vec::new())],
            mounts: Vec::new(),
        }));
        let top = tree.add(Panel::new(Style::default()));
        *agents.panel.borrow_mut() = Some((top, list));
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].session = Some("s".into());
        agents.chats[0].record.id = "s".into();
        agents.records.push(agents.chats[0].record.clone());
        let call = |id: &str, kind: &str, what: &str, status: &str| ToolCall {
            id: id.into(),
            title: what.into(),
            kind: "think".into(),
            status: status.into(),
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(json!({
                "subagent_type": kind,
                "description": what,
                "prompt": format!("Please {what}"),
            })),
            output: None,
            exit_code: None,
        };
        let send = |agents: &mut Agents, update: SessionUpdate, meta: Value| {
            agents.event(
                0,
                AcpEvent::Update {
                    session_id: "s".into(),
                    update,
                    meta,
                    message_id: None,
                },
            );
        };
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("a", "explore", "find the parser", "in_progress")),
            json!({ "launch": true }),
        );
        send(
            &mut agents,
            SessionUpdate::AgentChunk("Looking around.".into()),
            json!({ "parent": "a" }),
        );
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("b", "plan", "sketch a fix", "in_progress")),
            json!({ "parent": "a", "launch": true }),
        );
        agents.poll(&mut tree, None);
        // The project, the session, its subagent, and the one it launched.
        assert_eq!(
            agents.panel_rows,
            [
                PanelRow::Root,
                PanelRow::Project(None),
                PanelRow::Session("s".into()),
                PanelRow::Subagent {
                    chat: agents.chats[0].container,
                    launch: "a".into(),
                },
                PanelRow::Subagent {
                    chat: agents.chats[0].container,
                    launch: "b".into(),
                },
            ]
        );
        assert_eq!(tree.get_mut_quiet::<TreeView>(list).unwrap().row_count(), 4);
        // Opened: a tab of its own.
        agents.panel_clicks.borrow_mut().push(PanelClick::Open(3));
        let out = agents.poll(&mut tree, None);
        let Some(Effect::ShowTab {
            container, title, ..
        }) = out.iter().find(|e| matches!(e, Effect::ShowTab { .. }))
        else {
            panic!("no tab: {out:?}");
        };
        assert_eq!(title, "Explore: find the parser");
        let doc = agents.subtabs[0].doc;
        let labels = texts(&mut tree, doc);
        assert!(
            labels.iter().any(|l| l.contains("Please find the parser")),
            "{labels:?}"
        );
        assert!(
            labels.iter().any(|l| l == "Fake") && !labels.iter().any(|l| l == "You"),
            "asked by the session's agent: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains("Looking around.")),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l.contains("Plan") && l.contains("sketch a fix")),
            "its own subagent: {labels:?}"
        );
        // Opened again: the same tab.
        let container = *container;
        agents.panel_clicks.borrow_mut().push(PanelClick::Open(3));
        let out = agents.poll(&mut tree, None);
        assert!(
            out.iter()
                .any(|e| matches!(e, Effect::ShowTab { container: c, .. } if *c == container))
        );
        assert_eq!(agents.subtabs.len(), 1);
        // Done: its report follows its work.
        send(
            &mut agents,
            SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                id: "a".into(),
                status: Some("completed".into()),
                content: Some(vec![ToolContent::Text("The parser is in parse.rs.".into())]),
                ..Default::default()
            }),
            Value::Null,
        );
        agents.poll(&mut tree, None);
        let labels = texts(&mut tree, doc);
        assert!(
            labels
                .iter()
                .any(|l| l.contains("The parser is in parse.rs.")),
            "{labels:?}"
        );
        // Its tab closed: forgotten.
        tree.remove(container);
        agents.poll(&mut tree, None);
        assert!(agents.subtabs.is_empty());
    }

    /// Monitors the agent runs, listed in a pill above the composer (as
    /// its agent's reader reports them): one started shows "1 Monitor",
    /// its menu naming it; it goes when stopped, when it times out and
    /// when the agent stops; a loaded session's history lists none.
    #[test]
    fn monitors_at_work_show_in_a_pill() {
        fn tasks(meta: &Value, input: Option<&Value>) -> Option<TaskEvent> {
            match meta["tool"].as_str()? {
                "watch" => Some(TaskEvent::Monitor {
                    id: meta["task"].as_str()?.into(),
                    description: input?["description"].as_str()?.into(),
                    command: input?["command"].as_str()?.into(),
                    timeout_ms: meta["timeout"].as_u64(),
                }),
                "stop" => Some(TaskEvent::Stopped(meta["task"].as_str()?.into())),
                _ => None,
            }
        }
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: Some(tasks),
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let send = |agents: &mut Agents, update: SessionUpdate, meta: Value| {
            agents.event(
                0,
                AcpEvent::Update {
                    session_id: "s".into(),
                    update,
                    meta,
                    message_id: None,
                },
            );
        };
        // The call with its input, then its result naming the task (no
        // input in that update: the call's is used).
        let watch = |agents: &mut Agents, call: &str, task: &str, timeout: Option<u64>| {
            send(
                agents,
                SessionUpdate::ToolCall(ToolCall {
                    id: call.into(),
                    title: "Watch".into(),
                    kind: "other".into(),
                    status: "pending".into(),
                    content: Vec::new(),
                    locations: Vec::new(),
                    raw_input: Some(json!({ "description": "ticks", "command": "tail -f log" })),
                    output: None,
                    exit_code: None,
                }),
                json!({ "tool": "watch" }),
            );
            send(
                agents,
                SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                    id: call.into(),
                    ..Default::default()
                }),
                json!({ "tool": "watch", "task": task, "timeout": timeout }),
            );
        };
        let pills = |agents: &mut Agents, tree: &mut WidgetTree| -> Vec<String> {
            agents.poll(tree, None);
            let row = agents.chats[0].pills;
            if tree.is_hidden(row) {
                return Vec::new();
            }
            tree.children(row)
                .to_vec()
                .into_iter()
                .filter_map(|w| {
                    tree.get_mut_quiet::<panes::Pill>(w)
                        .map(|p| p.title().to_string())
                })
                .collect()
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].session = Some("s".into());
        assert!(pills(&mut agents, &mut tree).is_empty());
        watch(&mut agents, "c1", "t1", None);
        assert_eq!(pills(&mut agents, &mut tree), ["1 Monitor"]);
        // Its result again (a later update) doesn't list it twice.
        watch(&mut agents, "c1", "t1", None);
        watch(&mut agents, "c2", "t2", Some(60_000));
        assert_eq!(pills(&mut agents, &mut tree), ["2 Monitors"]);
        let items = panes::monitor_items(&agents.chats[0].monitors);
        assert_eq!(items[0].label, "ticks");
        assert_eq!(
            items[0].target,
            AssetTarget::Monitor {
                id: "t1".into(),
                command: "tail -f log".into()
            }
        );
        // Stopped.
        send(
            &mut agents,
            SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                id: "c3".into(),
                ..Default::default()
            }),
            json!({ "tool": "stop", "task": "t1" }),
        );
        assert_eq!(pills(&mut agents, &mut tree), ["1 Monitor"]);
        // Timed out.
        agents.chats[0].monitors[0].expires = Some(std::time::Instant::now());
        agents.chats[0].monitors_wake = agents.chats[0].monitors[0].expires;
        assert!(pills(&mut agents, &mut tree).is_empty());
        // A loaded session's history: its monitors ended with its process.
        agents.chats[0].loading = true;
        watch(&mut agents, "c4", "t4", None);
        agents.chats[0].loading = false;
        assert!(pills(&mut agents, &mut tree).is_empty());
        // Restarted (a new API key): the old process's monitors go too,
        // though its exit is never read.
        watch(&mut agents, "c6", "t6", None);
        assert_eq!(pills(&mut agents, &mut tree), ["1 Monitor"]);
        agents.restart(0);
        assert!(pills(&mut agents, &mut tree).is_empty());
        agents.chats[0].loading = false;
        agents.chats[0].session = Some("s".into());
        // A menu's chat is its composer, still found once chats before
        // it close.
        let key = agents.composer_of(0).unwrap();
        assert_eq!(agents.chat_of_composer(key), Some(0));
        // The agent stopped: its monitors with it.
        watch(&mut agents, "c5", "t5", None);
        assert_eq!(pills(&mut agents, &mut tree), ["1 Monitor"]);
        agents.event(
            0,
            AcpEvent::Exited {
                stderr: String::new(),
            },
        );
        assert!(pills(&mut agents, &mut tree).is_empty());
    }

    /// A turn the agent begins on its own (D-1114), as traced through
    /// Claude Code's adapter: a prompt starts a monitor and ends; when the
    /// monitor fires, the agent's reply comes with no prompt open. It
    /// starts a turn of its own (a line, not your message), the chat works
    /// until the update that ends it (the turn's cost), and the line then
    /// names what began it. An agent that can't say when such a turn ends
    /// keeps the old behavior; Stop ends one; your prompt ends one.
    #[test]
    fn a_turn_the_agent_begins_on_its_own_is_a_turn_of_its_own() {
        fn ends(u: &SessionUpdate) -> Option<Option<&'static str>> {
            let SessionUpdate::Usage {
                cost: Some(_),
                meta,
                ..
            } = u
            else {
                return None;
            };
            Some((meta["origin"] == "task").then_some("a task reported back"))
        }
        let agent = |turn_end: Option<TurnEndReader>| AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let send = |agents: &mut Agents, update: SessionUpdate, id: &str| {
            agents.event(
                0,
                AcpEvent::Update {
                    session_id: "s".into(),
                    update,
                    meta: Value::Null,
                    message_id: Some(id.into()),
                },
            );
        };
        let usage = |origin: &str| SessionUpdate::Usage {
            used: 1,
            size: 10,
            cost: Some((0.1, "USD".into())),
            meta: json!({ "origin": origin }),
        };
        // A prompt's turn: the monitor started, its reply, its end.
        let prompted = |agents: &mut Agents| {
            let c = &mut agents.chats[0];
            c.session = Some("s".into());
            c.log.push(Entry::User {
                text: "Watch it".into(),
                at: log::now_ms(),
                done: None,
                resumed: false,
            });
            c.turn = Some(7);
            send(agents, SessionUpdate::AgentChunk("WAITING".into()), "m1");
            send(agents, usage("human"), "m1");
            agents.event(
                0,
                AcpEvent::PromptDone {
                    request: 7,
                    stop_reason: "end_turn".into(),
                },
            );
            assert!(!agents.chats[0].working());
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent(Some(ends))], None);
        agents.new_session(&mut tree, Some(0));
        prompted(&mut agents);
        // The monitor fired: the reply, with no prompt open.
        send(&mut agents, SessionUpdate::AgentChunk("FIRED".into()), "m2");
        let c = &mut agents.chats[0];
        assert!(c.working(), "working again");
        assert_eq!(c.state(), ChatState::Working);
        let n = c.log.entries.len();
        assert!(matches!(
            &c.log.entries[n - 2],
            Entry::User { resumed: true, done: None, text, .. } if text == RESUMED
        ));
        assert!(matches!(&c.log.entries[n - 1], Entry::Agent { text } if text == "FIRED"));
        // Two turns: the first's reply is still its answer.
        let rows = log::rows(&c.log.entries, true);
        let turns = rows
            .iter()
            .filter(|r| matches!(r, log::Row::Entry(u) if matches!(c.log.entries[*u], Entry::User { .. })))
            .count();
        assert_eq!(turns, 2);
        // Its end: done, and the line says what began it.
        send(&mut agents, usage("task"), "m2");
        let c = &agents.chats[0];
        assert!(!c.working());
        assert!(matches!(
            &c.log.entries[n - 2],
            Entry::User { resumed: true, done: Some(_), text, .. }
                if text == "The agent resumed on its own: a task reported back"
        ));
        // Stopped: it ends with a note.
        send(
            &mut agents,
            SessionUpdate::ToolCall(ToolCall {
                id: "t".into(),
                title: "Read".into(),
                kind: "read".into(),
                status: "pending".into(),
                content: Vec::new(),
                locations: Vec::new(),
                raw_input: None,
                output: None,
                exit_code: None,
            }),
            "m3",
        );
        assert!(agents.chats[0].working());
        agents.chats[0].clicks.borrow_mut().push(ChatClick::Stop);
        let _ = agents.poll(&mut tree, None);
        assert!(!agents.chats[0].working());
        assert!(matches!(
            agents.chats[0].log.entries.last(),
            Some(Entry::Note { text, .. }) if text == "Stopped"
        ));
        // An agent that can't say when such a turn ends: as before.
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent(None)], None);
        agents.new_session(&mut tree, Some(0));
        prompted(&mut agents);
        send(&mut agents, SessionUpdate::AgentChunk("FIRED".into()), "m2");
        assert!(!agents.chats[0].working());
        assert!(
            !agents.chats[0]
                .log
                .entries
                .iter()
                .any(|e| matches!(e, Entry::User { resumed: true, .. }))
        );
    }

    /// A background subagent (D-1091): its launch ends as it starts, and
    /// says only that; the subagent works on, its messages and steps
    /// under the launch, until it hands back its report, which is then
    /// its report (the handback not a step); one that never hands back
    /// stops with the turn.
    #[test]
    fn a_background_subagent_works_on_until_it_hands_back() {
        fn read(meta: &Value, _: Option<&Value>) -> Subagent {
            Subagent {
                parent: meta["parent"].as_str().map(str::to_string),
                launches: meta["launch"].as_bool().unwrap_or(false),
                background: meta["background"].as_bool().unwrap_or(false),
                hands_back: meta["hands_back"].as_bool().unwrap_or(false),
                report: meta["report"].as_str().map(str::to_string),
            }
        }
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: Some(read),
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].session = Some("s".into());
        let call = |id: &str, title: &str, status: &str| ToolCall {
            id: id.into(),
            title: title.into(),
            kind: "think".into(),
            status: status.into(),
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(json!({ "subagent_type": "explore", "description": title })),
            output: None,
            exit_code: None,
        };
        let send = |agents: &mut Agents, update: SessionUpdate, meta: Value| {
            agents.event(
                0,
                AcpEvent::Update {
                    session_id: "s".into(),
                    update,
                    meta,
                    message_id: None,
                },
            );
        };
        let started = |agents: &mut Agents, id: &str| {
            send(
                agents,
                SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                    id: id.into(),
                    status: Some("completed".into()),
                    content: Some(vec![ToolContent::Text(
                        "Async agent launched successfully.".into(),
                    )]),
                    ..Default::default()
                }),
                json!({ "launch": true, "background": true }),
            );
        };
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("a", "Find the parser", "pending")),
            json!({ "launch": true, "background": true }),
        );
        started(&mut agents, "a");
        let log = &agents.chats[0].log;
        let Some(Entry::Tool { call: launch, .. }) = log.entries.last() else {
            panic!("{:?}", log.entries)
        };
        assert!(log.sub_running(launch), "working after its call ended");
        assert!(log.subagent_rows()[0].running);
        // Its work, then its report handed back.
        let theirs = json!({ "parent": "a" });
        send(
            &mut agents,
            SessionUpdate::AgentChunk("Reading lib.rs.".into()),
            theirs.clone(),
        );
        send(
            &mut agents,
            SessionUpdate::ToolCall(ToolCall {
                kind: "read".into(),
                ..call("r", "Read lib.rs", "completed")
            }),
            theirs.clone(),
        );
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("h", "SubagentHandback", "pending")),
            json!({ "parent": "a", "hands_back": true, "report": "It's in parse.rs." }),
        );
        send(
            &mut agents,
            SessionUpdate::ToolCallUpdate(oxide_acp::ToolCallPatch {
                id: "h".into(),
                status: Some("completed".into()),
                ..Default::default()
            }),
            json!({ "parent": "a", "hands_back": true }),
        );
        let log = &agents.chats[0].log;
        let Some(Entry::Tool { call: launch, .. }) = log.entries.last() else {
            panic!()
        };
        assert!(!log.sub_running(launch));
        assert_eq!(log.children["a"].len(), 2, "the handback isn't a step");
        let mut tab = Log::default();
        log.subagent_log("a", &mut tab).unwrap();
        assert!(matches!(
            tab.entries.last(),
            Some(Entry::Agent { text }) if text == "It's in parse.rs."
        ));
        // Drawn open: its work and its report, not the launch's words.
        let doc = tree.add(Panel::new(Style::default()));
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let log = &mut agents.chats[0].log;
        log.open.insert("sub:a".into());
        log.sync(&mut tree, doc, &clicks, true, &std::env::temp_dir());
        let mut texts = log::tests::all_labels(&mut tree, doc);
        let mut todo = vec![doc];
        while let Some(w) = todo.pop() {
            if let Some(d) = tree.get_mut_quiet::<DocPopup>(w) {
                texts.push(d.plain_text());
            }
            todo.extend(tree.children(w).iter().copied());
        }
        assert!(
            texts.iter().any(|t| t.contains("Reading lib.rs.")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains("Read lib.rs")), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains("It's in parse.rs.")),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("Async agent launched")),
            "{texts:?}"
        );
        // One that never hands back stops with the turn, with no report.
        send(
            &mut agents,
            SessionUpdate::ToolCall(call("b", "Look again", "pending")),
            json!({ "launch": true, "background": true }),
        );
        started(&mut agents, "b");
        assert!(agents.chats[0].log.subagent_rows()[1].running);
        agents.chats[0].log.end_turn();
        let log = &agents.chats[0].log;
        assert!(!log.subagent_rows()[1].running);
        let mut tab = Log::default();
        log.subagent_log("b", &mut tab).unwrap();
        assert!(!tab.entries.iter().any(|e| matches!(e, Entry::Agent { .. })));
    }

    /// Agent Sessions' rows are indented by what they're under: a
    /// project's sessions one level in from it, their subagents one more.
    /// The list hides its root and draws each row a level shallower, so
    /// the root's children are at depth 1, as in a `FileTree`.
    #[test]
    fn sessions_are_indented_under_their_project() {
        let mut b = PanelTree::default();
        let p = b.project("here", "Opened as project", PanelRow::Project(None));
        let s = b.node(p, "Session", None, PanelRow::Session("s".into()));
        let sub = b.node(s, "Subagent", None, PanelRow::Root);
        let depths: Vec<u16> = [p, s, sub]
            .iter()
            .map(|&n| b.nodes[n as usize].depth)
            .collect();
        assert_eq!(depths, [1, 2, 3]);
    }

    /// Agent Sessions as Air's (D-1077): each session's files under it,
    /// remembered with it (and kept while its edits replay, gone once
    /// undone); other projects' sessions after this one's, opened in
    /// their own window.
    #[test]
    fn sessions_list_their_files_and_other_projects() {
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let root = PathBuf::from("/p/here");
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(root.clone(), vec![agent], None);
        let list = tree.add(TreeView::new(FileTree {
            root: Default::default(),
            nodes: vec![root_node(Vec::new())],
            mounts: Vec::new(),
        }));
        let top = tree.add(Panel::new(Style::default()));
        *agents.panel.borrow_mut() = Some((top, list));
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].session = Some("s".into());
        agents.chats[0].record.id = "s".into();
        // Remembered with a file from before (its edits not replayed).
        agents.chats[0].record.files = vec![Touched {
            path: root.join("old.rs"),
            added: 1,
            removed: 0,
            created: false,
            deleted: false,
        }];
        agents.records.push(agents.chats[0].record.clone());
        add_step(
            &mut agents.chats[0],
            &root.join("src/main.rs"),
            (Some("a\n".into()), "b\nc\n".into()),
        );
        add_step(
            &mut agents.chats[0],
            &root.join("new.rs"),
            (None, "x\n".into()),
        );
        let other = PathBuf::from("/p/there");
        agents.others = vec![(
            other.clone(),
            vec![Record {
                id: "o".into(),
                agent: "fake".into(),
                title: "Elsewhere".into(),
                files: vec![Touched {
                    path: other.join("lib.rs"),
                    added: 2,
                    removed: 3,
                    created: false,
                    deleted: false,
                }],
                ..Default::default()
            }],
        )];
        agents.panel_dirty = true;
        agents.poll(&mut tree, None);
        let files: Vec<&Path> = agents.records[0]
            .files
            .iter()
            .map(|f| f.path.as_path())
            .collect();
        assert_eq!(
            files,
            [
                root.join("old.rs"),
                root.join("src/main.rs"),
                root.join("new.rs")
            ],
            "remembered over what was"
        );
        let file = |p: PathBuf, root: Option<PathBuf>, id: &str| PanelRow::File {
            root,
            id: id.into(),
            path: p,
        };
        assert_eq!(
            agents.panel_rows,
            [
                PanelRow::Root,
                PanelRow::Project(None),
                PanelRow::Session("s".into()),
                file(root.join("old.rs"), None, "s"),
                file(root.join("src/main.rs"), None, "s"),
                file(root.join("new.rs"), None, "s"),
                PanelRow::Project(Some(other.clone())),
                PanelRow::Other {
                    root: other.clone(),
                    id: "o".into(),
                },
                file(other.join("lib.rs"), Some(other.clone()), "o"),
            ]
        );
        let v = tree.get_mut_quiet::<TreeView>(list).unwrap();
        // Both projects open by themselves, and the open session; the
        // other project's session stays closed.
        assert_eq!(v.row_count(), 7);
        assert_eq!(v.node_name(4), Some("main.rs  src"));
        assert_eq!(
            v.node_details()[4].as_deref(),
            Some(&["+2".to_string(), "\u{2212}1".to_string()][..])
        );
        assert_eq!(
            v.node_details()[5].as_deref(),
            Some(&[String::new(), "+1".to_string()][..]),
            "a lone count at the right"
        );
        assert!(v.node_name(6).unwrap().starts_with("there  "));
        // Undone: the file goes from what's remembered.
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::UndoFile(root.join("new.rs")));
        agents.poll(&mut tree, None);
        assert!(
            !agents.records[0]
                .files
                .iter()
                .any(|f| f.path == root.join("new.rs"))
        );
        // An open session's file: its diff, its tab shown.
        agents.panel_clicks.borrow_mut().push(PanelClick::Open(4));
        let out = agents.poll(&mut tree, None);
        assert!(out.iter().any(|e| matches!(e, Effect::ShowTab { .. })));
        assert!(
            out.iter()
                .any(|e| matches!(e, Effect::Review { path, .. } if path.ends_with("src/main.rs"))),
            "{out:?}"
        );
        // Another project's session: opened here (D-1084), its agent's
        // own process for that project; its file then shows its diff
        // there, the tab shown.
        let k = agents
            .panel_rows
            .iter()
            .position(|r| matches!(r, PanelRow::Other { .. }))
            .unwrap();
        agents.panel_clicks.borrow_mut().push(PanelClick::Open(k));
        let out = agents.poll(&mut tree, None);
        assert!(
            out.iter()
                .any(|e| matches!(e, Effect::ShowTab { title, .. } if title == "Elsewhere")),
            "{out:?}"
        );
        let c = agents.chats.last().unwrap();
        assert_eq!(c.home.as_deref(), Some(other.as_path()));
        assert_eq!(c.slot, agents.agents.len(), "a process of its own");
        assert_eq!(agents.away, [(0, other.clone())]);
        let away = agents.chats.len() - 1;
        assert!(agents.is_away(away));
        assert!(
            matches!(&agents.ask(away, Ask::CommitMessage)[..],
                [Effect::Notice(n)] if n.contains("own window")),
            "not this project's to commit"
        );
        // Opened again: the same chat.
        let out = agents.open_away(&mut tree, &other, "o");
        assert!(matches!(&out[..], [Effect::ShowTab { .. }]));
        assert_eq!(agents.chats.len(), away + 1);
        agents
            .panel_clicks
            .borrow_mut()
            .push(PanelClick::Open(k + 1));
        let out = agents.poll(&mut tree, None);
        assert!(
            out.iter().any(|e| matches!(e, Effect::ShowTab { .. })),
            "{out:?}"
        );
        // A project's row right-clicked: its menu (D-1116), this
        // project's and another's.
        for (n, want) in [(1, None), (k - 1, Some(other.clone()))] {
            assert_eq!(agents.panel_rows[n], PanelRow::Project(want.clone()));
            if let Some(v) = tree.get_mut_quiet::<TreeView>(list) {
                v.select_node(n as u32);
            }
            agents
                .panel_clicks
                .borrow_mut()
                .push(PanelClick::Menu((3.0, 4.0)));
            let out = agents.poll(&mut tree, None);
            assert!(
                out.iter().any(|e| matches!(e,
                    Effect::ProjectMenu { project, at: (3.0, 4.0) } if *project == want)),
                "{out:?}"
            );
        }
        // New Session there: it works in that project, with the agent's
        // process for it; in this one's own folder, it's this project's.
        let out = agents.new_session_in(&mut tree, Some(&other), Some(0));
        assert!(matches!(&out[..], [Effect::ShowTab { title, .. }] if title == "New Session"));
        let c = agents.chats.last().unwrap();
        assert_eq!(c.home.as_deref(), Some(other.as_path()));
        assert_eq!(
            c.slot,
            agents.agents.len(),
            "the same process as its others"
        );
        assert!(c.record.id.is_empty());
        assert_eq!(agents.cwd_of(agents.chats.len() - 1), other);
        agents.new_session_in(&mut tree, Some(&root), Some(0));
        let c = agents.chats.last().unwrap();
        assert_eq!((c.home.as_deref(), c.slot), (None, 0));
    }

    /// Several sessions selected in Agent Sessions: the selection is of
    /// sessions (other rows in it don't count), stays with them as the
    /// list changes though their titles repeat, and they're deleted
    /// together, whichever projects they're of.
    #[test]
    fn several_sessions_are_selected_and_deleted() {
        let worktree = |name: &str| SessionWorktree {
            tree: oxide_git::worktree::Worktree {
                path: std::env::temp_dir().join(format!("oxide-none-{name}")),
                branch: name.into(),
                base: String::new(),
            },
            cwd: PathBuf::new(),
            // No repository: nothing is removed.
            repo: std::env::temp_dir().join("oxide-no-such-repository"),
        };
        // Titles all alike; newest first, so "a" leads.
        let record = |id: &str, updated: u64, tree: Option<&str>| Record {
            id: id.into(),
            title: "Same".into(),
            updated,
            worktree: tree.map(worktree),
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(PathBuf::from("/p/here"), Vec::new(), None);
        let list = tree.add(
            TreeView::new(FileTree {
                root: Default::default(),
                nodes: vec![root_node(Vec::new())],
                mounts: Vec::new(),
            })
            .multi_select(),
        );
        let top = tree.add(Panel::new(Style::default()));
        *agents.panel.borrow_mut() = Some((top, list));
        agents.records = vec![
            record("a", 9, Some("one")),
            record("b", 8, Some("one")),
            record("c", 7, Some("two")),
            record("d", 6, None),
        ];
        let other = std::env::temp_dir().join(format!("oxide-no-project-{}", std::process::id()));
        agents.others = vec![(other.clone(), vec![record("o", 5, None)])];
        agents.sync_panel(&mut tree);
        let node = |agents: &Agents, id: &str| {
            let is = |r: &PanelRow| match r {
                PanelRow::Session(i) | PanelRow::Other { id: i, .. } => i == id,
                _ => false,
            };
            agents.panel_rows.iter().position(is).unwrap() as u32
        };
        let ids = |agents: &Agents, tree: &mut WidgetTree| -> Vec<String> {
            let s = agents.selected_sessions(tree);
            s.into_iter().map(|s| s.id).collect()
        };
        // Row 1 is the project's own.
        let sel = RowSelection {
            main: node(&agents, "c"),
            others: vec![1, node(&agents, "b"), node(&agents, "o")],
            anchor: None,
        };
        let v = tree.get_mut_quiet::<TreeView>(list).unwrap();
        v.set_row_selection(sel);
        assert_eq!(ids(&agents, &mut tree), ["b", "c", "o"]);
        // A session joins the list above them.
        agents.records.push(record("new", 10, None));
        agents.panel_dirty = true;
        agents.sync_panel(&mut tree);
        assert_eq!(ids(&agents, &mut tree), ["b", "c", "o"], "the same ones");
        // The menu and ⌫ are for them all.
        agents
            .panel_clicks
            .borrow_mut()
            .extend([PanelClick::Menu((1.0, 2.0)), PanelClick::Delete]);
        let out = agents.poll(&mut tree, None);
        let chosen = out
            .iter()
            .find_map(|e| match e {
                Effect::DeleteSessions(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(chosen.len(), 3);
        assert!(out.iter().any(|e| matches!(e,
            Effect::SessionsMenu { sessions, at: (1.0, 2.0) } if *sessions == chosen)));
        // "b"'s worktree is "a"'s too, so only "c"'s goes.
        assert_eq!(agents.worktrees_of(&chosen), 1);
        // The main one deleted elsewhere: no other row takes its place.
        agents.delete(&["c".into()]);
        agents.sync_panel(&mut tree);
        assert_eq!(ids(&agents, &mut tree), ["b", "o"]);
        agents.delete_sessions(&chosen);
        let left: Vec<&str> = agents.records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(left, ["a", "d", "new"]);
    }

    /// An agent's command is worked out for the session's project as it
    /// starts (D-1089), so the project's package manager fetches it: the
    /// one the app started with isn't run.
    #[test]
    fn agents_resolve_their_command_for_the_project() {
        if find_program("sh").is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("oxide-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        fn resolve(root: &Path) -> Result<AgentCommand, String> {
            Ok(AgentCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    r#"printf '%s' "$1" > "$1/resolved"; cat > /dev/null"#.into(),
                    "sh".into(),
                    root.display().to_string(),
                ],
                env: Vec::new(),
            })
        }
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "touch started-at-launch".into()],
                env: Vec::new(),
            }),
            resolve: Some(resolve),
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(root.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !root.join("resolved").is_file() && std::time::Instant::now() < end {
            agents.poll(&mut tree, Some(wake.clone()));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let said = std::fs::read_to_string(root.join("resolved")).unwrap_or_default();
        assert_eq!(said, root.display().to_string());
        assert!(!root.join("started-at-launch").exists());
        for rt in agents.runtimes.iter_mut().filter_map(Option::take) {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Another project's session opened here (D-1084): its agent runs in
    /// that project, without this project's environment or the IDE's
    /// tools; it may write there but not here; its record goes to that
    /// project's file.
    #[test]
    fn another_projects_session_works_in_its_own_project() {
        let dir = std::env::temp_dir().join(format!("oxide-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (here, there) = (dir.join("here"), dir.join("there"));
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&there).unwrap();
        let log = dir.join("calls.log");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"'$sid'","update":'"$1"'}}}}'; }}
printf 'pwd %s\n' "$(pwd -P)" >> '{log}'
printf 'env %s\n' "$AWAY_TEST_ENV" >> '{log}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  sid=$(printf '%s' "$line" | sed -n 's/.*"sessionId":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true,"mcpCapabilities":{{"acp":true}}}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/load"'*) printf 'load %s\n' "$line" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{}}}}' ;;
    *'"session/prompt"'*)
      say '{{"jsonrpc":"2.0","id":901,"method":"fs/write_text_file","params":{{"sessionId":"'$sid'","path":"{there}/made.rs","content":"x"}}}}'
      say '{{"jsonrpc":"2.0","id":902,"method":"fs/write_text_file","params":{{"sessionId":"'$sid'","path":"{here}/sneaky.rs","content":"x"}}}}'
      up '{{"sessionUpdate":"tool_call","toolCallId":"c'$id'","title":"Edit","kind":"edit","status":"completed","content":[{{"type":"diff","path":"{there}/a.rs","oldText":"one","newText":"two"}}]}}'
      up '{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"Done."}}}}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
  esac
done"#,
            log = log.display(),
            here = here.display(),
            there = there.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(here.clone(), vec![agent], None);
        // This project's environment (a build folder) isn't for it.
        agents.set_env(vec![("AWAY_TEST_ENV".into(), "here".into())]);
        agents.others = vec![(
            there.clone(),
            vec![Record {
                id: "t1".into(),
                agent: "fake".into(),
                title: "Over there".into(),
                ..Default::default()
            }],
        )];
        let out = agents.open_away(&mut tree, &there, "t1");
        assert!(matches!(&out[..], [Effect::ShowTab { .. }]), "{out:?}");
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        let mut effects: Vec<Effect> = Vec::new();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut sent = false;
        loop {
            effects.extend(agents.poll(&mut tree, Some(wake.clone())));
            let c = &agents.chats[0];
            if !sent && c.session.is_some() && c.opening.is_none() {
                set_composer(&mut tree, c.composer, "change a.rs");
                c.clicks.borrow_mut().push(ChatClick::Send);
                sent = true;
            }
            if sent && c.turn.is_none() && !c.changes.is_empty() {
                break;
            }
            assert!(std::time::Instant::now() < end, "timed out: {effects:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let writes: Vec<&Path> = effects
            .iter()
            .filter_map(|e| match e {
                Effect::Write { path, .. } => Some(path.as_path()),
                _ => None,
            })
            .collect();
        assert_eq!(writes, [there.join("made.rs")], "here's write refused");
        assert_eq!(
            agents.away_root_of(&there.join("made.rs")),
            Some(there.clone())
        );
        assert_eq!(agents.away_root_of(&here.join("a.rs")), None);
        let calls = std::fs::read_to_string(&log).unwrap();
        let real = std::fs::canonicalize(&there).unwrap();
        assert!(
            calls.contains(&format!("pwd {}\n", real.display())),
            "started in its project: {calls}"
        );
        assert!(
            calls.contains("env \n"),
            "without this project's environment: {calls}"
        );
        let load = calls.lines().find(|l| l.starts_with("load ")).unwrap();
        assert!(
            load.contains(&format!("\"cwd\":\"{}\"", there.display())),
            "{load}"
        );
        assert!(
            !load.contains(crate::agent_tools::SERVER_ID),
            "not offered the IDE's tools: {load}"
        );
        // Its record, with the file it changed, is in its project's file.
        let store = sessions::store_of(&there).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
        let rec = records_from_json(&v)
            .into_iter()
            .find(|r| r.id == "t1")
            .unwrap();
        assert_eq!(rec.title, "Over there");
        assert!(
            rec.files.iter().any(|f| f.path == there.join("a.rs")),
            "{rec:?}"
        );
        assert!(agents.records.is_empty(), "not in this project's");
        let _ = std::fs::remove_file(&store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A summary and a commit message written out of sight (D-1077): the
    /// session forked, the fork put in a planning mode, asked, its answer
    /// taken and the fork deleted; the session's own log has no new
    /// message of yours. The Commit window's Generate asks a new session
    /// with the diff. A hidden session's writes are refused.
    #[test]
    fn summaries_and_commit_messages_are_written_out_of_sight() {
        let dir = std::env::temp_dir().join(format!("oxide-asks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("calls.log");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"'$sid'","update":'"$1"'}}}}'; }}
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  sid=$(printf '%s' "$line" | sed -n 's/.*"sessionId":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":false,"sessionCapabilities":{{"fork":{{}},"delete":{{}}}}}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) printf 'new s%s\n' "$id" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s'$id'"}}}}' ;;
    *'"session/fork"'*) printf 'fork %s\n' "$sid" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"f'$id'","modes":{{"currentModeId":"default","availableModes":[{{"id":"default","name":"Default"}},{{"id":"plan","name":"Plan"}}]}}}}}}' ;;
    *'"session/set_mode"'*) printf 'mode %s\n' "$sid" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{}}}}' ;;
    *'"session/delete"'*) printf 'delete %s\n' "$sid" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{}}}}' ;;
    *'"session/prompt"'*'commit message'*) printf 'asked %s\n' "$sid" >> '{log}'
      say '{{"jsonrpc":"2.0","id":99,"method":"fs/write_text_file","params":{{"sessionId":"'$sid'","path":"{root}/sneaky.rs","content":"x"}}}}'
      up '{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"```\nAdd the parser\n\nIt reads a.rs.\n```"}}}}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
    *'"session/prompt"'*'Summarize'*) up '{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"It changed a.rs."}}}}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
    *'"session/prompt"'*) up '{{"sessionUpdate":"tool_call","toolCallId":"c'$id'","title":"Edit","kind":"edit","status":"completed","content":[{{"type":"diff","path":"{root}/a.rs","oldText":"one","newText":"two"}}]}}'
      up '{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"Done."}}}}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
  esac
done"#,
            log = log.display(),
            root = dir.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        set_composer(&mut tree, agents.chats[0].composer, "change a.rs");
        agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
        let mut effects: Vec<Effect> = Vec::new();
        type Done = dyn Fn(&Agents, &[Effect]) -> bool;
        fn wait(
            agents: &mut Agents,
            tree: &mut WidgetTree,
            effects: &mut Vec<Effect>,
            wake: &std::sync::Arc<dyn Fn() + Send + Sync>,
            f: &Done,
        ) {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents, effects) && std::time::Instant::now() < end {
                effects.extend(agents.poll(tree, Some(wake.clone())));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents, effects), "timed out: {effects:?}");
        }
        macro_rules! until {
            ($agents:expr, $f:expr) => {
                wait($agents, &mut tree, &mut effects, &wake, $f)
            };
        }
        until!(&mut agents, &|a, _| {
            a.chats[0].turn.is_none() && !a.chats[0].changes.is_empty()
        });
        let entries = agents.chats[0].log.entries.len();
        // Asked for a commit message: a fork, in its planning mode.
        let out = agents.ask(0, Ask::CommitMessage);
        assert!(matches!(&out[..], [Effect::Notice(n)] if n.contains("commit message")));
        until!(&mut agents, &|_, e| {
            e.iter().any(|e| matches!(e, Effect::CommitMessage { .. }))
        });
        let (message, files) = effects
            .iter()
            .find_map(|e| match e {
                Effect::CommitMessage { message, files } => Some((message.clone(), files.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            message, "Add the parser\n\nIt reads a.rs.",
            "without its fence"
        );
        assert_eq!(files, [dir.join("a.rs")]);
        assert!(
            !effects.iter().any(|e| matches!(e, Effect::Write { .. })),
            "its write refused: {effects:?}"
        );
        assert_eq!(
            agents.chats[0].log.entries.len(),
            entries,
            "nothing added to the session's log"
        );
        // Asked for a summary: a card in the log, remembered.
        agents.ask(0, Ask::Summary);
        until!(&mut agents, &|a, _| a.chats[0].record.summary.is_some());
        assert_eq!(
            agents.chats[0].record.summary.as_deref(),
            Some("It changed a.rs.")
        );
        assert!(matches!(
            agents.chats[0].log.entries.last(),
            Some(Entry::Summary { text }) if text == "It changed a.rs."
        ));
        // The Commit window's Generate: a new session, given the diff.
        let diff = oxide_vcs::unified_text("a.rs", Some("one\n"), Some("two\n"));
        agents.generate_commit_message(&diff, vec![dir.join("a.rs")]);
        assert!(agents.writing_commit_message());
        effects.clear();
        until!(&mut agents, &|_, e| {
            e.iter().any(|e| matches!(e, Effect::CommitMessage { .. }))
        });
        assert!(!agents.writing_commit_message());
        // Give the last delete a moment to be logged.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let calls = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = calls.lines().collect();
        let first = lines[0].strip_prefix("new ").unwrap();
        assert_eq!(lines[1], format!("fork {first}"), "{calls}");
        assert!(lines[2].starts_with("mode f"), "a planning mode: {calls}");
        assert!(lines[3].starts_with("asked f"), "{calls}");
        assert!(lines[4].starts_with("delete f"), "then deleted: {calls}");
        // The summary's fork, and the Commit window's new session, go too.
        let deletes = lines.iter().filter(|l| l.starts_with("delete ")).count();
        assert_eq!(deletes, 3, "{calls}");
        assert!(!dir.join("sneaky.rs").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_compaction_is_a_line_not_your_message() {
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        agents.new_session(&mut tree, Some(0));
        let users = |a: &Agents| -> Vec<String> {
            a.chats[0]
                .log
                .entries
                .iter()
                .filter_map(|e| match e {
                    Entry::User { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        agents.update(0, SessionUpdate::UserChunk("first".into()));
        agents.update(0, SessionUpdate::AgentChunk("ok".into()));
        let compaction = |status: &str| SessionUpdate::Compaction {
            id: "k1".into(),
            status: status.into(),
            error: None,
        };
        agents.update(0, compaction("in_progress"));
        agents.update(
            0,
            SessionUpdate::UserChunk("This session is being continued…".into()),
        );
        agents.update(0, compaction("completed"));
        agents.update(0, SessionUpdate::AgentChunk("done".into()));
        assert_eq!(users(&agents), ["first"], "the summary isn't yours");
        let lines: Vec<&str> = agents.chats[0]
            .log
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Compaction { status, .. } => Some(status.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(lines, ["completed"], "one line, its status updated");
        agents.update(0, SessionUpdate::UserChunk("second".into()));
        agents.chats[0].log.push(Entry::User {
            text: "third".into(),
            at: 0,
            done: None,
            resumed: false,
        });
        agents.update(0, SessionUpdate::UserChunk(" more".into()));
        assert_eq!(users(&agents), ["first", "third", " more"]);
        // Shown when the turn's work folds too.
        let e = &agents.chats[0].log.entries;
        // (After the note that the agent can't start.)
        assert!(matches!(e[3], Entry::Compaction { .. }), "{e:#?}");
        assert_eq!(
            log::rows(&e[..5], false),
            [
                log::Row::Entry(0),
                log::Row::Entry(1),
                log::Row::Turn(1, 2, 3),
                log::Row::Entry(3),
                log::Row::Entry(4)
            ]
        );
    }

    /// An agent's question (D-322): asked to put decisions to you (the
    /// instruction in `session/new`, for an agent that takes a system
    /// prompt), it sends a form; the card shows above the composer with
    /// the keys on it, Enter picks then submits, and the agent gets the
    /// answer and the log the line; next time Escape skips it.
    #[cfg(unix)]
    #[test]
    fn an_agents_question_is_answered_in_a_card() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-ask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("wire.log");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
pid=
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{{"systemPrompt":{{}}}}}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) printf '%s\n' "$line" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s1"}}}}' ;;
    *'"session/prompt"'*) pid=$id
      say '{{"jsonrpc":"2.0","id":"q'$id'","method":"elicitation/create","params":{{"mode":"form","sessionId":"s1","toolCallId":"t1","message":"Which layout?","requestedSchema":{{"type":"object","properties":{{"question_0":{{"type":"string","title":"Layout","oneOf":[{{"const":"List","title":"List (Recommended)"}},{{"const":"Grid","title":"Grid"}}]}},"question_0_custom":{{"type":"string","title":"Other"}}}}}}}}}}' ;;
    *'"action"'*) printf '%s\n' "$line" >> '{log}'
      say '{{"jsonrpc":"2.0","id":'$pid',"result":{{"stopReason":"end_turn"}}}}' ;;
  esac
done"#,
            log = log.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        let wire = || std::fs::read_to_string(&log).unwrap_or_default();
        let ask = |agents: &mut Agents, tree: &mut WidgetTree| {
            set_composer(tree, agents.chats[0].composer, "Build it");
            agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
            until(agents, tree, &|a| a.chats[0].card.is_some());
        };
        ask(&mut agents, &mut tree);
        assert!(
            // Whatever order serde_json keeps keys in (D-384).
            wire().contains(r#""systemPrompt":{"#)
                && wire().contains(r#""text":"You're working inside an IDE"#),
            "{}",
            wire()
        );
        let c = &agents.chats[0];
        assert!(
            matches!(c.log.entries.last(), Some(Entry::Question { answered: None, title, .. }) if title == "Which layout?")
        );
        // Waiting for an answer (D-474): its tab shows a dot, not the
        // spinner, and Agent Sessions says so.
        let container = agents.chats[0].container;
        assert_eq!(agents.tab_states(), [(container, false, true)]);
        assert_eq!(agents.chats[0].state(), ChatState::NeedsInput);
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.shown_states[0].2, ChatState::NeedsInput);
        let c = &agents.chats[0];
        let body = c.card.as_ref().unwrap().body();
        assert_eq!(tree.focused(), Some(body), "the keys on the card");
        // Enter picks the highlighted option (List); again, submits.
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        until(&mut agents, &mut tree, &|a| a.chats[0].card.is_none());
        until(&mut agents, &mut tree, &|_| {
            wire().contains(r#""action":"accept""#)
        });
        assert!(
            wire().contains(r#""content":{"question_0":"List"}"#),
            "{}",
            wire()
        );
        assert!(
            agents.chats[0]
                .log
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Question { answered: Some(a), .. } if a == "List"))
        );
        assert_eq!(
            tree.focused(),
            Some(agents.chats[0].composer),
            "back to the prompt"
        );
        // Next time: Escape skips (the agent goes on without an answer).
        until(&mut agents, &mut tree, &|a| a.chats[0].turn.is_none());
        // Answered and done: idle, no dot, nothing beside it.
        assert_eq!(agents.tab_states(), [(container, false, false)]);
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.shown_states[0].2, ChatState::Idle);
        ask(&mut agents, &mut tree);
        tree.perform_action(&oxide_ui::kit::actions::CANCEL);
        until(&mut agents, &mut tree, &|_| {
            wire().contains(r#""action":"decline""#)
        });
        assert!(
            agents.chats[0]
                .log
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Question { answered: Some(a), .. } if a == "Skipped"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stop from a phone while the agent waits on a question (D-1797984414) closes
    /// the question, and the prompt queued behind it goes.
    #[cfg(unix)]
    #[test]
    fn a_phone_stops_a_turn_that_waits_on_a_question() {
        use oxide_companion_proto::act::ActKind;
        use oxide_companion_proto::msg::{EntryBody, Scopes, SessionState};
        let dir = std::env::temp_dir().join(format!("oxide-phone-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = r#"say() { printf '%s\n' "$1"; }
up() { say '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":'"$1"'}}'; }
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{"jsonrpc":"2.0","id":'$id',"result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"fake"}}}' ;;
    *'"session/new"'*) say '{"jsonrpc":"2.0","id":'$id',"result":{"sessionId":"s1","modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"Default"}]}}}' ;;
    *'"session/prompt"'*'see the question'*) up '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Got it."}}' ;;
    *'"session/cancel"'*) say '{"jsonrpc":"2.0","id":'$turn',"result":{"stopReason":"cancelled"}}' ;;
    *'"session/prompt"'*)
      turn=$id
      up '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Your call."}}'
      up '{"sessionUpdate":"tool_call","toolCallId":"t1","title":"Which layout?","kind":"other","status":"pending"}'
      say '{"jsonrpc":"2.0","id":7,"method":"elicitation/create","params":{"mode":"form","sessionId":"s1","toolCallId":"t1","message":"Which layout?","requestedSchema":{"type":"object","properties":{"question_0":{"type":"string","title":"Layout","oneOf":[{"const":"List","title":"List"},{"const":"Grid","title":"Grid"}]},"question_0_custom":{"type":"string","title":"Other"}}}}}' ;;
  esac
done"#;
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script.into()],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &["default"],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        agents.send_text(0, "Build it");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while agents.chats[0].asks.is_empty() && std::time::Instant::now() < end {
            agents.poll(&mut tree, Some(wake.clone()));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let prompt = ActKind::Prompt {
            text: "I don't see the question".into(),
            media: Vec::new(),
        };
        agents
            .remote_act("s1", &prompt, &Scopes::DEFAULT, "Phone")
            .unwrap();
        agents.poll(&mut tree, Some(wake.clone()));
        // It waits behind the question.
        assert_eq!(agents.remote_sessions()[0].state, SessionState::Waiting);
        assert_eq!(agents.chats[0].queued.len(), 1);
        agents
            .remote_act("s1", &ActKind::Stop {}, &Scopes::DEFAULT, "Phone")
            .unwrap();
        let replied = |a: &Agents| {
            a.remote_transcript("s1").unwrap().iter().any(
                |e| matches!(&e.body, EntryBody::Agent { markdown, .. } if markdown == "Got it."),
            )
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !replied(&agents) && std::time::Instant::now() < end {
            agents.poll(&mut tree, Some(wake.clone()));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let t = agents.remote_transcript("s1").unwrap();
        assert!(replied(&agents), "{t:#?}");
        assert!(agents.chats[0].queued.is_empty() && agents.chats[0].asks.is_empty());
        assert!(
            t.iter().any(|e| matches!(
                &e.body,
                EntryBody::Question { answered: Some(a), .. } if a == "Canceled"
            )),
            "{t:#?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plan for review (D-323): an agent leaving plan mode asks on a
    /// `switch_mode` call that carries the plan; the card shows it, the
    /// log waits; Request changes answers the reject option and sends what
    /// you typed once the agent has stopped; Accept and use auto mode
    /// answers that option.
    #[cfg(unix)]
    #[test]
    fn a_plan_is_reviewed_in_a_card() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("wire.log");
        let script = format!(
            r##"say() {{ printf '%s\n' "$1"; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":'"$1"'}}}}'; }}
pid=
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s1"}}}}' ;;
    *'"session/prompt"'*) pid=$id; printf '%s\n' "$line" >> '{log}'
      up '{{"sessionUpdate":"tool_call","toolCallId":"t'$id'","title":"Approve Plan","kind":"switch_mode","status":"pending","content":[{{"type":"content","content":{{"type":"text","text":"# Plan\n\n1. Add a SQLite store"}}}}]}}'
      say '{{"jsonrpc":"2.0","id":"p'$id'","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"t'$id'","title":"Ready to code?"}},"options":[{{"optionId":"exit-plan-auto","name":"Yes, and use auto mode","kind":"allow_always"}},{{"optionId":"exit-plan-default","name":"Yes, manually approve edits","kind":"allow_once"}},{{"optionId":"reject","name":"No, keep planning","kind":"reject_once"}}]}}}}' ;;
    *'"outcome"'*) printf '%s\n' "$line" >> '{log}'
      case "$line" in
        *reject*) say '{{"jsonrpc":"2.0","id":'$pid',"result":{{"stopReason":"cancelled"}}}}' ;;
        *) say '{{"jsonrpc":"2.0","id":'$pid',"result":{{"stopReason":"end_turn"}}}}' ;;
      esac ;;
  esac
done"##,
            log = log.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        let wire = || std::fs::read_to_string(&log).unwrap_or_default();
        set_composer(&mut tree, agents.chats[0].composer, "Plan the store");
        agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
        until(&mut agents, &mut tree, &|a| a.chats[0].plan_card.is_some());
        assert!(agents.chats[0].log.entries.iter().any(|e| matches!(
            e,
            Entry::Permission {
                plan: true,
                answered: None,
                ..
            }
        )));
        // Request changes: typed, sent with Enter.
        let card = agents.chats[0].plan_card.as_mut().unwrap();
        tree.set_focus(card.primary());
        let request = card.request;
        tree.get_mut::<FlatButton>(request).unwrap();
        // (Its click, as the card's own state.)
        card.request_changes();
        agents.poll(&mut tree, Some(wake.clone()));
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "Use Postgres instead".into(),
        )));
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        until(&mut agents, &mut tree, &|_| {
            wire().contains(r#""optionId":"reject""#)
        });
        // Stopped, then the changes go as the next prompt.
        until(&mut agents, &mut tree, &|_| {
            wire().contains("Use Postgres instead")
        });
        assert!(agents.chats[0].log.entries.iter().any(
            |e| matches!(e, Entry::Permission { answered: Some(a), .. } if a == "Changes requested")
        ));
        // The new plan: accepted with auto mode (the default button).
        until(&mut agents, &mut tree, &|a| a.chats[0].plan_card.is_some());
        let primary = agents.chats[0].plan_card.as_ref().unwrap().primary();
        assert_eq!(tree.focused(), primary, "Enter accepts");
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        until(&mut agents, &mut tree, &|_| {
            wire().contains(r#""optionId":"exit-plan-auto""#)
        });
        until(&mut agents, &mut tree, &|a| {
            a.chats[0].plan_card.is_none() && a.chats[0].turn.is_none()
        });
        assert!(agents.chats[0].log.entries.iter().any(|e| matches!(e, Entry::Permission { answered: Some(a), .. } if a == "Accept and use auto mode")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A remembered session reopened (D-321): a skeleton stands in the
    /// transcript's place while the agent loads it, the replay hidden;
    /// once the load answers, the transcript shows with the replay and the
    /// skeleton goes.
    #[cfg(unix)]
    #[test]
    fn a_loading_session_shows_a_skeleton() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-skel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = r#"say() { printf '%s\n' "$1"; }
up() { say '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s9","update":'"$1"'}}'; }
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{"jsonrpc":"2.0","id":'$id',"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true},"agentInfo":{"name":"fake"}}}' ;;
    *'"session/load"'*)
      up '{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"Earlier question"}}'
      up '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Earlier answer"}}'
      sleep 0.4
      say '{"jsonrpc":"2.0","id":'$id',"result":{}}' ;;
  esac
done"#;
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script.into()],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let store = dir.join("agents.json");
        std::fs::write(
            &store,
            serde_json::to_string(&json!([{
                "id": "s9", "agent": "fake", "title": "Earlier", "created": 1, "updated": 1
            }]))
            .unwrap(),
        )
        .unwrap();
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], Some(store));
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.open_record(&mut tree, 0);
        agents.poll(&mut tree, Some(wake.clone()));
        let c = &agents.chats[0];
        assert!(c.loading);
        assert!(!tree.is_hidden(c.skeleton) && tree.is_hidden(c.scroll));
        assert!(!tree.is_hidden(c.header), "the header shows over it");
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        // The replay arrives behind the skeleton.
        until(&mut agents, &mut tree, &|a| !a.chats[0].log.is_empty());
        let c = &agents.chats[0];
        assert!(c.loading && !tree.is_hidden(c.skeleton) && tree.is_hidden(c.scroll));
        // Loaded: the transcript, the skeleton gone.
        until(&mut agents, &mut tree, &|a| !a.chats[0].loading);
        agents.poll(&mut tree, Some(wake.clone()));
        let c = &agents.chats[0];
        assert!(tree.is_hidden(c.skeleton) && !tree.is_hidden(c.scroll));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session end to end with a stand-in agent (a shell script): a
    /// prompt typed while the session starts and one while the agent works
    /// wait in the queue and go in turn; a selection goes with the first
    /// as embedded text; the agent's usage, commands and a finished edit
    /// show (its changes bar); the session can be renamed and deleted.
    #[cfg(unix)]
    /// An agent that asks for a sign-in (S21): the chat waits, the ways
    /// are offered, and once signed in its session opens.
    #[test]
    fn an_agent_asks_for_a_sign_in() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-auth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let flag = dir.join("signed-in");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{}},"authMethods":[{{"id":"login","name":"Log in"}}],"agentInfo":{{"name":"fake","version":"9"}}}}}}' ;;
    *'"authenticate"'*) touch '{flag}'; say '{{"jsonrpc":"2.0","id":'$id',"result":{{}}}}' ;;
    *'"session/new"'*) if [ -f '{flag}' ]; then say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s1"}}}}'; else say '{{"jsonrpc":"2.0","id":'$id',"error":{{"code":-32000,"message":"Authentication required"}}}}'; fi ;;
  esac
done"#,
            flag = flag.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: Some("FAKE_API_KEY"),
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let mut effects = Vec::new();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !agents.chats[0].needs_sign_in && std::time::Instant::now() < end {
            effects.extend(agents.poll(&mut tree, Some(wake.clone())));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(agents.chats[0].needs_sign_in, "waits for a sign-in");
        let methods = effects
            .iter()
            .find_map(|e| match e {
                Effect::SignIn { methods, .. } => Some(methods.clone()),
                _ => None,
            })
            .expect("the ways offered");
        assert_eq!(methods[0].id, "login");
        assert_eq!(
            agents.with_api_keys(),
            [("fake", "Fake".to_string(), "FAKE_API_KEY")]
        );
        // Test Connection while it runs: its name, version and ways.
        let said = agents.test_connection(0);
        assert!(
            matches!(&said[0], Effect::Notice(n) if n.contains("fake 9") && n.contains("Log in"))
        );
        agents.authenticate(0, "login");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while agents.chats[0].session.is_none() && std::time::Instant::now() < end {
            agents.poll(&mut tree, Some(wake.clone()));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(agents.chats[0].session.as_deref(), Some("s1"));
        assert!(!agents.chats[0].needs_sign_in);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_session_queues_prompts_and_keeps_its_changes() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("prompts.log");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":'"$1"'}}}}'; }}
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":false,"promptCapabilities":{{"embeddedContext":true}},"sessionCapabilities":{{"delete":{{}}}}}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s1"}}}}'
      up '{{"sessionUpdate":"available_commands_update","availableCommands":[{{"name":"review","description":"Review the code"}},{{"name":"init","description":"Start"}}]}}' ;;
    *'"session/prompt"'*) printf '%s\n' "$line" >> '{log}'
      up '{{"sessionUpdate":"usage_update","used":50000,"size":200000}}'
      up '{{"sessionUpdate":"tool_call","toolCallId":"c'$id'","title":"Edit","kind":"edit","status":"completed","content":[{{"type":"diff","path":"{root}/a.rs","oldText":"one","newText":"two\nthree"}}]}}'
      sleep 0.3
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
    *'"session/cancel"'*) printf 'cancel\n' >> '{log}' ;;
  esac
done"#,
            log = log.display(),
            root = dir.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let type_and_send = |agents: &mut Agents, tree: &mut WidgetTree, text: &str| {
            set_composer(tree, agents.chats[0].composer, text);
            agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
        };
        agents.attach(
            0,
            Attachment::Selection {
                path: dir.join("a.rs"),
                lines: (1, 1),
                text: "one".into(),
            },
        );
        // Empty: no header or transcript; the composer centred (D-262).
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(tree.is_hidden(agents.chats[0].header));
        assert!(!tree.is_hidden(agents.chats[0].spaces[0]));
        // Typed while the session starts: queued, the chip with it.
        type_and_send(&mut agents, &mut tree, "first");
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].queued.len(), 1);
        assert!(agents.chats[0].attachments.is_empty());
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        until(&mut agents, &mut tree, &|a| a.chats[0].turn.is_some());
        assert!(agents.chats[0].queued.is_empty());
        // While it works, the prompt says what's typed queues (D-322).
        agents.poll(&mut tree, Some(wake.clone()));
        let placeholder = |tree: &mut WidgetTree, agents: &Agents| {
            tree.get_mut_quiet::<EditorView>(agents.chats[0].composer)
                .and_then(|e| e.placeholder().map(str::to_string))
        };
        assert_eq!(
            placeholder(&mut tree, &agents).as_deref(),
            Some(PROMPT_QUEUE)
        );
        // Typed while it works: queued behind it, each on a tint with
        // Edit, Interrupt and remove as icons (D-279, D-284).
        type_and_send(&mut agents, &mut tree, "second");
        agents.poll(&mut tree, Some(wake.clone()));
        type_and_send(&mut agents, &mut tree, "third");
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].queued.len(), 2);
        let rows = tree.children(agents.chats[0].queue_box).to_vec();
        assert_eq!(rows.len(), 2);
        for &r in &rows {
            // One bar, its buttons side by side (D-296).
            let bars: Vec<usize> = tree
                .children(r)
                .to_vec()
                .into_iter()
                .filter_map(|w| tree.get_mut_quiet::<IconBar>(w).map(|b| b.len()))
                .collect();
            assert_eq!(bars, [3], "Edit, Interrupt and remove in one bar");
        }
        // ■ beside ↑ while it works, ↑ queueing (D-280).
        let (send, stop) = (agents.chats[0].send, agents.chats[0].stop);
        assert!(!tree.is_hidden(send) && !tree.is_hidden(stop));
        let row = tree.children(tree.parent(send).unwrap()).to_vec();
        let at = |w| row.iter().position(|&x| x == w).unwrap();
        assert_eq!(at(stop) + 1, at(send), "■ just before ↑");
        let tip = tree
            .get_mut_quiet::<FlatButton>(send)
            .unwrap()
            .tooltip((0.0, 0.0));
        assert!(tip.unwrap().starts_with("Queue"));
        // Interrupt with the third: the turn's cancelled and it goes next.
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::Interrupt(1));
        agents.poll(&mut tree, Some(wake.clone()));
        let order: Vec<&str> = agents.chats[0]
            .queued
            .iter()
            .map(|q| q.text.as_str())
            .collect();
        assert_eq!(order, ["third", "second"]);
        until(&mut agents, &mut tree, &|a| {
            a.chats[0].queued.is_empty() && a.chats[0].turn.is_none()
        });
        let prompts = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = prompts.lines().collect();
        assert_eq!(lines.len(), 4, "{prompts}");
        assert!(lines[0].contains("\"first\"") && lines[0].contains("\"type\":\"resource\""));
        assert_eq!(lines[1], "cancel");
        assert!(lines[2].contains("\"third\""));
        assert!(lines[3].contains("\"second\"") && !lines[3].contains("resource"));
        let c = &agents.chats[0];
        assert!(!tree.is_hidden(c.header) && tree.is_hidden(c.spaces[0]));
        // Under the header: a hairline across (D-276).
        tree.set_root(c.container);
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        let (h, l) = (tree.frame(c.header), tree.frame(c.divider));
        assert!(!tree.is_hidden(c.divider));
        assert_eq!((l.x, l.w, l.y), (h.x, h.w, h.y + h.h), "right under it");
        // The Changes sidebar's title row is the header's height, so their
        // hairlines line up (D-303).
        let title = tree.frame(tree.parent(c.pane.count).unwrap());
        assert!(title.w > 0.0, "the sidebar shows");
        assert_eq!((title.y, title.h), (h.y, h.h));
        assert!(
            !tree.is_hidden(c.send) && tree.is_hidden(c.stop),
            "↑, not ■, once done"
        );
        let tip = tree
            .get_mut_quiet::<FlatButton>(c.send)
            .unwrap()
            .tooltip((0.0, 0.0));
        assert_eq!(tip.as_deref(), Some("Send (Enter)"));
        assert_eq!(c.usage, Some((50_000, 200_000)));
        assert_eq!(c.commands.len(), 2);
        // One file: the same edit reported by both turns is kept once.
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes_text, "1 file changed  +2 −1");
        assert!(!tree.is_hidden(c.review), "Review Code in the header");
        // The Changes sidebar shows with the file (D-264); the log holds
        // both messages, each sent when its turn came.
        let split = c.pane.split;
        assert!(oxide_ui::kit::widgets::is_pane_visible(&mut tree, split));
        let c = &agents.chats[0];
        let users = c
            .log
            .entries
            .iter()
            .filter(|e| matches!(e, Entry::User { done: Some(_), .. }))
            .count();
        assert_eq!(users, 3, "every turn ended");
        // Send is disabled with nothing typed (D-273), enabled with text.
        set_composer(&mut tree, agents.chats[0].composer, "  ");
        agents.poll(&mut tree, Some(wake.clone()));
        let send = agents.chats[0].send;
        assert!(tree.get_mut_quiet::<FlatButton>(send).unwrap().disabled);
        set_composer(&mut tree, agents.chats[0].composer, "hi");
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(!tree.get_mut_quiet::<FlatButton>(send).unwrap().disabled);
        // Spoken into (D-1798490788): a waveform in the pickers' place, the
        // microphone on, ↑ on though nothing's typed yet. Sent, it waits for
        // the last words; then the row is as it was.
        let composer = agents.chats[0].composer;
        set_composer(&mut tree, composer, "");
        let hidden = |tree: &WidgetTree, c: &Chat| {
            [c.mode, c.model, c.spacer, c.status].map(|w| tree.is_hidden(w))
        };
        let before = hidden(&tree, &agents.chats[0]);
        let speaking = |listening| crate::voice::Speaking {
            target: composer,
            levels: Default::default(),
            began: std::time::Instant::now(),
            listening,
        };
        agents.speaking = Some(speaking(true));
        agents.poll(&mut tree, Some(wake.clone()));
        let (wave, add) = (agents.chats[0].waveform.unwrap(), agents.chats[0].add);
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        assert!(tree.frame(wave).w > 300.0, "{:?}", tree.frame(wave));
        assert_eq!(hidden(&tree, &agents.chats[0]), [true; 4]);
        let mic = tree.get_mut_quiet::<IconBar>(add).unwrap();
        assert!(mic.is_on(1) && mic.tooltip_of(1) == "Stop Listening");
        assert!(!tree.get_mut_quiet::<FlatButton>(send).unwrap().disabled);
        agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
        let out = agents.poll(&mut tree, Some(wake.clone()));
        assert!(
            out.iter()
                .any(|e| matches!(e, Effect::SendSpoken(c) if *c == composer))
        );
        agents.speaking = Some(speaking(false));
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(!tree.get_mut_quiet::<Waveform>(wave).unwrap().is_live());
        agents.speaking = None;
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(!tree.contains(wave) && agents.chats[0].waveform.is_none());
        assert_eq!(hidden(&tree, &agents.chats[0]), before);
        assert!(!tree.get_mut_quiet::<IconBar>(add).unwrap().is_on(1));
        assert!(tree.get_mut_quiet::<FlatButton>(send).unwrap().disabled);
        // Slash commands for what's typed: a lookup above the prompt while
        // it has focus (D-270).
        set_composer(&mut tree, agents.chats[0].composer, "/re");
        tree.set_focus(Some(agents.chats[0].composer));
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].shown_extra.2.len(), 1);
        let (popup, _) = agents.chats[0].hint_popup.expect("the lookup");
        assert!(tree.is_overlay(popup));
        // Escape closes it, and it stays away until the text changes.
        tree.close_overlay(popup);
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(agents.chats[0].hint_popup.is_none());
        set_composer(&mut tree, agents.chats[0].composer, "/rev");
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(agents.chats[0].hint_popup.is_some(), "back as you type");
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::Complete("review".into()));
        agents.poll(&mut tree, Some(wake.clone()));
        let typed = tree
            .get_mut_quiet::<EditorView>(agents.chats[0].composer)
            .map(|e| e.buffer.text());
        assert_eq!(typed.as_deref(), Some("/review "));
        // Edit puts a message back in the prompt; Run Again sends it again
        // (D-265).
        let first = agents.chats[0]
            .log
            .entries
            .iter()
            .position(|e| matches!(e, Entry::User { .. }))
            .unwrap();
        agents.message_action(0, first, MessageAct::Edit);
        agents.poll(&mut tree, Some(wake.clone()));
        let typed = tree
            .get_mut_quiet::<EditorView>(agents.chats[0].composer)
            .map(|e| e.buffer.text());
        assert_eq!(
            typed.as_deref(),
            Some("first"),
            "without its attachments' line"
        );
        set_composer(&mut tree, agents.chats[0].composer, "");
        agents.message_action(0, first, MessageAct::RunAgain);
        until(&mut agents, &mut tree, &|a| a.chats[0].turn.is_some());
        until(&mut agents, &mut tree, &|a| a.chats[0].turn.is_none());
        let again = std::fs::read_to_string(&log).unwrap();
        assert_eq!(again.lines().count(), 5, "sent again");
        assert!(again.lines().nth(4).unwrap().contains("\"first\""));
        // Undo All: an undo of the file's edits.
        agents.chats[0].clicks.borrow_mut().push(ChatClick::UndoAll);
        let out = agents.poll(&mut tree, Some(wake.clone()));
        assert!(matches!(&out[..], [Effect::Undo { steps, .. }] if steps.len() == 1));
        assert!(agents.chats[0].changes.is_empty());
        // Rename and delete: the record follows; the open tab closes.
        agents.rename("s1", "Renamed");
        assert_eq!(agents.records[0].title, "Renamed");
        assert_eq!(agents.chats[0].record.title, "Renamed");
        let out = agents.delete(&["s1".into()]);
        assert!(agents.records.is_empty());
        assert!(matches!(&out[..], [Effect::CloseTab(_)]));
        if let Some(rt) = agents.runtimes[0].take() {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session in a worktree (D-267), end to end with a stand-in agent
    /// in a real repository: New Worktree makes one on its own branch and
    /// the session starts there; its git changes reach the sidebar; Accept
    /// brings a file over but leaves one you changed; deleting the session
    /// removes the worktree and its branch.
    #[cfg(unix)]
    #[test]
    fn a_session_in_a_worktree() {
        let dir = std::env::temp_dir().join(format!("oxide-agent-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| oxide_git::cli::git(&root, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        std::fs::write(root.join("b.txt"), "b\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        let calls = dir.join("calls.log");
        let script = format!(
            r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '%s\n' '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) printf '%s\n' '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s'$id'","modes":{{"currentModeId":"default","availableModes":[{{"id":"default","name":"Default"}},{{"id":"plan","name":"Plan"}}]}}}}}}' ;;
  esac
done"#,
            log = calls.display()
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let store = dir.join("state/agents.json");
        let mut agents = Agents::new(root.clone(), vec![agent], Some(store));
        let mut tree = WidgetTree::new();
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::Place(1));
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        until(&mut agents, &mut tree, &|a| {
            a.chats[0].worktree.is_some() && a.chats[0].session.is_some()
        });
        let w = agents.chats[0].worktree.clone().unwrap();
        assert!(
            w.tree.path.starts_with(dir.join("state/worktrees")),
            "not in the project"
        );
        assert!(w.tree.branch.starts_with("oxide/agent-"));
        // Renamed before its first message: Rename Worktree shows and asks;
        // the branch and folder follow the name, the session starts again
        // there with its mode, and what's sent meanwhile waits for it.
        assert!(!tree.is_hidden(agents.chats[0].rename_place));
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::RenameWorktree);
        let out = agents.poll(&mut tree, Some(wake.clone()));
        let Some((chat, branch)) = out.iter().find_map(|e| match e {
            Effect::RenameWorktree { chat, branch } => Some((*chat, branch.clone())),
            _ => None,
        }) else {
            panic!("{out:?}");
        };
        assert_eq!(branch, w.tree.branch);
        // A name that's taken: nothing changes, the session stays.
        let before = agents.chats[0].session.clone();
        agents.rename_worktree(chat, "main");
        until(&mut agents, &mut tree, &|a| !a.chats[0].preparing);
        assert_eq!(agents.chats[0].worktree.as_ref(), Some(&w));
        assert_eq!(agents.chats[0].session, before);
        agents.chats[0].modes.as_mut().unwrap().current = "plan".into();
        agents.rename_worktree(chat, "oxide/fix/login");
        agents.submit(0, "hello".into(), Vec::new());
        assert_eq!(agents.chats[0].queued.len(), 1, "waits for the new folder");
        until(&mut agents, &mut tree, &|a| {
            let c = &a.chats[0];
            !c.preparing && c.session.is_some() && c.session != before && c.queued.is_empty()
        });
        assert!(!w.tree.path.exists(), "moved");
        let w = agents.chats[0].worktree.clone().unwrap();
        assert_eq!(w.tree.branch, "oxide/fix/login");
        assert_eq!(w.tree.path, dir.join("state/worktrees/fix-login"));
        assert_eq!(agents.chats[0].record.worktree.as_ref(), Some(&w));
        assert_eq!(agents.chats[0].modes.as_ref().unwrap().current, "plan");
        agents.sync_chat(&mut tree, 0);
        assert!(
            tree.is_hidden(agents.chats[0].rename_place),
            "not once it has a message"
        );
        assert!(matches!(
            &agents.rename_worktree(chat, "late")[..],
            [Effect::Notice(_)]
        ));
        // Remembered as the worktree's session, not the one first started
        // in the project.
        let c = &agents.chats[0];
        assert_eq!(Some(&c.record.id), c.session.as_ref());
        // The session the agent works in is the worktree's.
        let log = std::fs::read_to_string(&calls).unwrap();
        let cwd = format!("\"cwd\":\"{}\"", w.cwd.display());
        assert!(
            log.lines()
                .any(|l| l.contains("session/new") && l.contains(&cwd)),
            "{log}"
        );
        // The agent's edits (made in the worktree): git's view in the
        // sidebar once the log moves on.
        std::fs::write(w.tree.path.join("a.txt"), "a2\n").unwrap();
        std::fs::write(w.tree.path.join("b.txt"), "b2\n").unwrap();
        std::fs::write(w.tree.path.join("c.txt"), "c\n").unwrap();
        agents.chats[0].log.push(Entry::Note {
            text: "edited".into(),
            error: false,
        });
        until(&mut agents, &mut tree, &|a| {
            a.chats[0]
                .git
                .as_ref()
                .is_some_and(|g| g.uncommitted.len() == 3)
        });
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "a\n",
            "yours untouched"
        );
        // You changed b.txt meanwhile: Accept leaves it.
        std::fs::write(root.join("b.txt"), "mine\n").unwrap();
        let out = agents.accept(0);
        let [Effect::Accept { files, skipped }] = &out[..] else {
            panic!("{out:?}");
        };
        let mut names: Vec<String> = files
            .iter()
            .map(|(p, t)| {
                format!(
                    "{}={}",
                    p.file_name().unwrap().to_string_lossy(),
                    t.clone().unwrap()
                )
            })
            .collect();
        names.sort();
        assert_eq!(names, ["a.txt=a2\n", "c.txt=c\n"]);
        assert_eq!(skipped, &[root.join("b.txt")]);
        // Deleted with its session: the worktree and branch go.
        let id = agents.chats[0].session.clone().unwrap();
        agents.chats[0].record.id = id.clone();
        agents.records.push(agents.chats[0].record.clone());
        agents.delete(std::slice::from_ref(&id));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        // (Removed off the UI thread: the folder, then the branch, so wait
        // for both; D-306.)
        let gone = || !w.tree.path.exists() && !git(&["branch"]).contains("oxide/");
        while !gone() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!w.tree.path.exists());
        assert!(!git(&["branch"]).contains("oxide/"));
        if let Some(rt) = agents.runtimes[0].take() {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// New readings update the meters in place (D-278): the same widgets,
    /// so a tooltip showing for one isn't closed and shown again; a meter
    /// coming or going rebuilds them.
    #[test]
    fn meters_take_new_readings_in_place() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let meters = agents.chats[0].meters;
        agents.chats[0].usage = Some((10_000, 200_000));
        agents.sync_chat(&mut tree, 0);
        let before = tree.children(meters).to_vec();
        assert_eq!(before.len(), 1);
        agents.chats[0].usage = Some((50_000, 200_000));
        agents.sync_chat(&mut tree, 0);
        assert_eq!(tree.children(meters), before, "the same widget");
        agents.chats[0].cost = Some((0.5, "USD".into()));
        agents.sync_chat(&mut tree, 0);
        assert_eq!(tree.children(meters).len(), 2, "a new meter");
    }

    /// Edit on a queued prompt puts it back in the prompt box with its
    /// attachments, out of the queue; what was typed there stays after it
    /// (D-284).
    #[test]
    fn a_queued_prompt_goes_back_to_the_prompt_to_edit() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let file = Attachment::File("/p/a.rs".into());
        agents.chats[0].queued = vec![
            Queued::new("first".into(), Vec::new()),
            Queued::new("second".into(), vec![file.clone()]),
        ];
        set_composer(&mut tree, agents.chats[0].composer, "typed");
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::EditQueued(1));
        agents.poll(&mut tree, None);
        let c = &agents.chats[0];
        assert_eq!(c.queued.len(), 1);
        assert_eq!(c.queued[0].text, "first");
        assert_eq!(c.attachments, [file]);
        let text = tree
            .get_mut_quiet::<EditorView>(c.composer)
            .map(|e| e.buffer.text());
        assert_eq!(text.as_deref(), Some("second\n\ntyped"));
        assert_eq!(tree.focused(), Some(c.composer));
    }

    /// The `@` token before the caret (D-287): from an `@` at the start or
    /// after whitespace; not in an e-mail address or with a selection.
    #[test]
    fn the_mention_before_the_caret() {
        let at = |text: &str| {
            let mut e = EditorView::new(text, None, Box::new(|_| Vec::new()));
            let end = e.buffer.len_chars();
            e.buffer.set_caret(end, false);
            mention_at(&e)
        };
        assert_eq!(at("@"), Some((0..1, String::new())));
        assert_eq!(at("look at @car"), Some((8..12, "car".into())));
        assert_eq!(at("@src/ma"), Some((0..7, "src/ma".into())));
        assert_eq!(at("look at @car now"), None, "past a space");
        assert_eq!(at("mail me@host"), None, "inside a word");
        assert_eq!(at("no token"), None);
    }

    /// Reference a File in the + menu types `@` (a space first after a
    /// word); a file chosen in the lookup replaces the `@` token with a
    /// chip (D-287).
    #[test]
    fn a_mention_becomes_a_chip() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let composer = agents.chats[0].composer;
        set_composer(&mut tree, composer, "look at");
        agents.start_mention(0);
        agents.poll(&mut tree, None);
        let text = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(composer)
                .map(|e| e.buffer.text())
                .unwrap_or_default()
        };
        assert_eq!(text(&mut tree), "look at @");
        assert_eq!(tree.focused(), Some(composer));
        if let Some(e) = tree.get_mut::<EditorView>(composer) {
            e.buffer.insert("ma");
        }
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::Mention("/p/src/main.rs".into()));
        agents.poll(&mut tree, None);
        assert_eq!(text(&mut tree), "look at ");
        assert_eq!(
            agents.chats[0].attachments,
            [Attachment::File("/p/src/main.rs".into())]
        );
    }

    /// Refresh in a session's Changes (D-292) drops edits undone outside
    /// it: a file back to its text before the agent's edit, or one the
    /// agent made that's gone again; an edit still there stays.
    #[test]
    fn refresh_drops_changes_undone_outside() {
        let dir = std::env::temp_dir().join(format!("oxide-refresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (kept, made, reverted) = (
            dir.join("kept.rs"),
            dir.join("made.rs"),
            dir.join("back.rs"),
        );
        std::fs::write(&kept, "new").unwrap();
        std::fs::write(&reverted, "orig").unwrap();
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let change = |path: &PathBuf, before: Option<&str>, after: &str| Change {
            path: path.clone(),
            steps: vec![(before.map(str::to_string), after.into())],
            turns: vec![0],
        };
        agents.chats[0].changes = vec![
            change(&kept, Some("old"), "new"),
            change(&made, None, "made by the agent"),
            change(&reverted, Some("orig"), "changed"),
        ];
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::RefreshChanges);
        agents.poll(&mut tree, None);
        let left: Vec<&PathBuf> = agents.chats[0].changes.iter().map(|c| &c.path).collect();
        assert_eq!(left, [&kept]);
        assert_eq!(
            agents.chats[0].changes_text,
            changes_text(&agents.chats[0].changes)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Files pasted into the prompt attach; a pasted image is saved as a
    /// PNG the agent can read and attaches too (D-285).
    #[test]
    fn pasted_files_and_images_attach() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let png = b"\x89PNG\r\n\x1a\nnot really".to_vec();
        agents.chats[0].clicks.borrow_mut().extend([
            ChatClick::PasteFiles(vec!["/tmp/a.mov".into(), "/tmp/b.jpg".into()]),
            ChatClick::PasteImage(png.clone()),
        ]);
        agents.poll(&mut tree, None);
        let att = &agents.chats[0].attachments;
        assert_eq!(att.len(), 3, "{att:?}");
        assert_eq!(att[0], Attachment::File("/tmp/a.mov".into()));
        let Attachment::File(saved) = &att[2] else {
            panic!("{att:?}")
        };
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(std::fs::read(saved).unwrap(), png);
        let _ = std::fs::remove_file(saved);
    }

    /// Pictures and videos sent are kept as links and shown as
    /// thumbnails in the message (D-1137); the rest named; a replayed
    /// inline picture shows the same way; a thumbnail opens its file.
    #[test]
    fn pictures_sent_show_as_thumbnails_and_open() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let dir = std::env::temp_dir().join(format!("oxide-media-chat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("a shot.png");
        image::RgbaImage::from_pixel(300, 150, image::Rgba([200, 30, 30, 255]))
            .save(&shot)
            .unwrap();
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, b"not a video").unwrap();
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        agents.send_now(
            0,
            "Why is this red?".into(),
            vec![
                Attachment::File("/p/src/main.rs".into()),
                Attachment::File(shot.clone()),
                Attachment::File(clip.clone()),
            ],
        );
        let Some(Entry::User { text, .. }) = agents.chats[0].log.entries.last() else {
            panic!("no message")
        };
        assert_eq!(
            media::split(text),
            (
                "Why is this red?\n\n📎 `main.rs`".to_string(),
                vec![shot.clone(), clip.clone()]
            )
        );
        // Above its bubble: the thumbnails, decoded on the worker.
        let strips = |tree: &mut WidgetTree, root: WidgetId| {
            let mut out = Vec::new();
            let mut stack = vec![root];
            while let Some(w) = stack.pop() {
                if tree.get_mut_quiet::<media::MediaStrip>(w).is_some() {
                    out.push(w);
                }
                stack.extend(tree.children(w).iter().copied());
            }
            out
        };
        let start = std::time::Instant::now();
        let strip = loop {
            agents.poll(&mut tree, None);
            let found = strips(&mut tree, agents.chats[0].container);
            if let Some(&w) = found.first()
                && !tree
                    .get_mut_quiet::<media::MediaStrip>(w)
                    .unwrap()
                    .loading_for_test()
            {
                break w;
            }
            assert!(start.elapsed().as_secs() < 10, "no thumbnails: {found:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let sizes = tree
            .get_mut_quiet::<media::MediaStrip>(strip)
            .unwrap()
            .sizes_for_test();
        // The picture fitted in 240×120, the video (unreadable) by its name.
        assert_eq!(sizes, [(240.0, 120.0), (180.0, 48.0)]);
        // Each row of them ends at the strip's right edge.
        let mut ends = |width| {
            let strip = tree.get_mut_quiet::<media::MediaStrip>(strip).unwrap();
            let tiles = strip.tiles_for_test(width);
            [tiles[0].x + tiles[0].w, tiles[1].x + tiles[1].w]
        };
        assert_eq!(ends(300.0), [300.0, 300.0]);
        assert_eq!(ends(500.0), [500.0 - 186.0, 500.0]);
        // Over its bubble, not in it: the strip's message has the text
        // in a later row.
        let message = {
            let holder = tree.parent(strip).unwrap();
            tree.parent(tree.parent(holder).unwrap()).unwrap()
        };
        let rows = tree.children(message).to_vec();
        // "You", the thumbnails, the file's chip, the bubble.
        assert_eq!(rows.len(), 4);
        assert_eq!(strips(&mut tree, rows[1]), [strip]);
        assert!(strips(&mut tree, rows[3]).is_empty());
        // A replayed inline picture: a link, then a thumbnail.
        agents.chats[0].loading = true;
        agents.update(0, SessionUpdate::AgentChunk("It's a red square.".into()));
        let png = std::fs::read(&shot).unwrap();
        agents.update(
            0,
            SessionUpdate::UserImage {
                mime: "image/png".into(),
                data: png,
            },
        );
        let Some(Entry::User { text, .. }) = agents.chats[0].log.entries.last() else {
            panic!("no message")
        };
        let (words, files) = media::split(text);
        assert_eq!(words, "");
        assert_eq!(files.len(), 1);
        assert!(files[0].starts_with(std::env::temp_dir().join("oxide-agent-images")));
        // Clicked: the session's gallery at it, every picture and video
        // in it there, oldest first (D-1797942146).
        tree.set_focus(Some(agents.chats[0].composer));
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::OpenMedia(clip.clone()));
        let effects = agents.poll(&mut tree, None);
        assert!(effects.is_empty(), "{effects:?}");
        let g = tree.focused().unwrap();
        let shown = tree
            .get_mut_quiet::<gallery::Gallery>(g)
            .expect("the gallery has the focus")
            .items_for_test();
        assert_eq!(shown.0, [shot.clone(), clip.clone(), files[0].clone()]);
        assert_eq!(shown.1, 1);
        // Its picture to an editor tab: it closes, the focus back.
        tree.perform_action(&oxide_ui::kit::actions::MOVE_LEFT);
        if tree.root().is_none() {
            tree.set_root(agents.chats[0].container);
        }
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 700.0), 1.0, &mut text);
        tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        let r = tree
            .get_mut_quiet::<gallery::Gallery>(g)
            .unwrap()
            .open_in_editor_for_test()
            .expect("a picture opens in a tab");
        let pos = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        tree.mouse_down(pos, winit::event::MouseButton::Left, 1);
        tree.mouse_up(pos, winit::event::MouseButton::Left);
        assert!(!tree.is_overlay(g));
        assert_eq!(tree.focused(), Some(agents.chats[0].composer));
        let effects = agents.poll(&mut tree, None);
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::OpenFile(p) if *p == shot)),
            "{effects:?}"
        );
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::OpenMedia(dir.join("gone.png")));
        let effects = agents.poll(&mut tree, None);
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::Notice(n) if n.contains("isn't there"))),
            "{effects:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the agent shows (D-1797660549), with `show_media` or inline,
    /// is a message of thumbnails of its own, in sight when its turn's
    /// work folds, and shown again when the session is replayed.
    #[test]
    fn what_the_agent_shows_is_drawn_and_kept() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let dir = std::env::temp_dir().join(format!("oxide-agent-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("after.png");
        image::RgbaImage::from_pixel(40, 30, image::Rgba([30, 30, 200, 255]))
            .save(&shot)
            .unwrap();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        agents.chats[0].record.id = "s1".into();
        agents.send_now(0, "Show me".into(), Vec::new());
        // Relative to the project.
        agents.show_media("s1", &["after.png".into()]).unwrap();
        // An inline picture after it joins it.
        agents.update(
            0,
            SessionUpdate::AgentImage {
                mime: "image/png".into(),
                data: std::fs::read(&shot).unwrap(),
            },
        );
        let media_at = agents.chats[0]
            .log
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Media { .. }))
            .expect("shown");
        let Entry::Media { paths } = &agents.chats[0].log.entries[media_at] else {
            unreachable!()
        };
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], shot);
        assert!(paths[1].starts_with(std::env::temp_dir().join("oxide-agent-images")));
        agents.poll(&mut tree, None);
        let mut stack = vec![agents.chats[0].container];
        let mut strips = Vec::new();
        while let Some(w) = stack.pop() {
            if tree.get_mut_quiet::<media::MediaStrip>(w).is_some() {
                strips.push(w);
            }
            stack.extend(tree.children(w).iter().copied());
        }
        assert_eq!(strips.len(), 1);
        // On the agent's side: its rows start at the left.
        let tiles = tree
            .get_mut_quiet::<media::MediaStrip>(strips[0])
            .unwrap()
            .tiles_for_test(600.0);
        assert_eq!(tiles[0].x, 0.0);
        // Its reply comes; the turn ends and folds, the pictures in sight.
        agents.update(0, SessionUpdate::AgentChunk("Here it is.".into()));
        agents.chats[0].log.end_turn();
        let rows = log::rows(&agents.chats[0].log.entries, false);
        assert!(
            rows.iter().any(|r| matches!(r, log::Row::Turn(..))),
            "{rows:?}"
        );
        assert!(rows.contains(&log::Row::Entry(media_at)), "{rows:?}");
        // Replayed: the tool's call shows what it showed again; any other
        // call, or a live one, doesn't.
        let call = |id: &str, title: &str| oxide_acp::ToolCall {
            id: id.into(),
            title: title.into(),
            kind: "other".into(),
            status: "completed".into(),
            content: Vec::new(),
            locations: Vec::new(),
            raw_input: Some(serde_json::json!({ "paths": ["after.png"] })),
            output: None,
            exit_code: None,
        };
        let shown = |agents: &Agents| {
            agents.chats[0]
                .log
                .entries
                .iter()
                .filter(|e| matches!(e, Entry::Media { .. }))
                .count()
        };
        agents.update(
            0,
            SessionUpdate::ToolCall(call("t1", "mcp__oxide__show_media")),
        );
        assert_eq!(shown(&agents), 1);
        agents.chats[0].loading = true;
        agents.update(
            0,
            SessionUpdate::ToolCall(call("t2", "mcp__oxide__read_file")),
        );
        assert_eq!(shown(&agents), 1);
        agents.update(
            0,
            SessionUpdate::ToolCall(call("t3", "mcp__oxide__show_media")),
        );
        assert_eq!(shown(&agents), 2);
        assert!(matches!(
            agents.chats[0].log.entries.last(),
            Some(Entry::Media { paths }) if *paths == [shot.clone()]
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file dropped on a chat shown (D-277) is attached to its prompt,
    /// once; dropped elsewhere, or on a chat hidden, it isn't taken.
    #[test]
    fn files_dropped_on_a_chat_attach_to_its_prompt() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let container = agents.chats[0].container;
        let root = tree.add(Panel::new(fill(FlexDirection::Row)));
        tree.add_child(root, Panel::new(fill(FlexDirection::Column)));
        tree.detach(container);
        tree.insert_at(root, 1, container);
        tree.set_root(root);
        tree.layout((1000.0, 600.0), 2.0, &mut oxide_render::TextSystem::new());
        let f = tree.frame(container);
        let inside = Some((f.x + f.w / 2.0, f.y + f.h / 2.0));
        let shot = PathBuf::from("/tmp/shot.png");
        assert!(agents.drop_file(&tree, shot.clone(), inside));
        assert!(agents.drop_file(&tree, shot.clone(), inside), "taken, once");
        assert!(agents.drop_file(&tree, "/tmp/clip.mov".into(), inside));
        assert_eq!(
            agents.chats[0].attachments,
            [
                Attachment::File(shot),
                Attachment::File("/tmp/clip.mov".into())
            ]
        );
        assert!(
            !agents.drop_file(&tree, "/tmp/a".into(), Some((f.x - 10.0, f.y + 10.0))),
            "beside it"
        );
        tree.set_hidden(container, true);
        assert!(!agents.drop_file(&tree, "/tmp/b".into(), inside), "hidden");
    }

    /// Resizing a chat tab (D-268): a log of 20 turns laid out and painted
    /// at widths 10 px apart, timed.
    /// `cargo test --release -p oxide-workbench --lib bench_resizing_a_chat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_resizing_a_chat() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let reply = "Here's what I found.\n\n- `src/main.rs` builds the router\n- `routes.rs` has the handlers\n\n```rust\nfn main() {\n    let app = Router::new();\n    serve(app);\n}\n```\n\nThe **state** lives in an `Arc<Mutex<_>>`, shared by every handler, which is fine for a small service but would want a real store later on.";
        for k in 0..20 {
            let c = &mut agents.chats[0];
            c.log.push(Entry::User {
                text: format!("Question {k}: what does the service do, in some detail please?"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            c.log.stream(true, reply);
        }
        let container = agents.chats[0].container;
        tree.set_root(container);
        agents.sync_chat(&mut tree, 0);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        tree.layout((1100.0, 800.0), 2.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let (mut lay, mut paint) = (Vec::new(), Vec::new());
        for step in 0..40 {
            let w = 1100.0 - step as f32 * 10.0;
            let t = std::time::Instant::now();
            tree.layout((w, 800.0), 2.0, &mut text);
            lay.push(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            tree.invalidate_all();
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text);
            paint.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() - 1])
        };
        let (l, lmax) = med(&mut lay);
        let (p, pmax) = med(&mut paint);
        println!("layout median {l:.2} ms (max {lmax:.2}), paint median {p:.2} ms (max {pmax:.2})");
    }

    /// A reply streaming into a long chat: each chunk lays out its own
    /// row, not the whole chat (D-1797286857).
    /// `cargo test --release -p oxide-workbench --lib bench_streaming_into_a_chat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_streaming_into_a_chat() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let reply = "Here's what I found.\n\n- `src/main.rs` builds the router\n- `routes.rs` has the handlers\n\n```rust\nfn main() {\n    let app = Router::new();\n    serve(app);\n}\n```\n\nThe **state** lives in an `Arc<Mutex<_>>`, shared by every handler, which is fine for a small service but would want a real store later on.";
        for k in 0..300 {
            let c = &mut agents.chats[0];
            c.log.push(Entry::User {
                text: format!("Question {k}: what does the service do, in some detail please?"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            c.log.stream(true, reply);
        }
        let container = agents.chats[0].container;
        tree.set_root(container);
        agents.sync_chat(&mut tree, 0);
        // Earlier history loaded, as after scrolling up through it.
        agents.chats[0].log.limit = usize::MAX;
        agents.sync_chat(&mut tree, 0);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        tree.layout((1100.0, 800.0), 2.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let mut lay = Vec::new();
        for step in 0..60 {
            agents.chats[0].log.stream(true, &format!(" word{step}"));
            agents.sync_chat(&mut tree, 0);
            let t = std::time::Instant::now();
            tree.layout((1100.0, 800.0), 2.0, &mut text);
            lay.push(t.elapsed().as_secs_f64() * 1000.0);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text);
        }
        lay.sort_by(f64::total_cmp);
        println!(
            "layout per chunk: median {:.3} ms (max {:.3})",
            lay[lay.len() / 2],
            lay[lay.len() - 1]
        );
    }

    /// A chat's tab switched away from and back (an editor tab shown
    /// instead): its transcript is where it was, scrolled up or following
    /// the end, output that came meanwhile included.
    #[test]
    fn a_chat_keeps_its_place_across_tab_switches() {
        use crate::editors::EditorArea;
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        tree.set_root(area.container);
        agents.new_session(&mut tree, Some(0));
        for k in 0..40 {
            let c = &mut agents.chats[0];
            c.log.push(Entry::User {
                text: format!("Question {k}"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            c.log.stream(true, "An answer\n\nover two paragraphs.");
        }
        agents.sync_chat(&mut tree, 0);
        let chat = area.add_widget(&mut tree, Path::new("/p/Chat"), agents.chats[0].container);
        let other = tree.add(Panel::new(Style::default()));
        let file = area.add_widget(&mut tree, Path::new("/p/main.rs"), other);
        area.select(&mut tree, chat);
        let scroll = agents.chats[0].scroll;
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((900.0, 700.0), 2.0, &mut text);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text);
            let v = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
            (v.offset().1, v.is_at_end())
        };
        let (end, at_end) = frame(&mut tree);
        assert!(at_end && end > 0.0, "a long chat opens at its end");
        // Scrolled up, to a place that's no whole logical px.
        let f = tree.frame(scroll);
        assert!(tree.scroll((f.x + 50.0, f.y + 50.0), 0.0, -333.5, true));
        let (place, at_end) = frame(&mut tree);
        assert!(!at_end && place > 0.0 && place < end);
        assert_eq!(place * 2.0, (place * 2.0).round(), "whole device px");
        area.select(&mut tree, file);
        frame(&mut tree);
        // Output while it's away.
        agents.chats[0].log.stream(true, " More.");
        agents.sync_chat(&mut tree, 0);
        frame(&mut tree);
        area.select(&mut tree, chat);
        assert_eq!(frame(&mut tree), (place, false), "back where it was");
        // Following the end: what came while away is followed.
        let f = tree.frame(scroll);
        assert!(tree.scroll((f.x + 50.0, f.y + 50.0), 0.0, 100_000.0, true));
        frame(&mut tree);
        area.select(&mut tree, file);
        frame(&mut tree);
        for k in 0..5 {
            agents.chats[0].log.push(Entry::User {
                text: format!("Later {k}"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            agents.chats[0].log.stream(true, "Another answer.");
        }
        agents.sync_chat(&mut tree, 0);
        frame(&mut tree);
        area.select(&mut tree, chat);
        let (now, at_end) = frame(&mut tree);
        let doc = tree.children(scroll)[0];
        let max = tree.frame(doc).h - tree.frame(scroll).h;
        assert!(
            at_end && now == (max * 2.0).round() / 2.0,
            "followed: {now} of {max}"
        );
    }

    /// Text selected in a reply: one selection in the log at a time, and
    /// it stays (with focus, so ⌘C copies it) while the agent works on and
    /// the reply's row is rebuilt without its actions.
    #[test]
    fn a_selection_in_a_reply_is_the_only_one_and_lasts() {
        use oxide_ui::kit::actions;
        use winit::event::MouseButton::Left;
        oxide_ui::clipboard::stand_in_for_tests();
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        for k in 0..2 {
            let c = &mut agents.chats[0];
            c.log.push(Entry::User {
                text: format!("Question {k}"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            c.log.stream(true, &format!("Answer number {k} is here."));
        }
        let container = agents.chats[0].container;
        tree.set_root(container);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        let mut frame = |tree: &mut WidgetTree, agents: &mut Agents| {
            agents.sync_chat(tree, 0);
            tree.layout((900.0, 800.0), 2.0, &mut text);
            tree.paint(&mut scene, &mut text);
        };
        frame(&mut tree, &mut agents);
        let replies = |tree: &mut WidgetTree| -> Vec<WidgetId> {
            let mut all = Vec::new();
            log::docs_in(tree, container, &mut all);
            all.into_iter()
                .filter(|&d| {
                    tree.get_mut_quiet::<DocPopup>(d)
                        .is_some_and(|p| p.markdown().starts_with("Answer"))
                })
                .collect()
        };
        let selected = |tree: &mut WidgetTree, d: WidgetId| {
            tree.get_mut_quiet::<DocPopup>(d)
                .and_then(|p| p.selected_text())
        };
        let drag = |tree: &mut WidgetTree, d: WidgetId| {
            let f = tree.frame(d);
            tree.mouse_down((f.x + 1.0, f.y + 6.0), Left, 1);
            tree.mouse_moved((f.x + 60.0, f.y + 6.0));
            tree.mouse_up((f.x + 60.0, f.y + 6.0), Left);
        };
        let [first, last] = replies(&mut tree)[..] else {
            panic!("two replies")
        };
        drag(&mut tree, first);
        frame(&mut tree, &mut agents);
        assert!(selected(&mut tree, first).is_some());
        // Selecting in the other clears the first.
        drag(&mut tree, last);
        frame(&mut tree, &mut agents);
        assert_eq!(selected(&mut tree, first), None, "one selection");
        let words = selected(&mut tree, last).expect("selected");
        assert!(words.starts_with("Answer"), "{words}");
        // You send again: the reply is no longer the latest, its row is
        // rebuilt; the selection and focus go with it.
        agents.chats[0].log.push(Entry::User {
            text: "More".into(),
            at: 3,
            done: None,
            resumed: false,
        });
        agents.chats[0].turn = Some(7);
        // Copy before the rebuilt row is laid out leaves the clipboard be.
        agents.sync_chat(&mut tree, 0);
        oxide_ui::clipboard::set("kept");
        tree.perform_action(&actions::COPY);
        assert_eq!(oxide_ui::clipboard::get().as_deref(), Some("kept"));
        frame(&mut tree, &mut agents);
        agents.chats[0].log.stream(true, "Streaming…");
        frame(&mut tree, &mut agents);
        let rebuilt = replies(&mut tree)[1];
        assert_ne!(rebuilt, last, "rebuilt");
        assert_eq!(tree.focused(), Some(rebuilt));
        assert_eq!(
            selected(&mut tree, rebuilt).as_deref(),
            Some(words.as_str())
        );
        assert!(tree.perform_action(&actions::COPY).is_some());
        assert_eq!(oxide_ui::clipboard::get().as_deref(), Some(words.as_str()));
    }

    /// Links in messages (D-1161): web pages to the browser; files, at the
    /// line their link names, in an editor; other links do nothing, or
    /// say they can't.
    #[test]
    fn links_in_messages_open_pages_and_files() {
        let root = std::env::temp_dir().join(format!("oxide-links-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("my file.md"), "x").unwrap();
        let main = root.join("src/main.rs");
        let at = |url: &str| match open_link(url, &root) {
            Some(Effect::OpenAt(p, at)) => Some((p, at)),
            other => panic!("{url}: {other:?}"),
        };
        assert!(matches!(
            open_link("https://docs.rs/x", &root),
            Some(Effect::OpenUrl(u)) if u == "https://docs.rs/x"
        ));
        assert_eq!(at("src/main.rs"), Some((main.clone(), None)));
        assert_eq!(at("src/main.rs:12"), Some((main.clone(), Some((11, 0)))));
        assert_eq!(at("src/main.rs:12:5"), Some((main.clone(), Some((11, 4)))));
        assert_eq!(at("src/main.rs#L3-L9"), Some((main.clone(), Some((2, 0)))));
        assert_eq!(
            at(&format!("file://{}#L2", main.display())),
            Some((main.clone(), Some((1, 0))))
        );
        assert_eq!(at("my%20file.md"), Some((root.join("my file.md"), None)));
        assert_eq!(at("src/main.rs#L4C7"), Some((main.clone(), Some((3, 6)))));
        // `..` worked out: the path is the file's, not one through `src`.
        assert_eq!(
            at("src/../src/main.rs:2"),
            Some((main.clone(), Some((1, 0))))
        );
        // `file:///C:/x` is `C:/x` on Windows, and the path as it is
        // elsewhere.
        assert_eq!(without_drive_slash("/C:/w/a.rs".into(), true), "C:/w/a.rs");
        assert_eq!(
            without_drive_slash("/C:/w/a.rs".into(), false),
            "/C:/w/a.rs"
        );
        assert_eq!(without_drive_slash("/usr/a.rs".into(), true), "/usr/a.rs");
        // `..` after a symbolic link goes up from where it points.
        #[cfg(unix)]
        {
            let other = root.join("other");
            std::fs::create_dir_all(other.join("child")).unwrap();
            std::fs::write(other.join("target.txt"), "t").unwrap();
            std::os::unix::fs::symlink(other.join("child"), root.join("link")).unwrap();
            let (p, _) = at("link/../target.txt").unwrap();
            assert_eq!(
                p.canonicalize().unwrap(),
                other.join("target.txt").canonicalize().unwrap()
            );
        }
        assert!(open_link("#usage", &root).is_none());
        assert!(matches!(
            open_link("src/gone.rs:3", &root),
            Some(Effect::Notice(_))
        ));
        assert!(matches!(
            open_link("mailto:a@b.c", &root),
            Some(Effect::Notice(_))
        ));
        std::fs::remove_dir_all(&root).ok();
    }

    /// A click on a link in a reply opens it; the pointing hand isn't
    /// testable headless, the click is.
    #[test]
    fn a_link_clicked_in_a_reply_opens() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let c = &mut agents.chats[0];
        c.log.push(Entry::User {
            text: "Where?".into(),
            at: 1,
            done: Some(2),
            resumed: false,
        });
        c.log.stream(true, "https://example.com/page");
        let container = agents.chats[0].container;
        tree.set_root(container);
        agents.sync_chat(&mut tree, 0);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 800.0), 2.0, &mut text);
        tree.paint(&mut oxide_render::Scene::new(2.0), &mut text);
        fn docs_in(tree: &mut WidgetTree, id: WidgetId, out: &mut Vec<WidgetId>) {
            if tree.get_mut_quiet::<DocPopup>(id).is_some() {
                out.push(id);
            }
            for c in tree.children(id).to_vec() {
                docs_in(tree, c, out);
            }
        }
        let mut docs = Vec::new();
        docs_in(&mut tree, container, &mut docs);
        let reply = *docs
            .iter()
            .find(|&&d| {
                tree.get_mut_quiet::<DocPopup>(d)
                    .is_some_and(|p| p.plain_text().starts_with("https"))
            })
            .expect("the reply");
        let f = tree.frame(reply);
        let pos = (f.x + 10.0, f.y + f.h / 2.0);
        assert!(
            tree.get_mut_quiet::<DocPopup>(reply)
                .unwrap()
                .link_at(pos)
                .is_some()
        );
        tree.mouse_down(pos, winit::event::MouseButton::Left, 1);
        tree.mouse_up(pos, winit::event::MouseButton::Left);
        let out = agents.poll(&mut tree, None);
        assert!(
            out.iter()
                .any(|e| matches!(e, Effect::OpenUrl(u) if u == "https://example.com/page")),
            "{out:?}"
        );
    }

    /// Resizing a chat as a live drag does (1 px steps, where the log
    /// re-wraps) with replies the size of a real agent's: headings,
    /// paragraphs, lists, code and a table, 40 turns.
    /// `cargo test --release -p oxide-workbench --lib bench_resizing_a_long_chat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_resizing_a_long_chat() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let para = "The handler takes the shared state from an `Arc<Mutex<_>>`, locks it for as short a time as it can, and clones what it needs out before awaiting anything, so a slow client never holds the lock. The router is built once in `main` and every route gets the same state, which keeps tests simple: each one builds its own router over a fresh store.";
        let code = "```rust\nasync fn list(State(db): State<Db>) -> Json<Vec<Todo>> {\n    let todos = db.read().unwrap();\n    Json(todos.values().cloned().collect())\n}\n\nasync fn create(State(db): State<Db>, Json(input): Json<CreateTodo>) -> impl IntoResponse {\n    let todo = Todo { id: Uuid::new_v4(), text: input.text, completed: false };\n    db.write().unwrap().insert(todo.id, todo.clone());\n    (StatusCode::CREATED, Json(todo))\n}\n```";
        let table = "| Route | Method | Handler | Notes |\n|---|---|---|---|\n| `/todos` | GET | `list` | pagination with `offset` and `limit` query parameters |\n| `/todos` | POST | `create` | validates the text isn't empty |\n| `/todos/:id` | PATCH | `update` | partial update of text and completed |\n| `/todos/:id` | DELETE | `delete` | 404 when missing |";
        let reply = format!(
            "## What it does\n\n{para}\n\n{para}\n\n- **Routes** live in `routes.rs`, one function each\n- **State** is a `HashMap` behind a lock\n- **Errors** map to status codes in `error.rs`, with a body explaining what went wrong\n\n{code}\n\n{table}\n\n### Next steps\n\n1. Swap the map for a real store\n2. Add tracing spans per request\n3. {para}"
        );
        for k in 0..40 {
            let c = &mut agents.chats[0];
            c.log.push(Entry::User {
                text: format!("Question {k}: what does the service do, and where does its state live? Please go into some detail."),
                at: 1,
                done: Some(2),
                resumed: false,
            });
            c.log.stream(true, &reply);
        }
        let container = agents.chats[0].container;
        tree.set_root(container);
        agents.sync_chat(&mut tree, 0);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        tree.layout((1000.0, 900.0), 2.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let (mut lay, mut paint) = (Vec::new(), Vec::new());
        for step in 0..200 {
            let w = 1000.0 - step as f32;
            let t = std::time::Instant::now();
            tree.layout((w, 900.0), 2.0, &mut text);
            lay.push(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            tree.invalidate_all();
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text);
            paint.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let stats = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1])
        };
        let (l, l95, lmax) = stats(&mut lay);
        let (p, p95, pmax) = stats(&mut paint);
        println!(
            "long chat, 1 px steps: layout median {l:.2} ms (p95 {l95:.2}, max {lmax:.2}), paint median {p:.2} ms (p95 {p95:.2}, max {pmax:.2})"
        );
    }

    /// A long reply streaming in, 40 characters a chunk: each chunk's
    /// sync, layout and paint, timed (the cost grows with the reply if
    /// it's re-parsed and re-shaped whole each time).
    /// `cargo test --release -p oxide-workbench --lib bench_streaming_a_long_reply -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_streaming_a_long_reply() {
        let agent = AgentContribution {
            id: "x",
            name: "X".into(),
            icon: None,
            command: Err("none".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut agents = Agents::new("/p".into(), vec![agent], None);
        let mut tree = WidgetTree::new();
        agents.new_session(&mut tree, Some(0));
        let para = "The handler takes the shared state from an `Arc<Mutex<_>>`, locks it for as short a time as it can, and clones what it needs out before awaiting anything, so a slow client never holds the lock.";
        let code = "```rust\nasync fn list(State(db): State<Db>) -> Json<Vec<Todo>> {\n    let todos = db.read().unwrap();\n    Json(todos.values().cloned().collect())\n}\n```";
        let mut reply = String::new();
        for k in 0..12 {
            reply.push_str(&format!("## Part {k}\n\n{para}\n\n- **Routes** live in `routes.rs`\n- **State** is a map behind a lock\n\n{code}\n\n{para}\n\n"));
        }
        agents.chats[0].log.push(Entry::User {
            text: "Explain it all".into(),
            at: 1,
            done: None,
            resumed: false,
        });
        let container = agents.chats[0].container;
        tree.set_root(container);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        agents.sync_chat(&mut tree, 0);
        tree.layout((1000.0, 900.0), 2.0, &mut text);
        let chars: Vec<char> = reply.chars().collect();
        let mut times = Vec::new();
        for chunk in chars.chunks(40) {
            let s: String = chunk.iter().collect();
            agents.chats[0].log.stream(true, &s);
            let t = std::time::Instant::now();
            agents.sync_chat(&mut tree, 0);
            tree.layout((1000.0, 900.0), 2.0, &mut text);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let n = times.len();
        let (first, last) = (&times[..n / 10], &times[n - n / 10..]);
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let total: f64 = times.iter().sum();
        println!(
            "streaming {} chars in {n} chunks: first tenth {:.2} ms a chunk, last tenth {:.2} ms, total {:.0} ms",
            reply.len(),
            mean(first),
            mean(last),
            total
        );
    }

    /// Agents turned off leave the panel and New Session; the custom
    /// agent takes its command from Settings.
    #[test]
    fn agents_turn_on_and_off() {
        let agent = |id: &'static str, on| AgentContribution {
            id,
            name: id.into(),
            icon: None,
            command: custom_command(""),
            resolve: None,
            default_enabled: on,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut a = Agents::new(
            "/p".into(),
            vec![agent("one", true), agent(CUSTOM, false)],
            None,
        );
        assert!(a.has_agents());
        a.set_enabled(|id| id == CUSTOM);
        assert_eq!(a.enabled, [false, true]);
        assert_eq!(a.first_ready(), None, "no command yet");
        a.set_command(CUSTOM, "Mine", custom_command("/bin/sh -c x"));
        assert_eq!(a.first_ready(), Some(1));
        assert_eq!(a.agents[1].name, "Mine");
        a.set_enabled(|_| false);
        assert!(!a.has_agents());
    }
}
