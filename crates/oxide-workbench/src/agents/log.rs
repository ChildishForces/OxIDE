//! A session's log, laid out as OpenIDEA's (D-264): the conversation stays
//! readable because the work is folded away.
//!
//! - **Runs:** two or more steps in a row (thinking, tool calls) are one
//!   line, "Edited 2 files · Ran 3 commands · Read 4 files  +12 −3",
//!   folded; while the agent works it shimmers, with what it's doing now
//!   ("Read src/main.rs", "Thinking"). Open, the steps are listed under a
//!   rule, each a line of its own that opens to its diffs or output.
//! - **Turns:** a finished turn folds everything between your message and
//!   its last reply into one line ("… · 2 messages  +40 −3  1m 12s"), so it
//!   reads *your message → what was done → the answer*. Not while running,
//!   nor when something in it went wrong or still waits on you.
//! - Your messages are bubbles at the right under a bold "You", each as
//!   wide as its text (D-277); the agent's work and replies follow under
//!   its name, plain Markdown, the final reply of a turn signed with its time and how long
//!   the turn took. The working line at the end says what's happening and
//!   for how long.
//!
//! The log is a model ([`Entry`]) and rows worked out from it
//! ([`rows`]); [`Log::sync`] keeps the widgets matching, rebuilding only
//! rows that changed (a streaming reply is updated in place). It also finds
//! the session's references and artifacts ([`assets`]).

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::time::Instant;

use oxide_ui::kit::widgets::{FadeIn, ShimmerText};
use oxide_ui::kit::{Event, EventCx};

use super::*;

/// Now, in milliseconds since the epoch.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// What a log holds.
#[derive(Clone, Debug)]
pub(super) enum Entry {
    /// Your message: sent, and when its turn ended. `resumed`: not
    /// yours but the start of a turn the agent began on its own (a
    /// monitor firing, a background task finishing; D-1114), `text`
    /// saying so. It starts a turn as your message does (its work folds,
    /// its time is the turn's), and is drawn as a line, not a message.
    User {
        text: String,
        at: u64,
        done: Option<u64>,
        resumed: bool,
    },
    Agent {
        text: String,
    },
    /// The agent's thinking, until the next entry came.
    Thought {
        text: String,
        at: u64,
        done: Option<u64>,
    },
    Tool {
        call: ToolCall,
        at: u64,
        done: Option<u64>,
    },
    /// A permission request; answered with the option's name. A plan's
    /// (D-323) is reviewed in its card above the composer.
    Permission {
        id: Value,
        title: String,
        options: Vec<PermissionOption>,
        answered: Option<String>,
        plan: bool,
    },
    /// The agent's questions (D-322), answered in the card above the
    /// composer: what you answered, "Skipped" or "Cancelled".
    Question {
        id: Value,
        title: String,
        answered: Option<String>,
    },
    Plan(Vec<PlanEntry>),
    Note {
        text: String,
        error: bool,
    },
    /// The agent compacted its context (D-305): a line in the log instead
    /// of the summary it sends as your message. Its status as ACP gives
    /// it (`in_progress`, `completed`, `failed`, `cancelled`).
    Compaction {
        id: String,
        status: String,
        error: Option<String>,
    },
    /// The session summed up by its agent when asked (D-1077), not sent
    /// to it: a card of its own.
    Summary {
        text: String,
    },
    /// Pictures and videos the agent showed you (D-1797660549): with the
    /// IDE's `show_media` tool, or inline in its message. Thumbnails on
    /// its side of the log, opened as your message's are.
    Media {
        paths: Vec<PathBuf>,
    },
}

impl Entry {
    /// A step of work, folded with the steps beside it. A file's edit
    /// isn't: it's a line of its own ("Edited main.rs +3 −1"), as Air's.
    fn is_step(&self) -> bool {
        match self {
            Entry::Thought { .. } => true,
            Entry::Tool { call, .. } => !edits_files(call),
            _ => false,
        }
    }

    /// Whether a turn holding it stays unfolded: a failure, or a question
    /// still waiting.
    fn keeps_turn_open(&self) -> bool {
        matches!(
            self,
            Entry::Note { error: true, .. }
                | Entry::Permission { answered: None, .. }
                | Entry::Question { answered: None, .. }
        )
    }
}

/// A line of the log.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Entry(usize),
    /// Steps `first..=last`, folded into one line.
    Run(usize, usize),
    /// A finished turn's work: its message, and `first..=last` folded.
    Turn(usize, usize, usize),
    /// How many rows are left out above (a line to show them).
    Earlier(usize),
    /// The agent's name, heading what it did after your message (D-277).
    Actor(usize),
    /// A finished turn's changed files (its message, and its last
    /// entry), after its answer: Air's summary of each turn's changes.
    Changes(usize, usize),
}

/// Whether a tool call changed files: it reports a diff.
pub(super) fn edits_files(call: &ToolCall) -> bool {
    call.content
        .iter()
        .any(|c| matches!(c, ToolContent::Diff { .. }))
}

/// What an edit's line says: "Created", "Edited" or "Deleted" (while it
/// runs, "Creating"…), and the file's name (or "N files"), with the
/// folder it's in from the project's root.
pub(super) fn edit_title(call: &ToolCall, root: &Path) -> (String, String, String) {
    let mut paths: Vec<&Path> = Vec::new();
    let mut made = true;
    let mut emptied = true;
    for c in &call.content {
        if let ToolContent::Diff { path, old, new } = c {
            if !paths.contains(&path.as_path()) {
                paths.push(path);
            }
            made &= old.is_none();
            emptied &= new.is_empty() && old.as_ref().is_some_and(|o| !o.is_empty());
        }
    }
    let running = call.status != "completed" && call.status != "failed";
    let verb = match (call.kind.as_str(), made, emptied, running) {
        ("delete", ..) | (_, false, true, _) if !running => "Deleted",
        ("delete", ..) | (_, false, true, _) => "Deleting",
        (_, true, _, false) => "Created",
        (_, true, _, true) => "Creating",
        (_, _, _, false) => "Edited",
        _ => "Editing",
    };
    match paths.as_slice() {
        [one] => {
            let name = one
                .file_name()
                .map_or_else(|| one.display().to_string(), |n| n.to_string_lossy().into());
            let dir = one
                .parent()
                .map(|d| d.strip_prefix(root).unwrap_or(d))
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            (verb.into(), name, dir)
        }
        many => (verb.into(), format!("{} files", many.len()), String::new()),
    }
}

/// The files changed by finished edits among `entries` (and the
/// subagents they launched, from `children`), in the order first
/// changed, each with its edits in order.
pub(super) fn files_changed(
    entries: &[Entry],
    children: &std::collections::HashMap<String, Vec<Entry>>,
) -> Vec<(PathBuf, Vec<Step>)> {
    fn walk(
        entries: &[Entry],
        children: &std::collections::HashMap<String, Vec<Entry>>,
        out: &mut Vec<(PathBuf, Vec<Step>)>,
        depth: usize,
    ) {
        for e in entries {
            let Entry::Tool { call, .. } = e else {
                continue;
            };
            if call.status == "completed" {
                for c in &call.content {
                    if let ToolContent::Diff { path, old, new } = c {
                        let step = (old.clone(), new.clone());
                        match out.iter_mut().find(|(p, _)| p == path) {
                            // An update repeating its call isn't a second edit.
                            Some((_, steps)) if steps.last() == Some(&step) => {}
                            Some((_, steps)) => steps.push(step),
                            None => out.push((path.clone(), vec![step])),
                        }
                    }
                }
            }
            if depth < 8
                && let Some(kids) = children.get(&call.id)
            {
                walk(kids, children, out, depth + 1);
            }
        }
    }
    let mut out = Vec::new();
    walk(entries, children, &mut out, 0);
    out
}

/// Lines added and removed over a file's edits.
pub(super) fn steps_counts(steps: &[Step]) -> (usize, usize) {
    steps.iter().fold((0, 0), |(a, r), (old, new)| {
        let (x, y) = diff_counts(old.as_deref().unwrap_or(""), new);
        (a + x, r + y)
    })
}

/// The rows with a changes row after each finished turn that changed
/// files (`busy`: the last turn still runs), before the next message.
pub(super) fn with_changes(
    entries: &[Entry],
    children: &std::collections::HashMap<String, Vec<Entry>>,
    rows: Vec<Row>,
    busy: bool,
) -> Vec<Row> {
    let users: Vec<usize> = (0..entries.len())
        .filter(|&i| matches!(entries[i], Entry::User { .. }))
        .collect();
    // Each turn's changes row, by its message.
    let turn = |k: usize| -> Option<Row> {
        let u = users[k];
        let end = users.get(k + 1).copied().unwrap_or(entries.len());
        let running = busy && k + 1 == users.len();
        (!running && end > u + 1 && !files_changed(&entries[u + 1..end], children).is_empty())
            .then(|| Row::Changes(u, end - 1))
    };
    let mut out = Vec::with_capacity(rows.len() + users.len());
    // A turn's changes go after its rows, before any summary at its end.
    let put = |out: &mut Vec<Row>, c: Row| {
        let at = out.len()
            - out
                .iter()
                .rev()
                .take_while(
                    |r| matches!(r, Row::Entry(i) if matches!(entries[*i], Entry::Summary { .. })),
                )
                .count();
        out.insert(at, c);
    };
    let mut k = None::<usize>;
    for row in rows {
        if let Row::Entry(i) = row
            && matches!(entries[i], Entry::User { .. })
        {
            if let Some(prev) = k
                && let Some(c) = turn(prev)
            {
                put(&mut out, c);
            }
            k = users.iter().position(|&u| u == i);
        }
        out.push(row);
    }
    if let Some(prev) = k
        && let Some(c) = turn(prev)
    {
        put(&mut out, c);
    }
    out
}

/// Entries in `range` as rows: runs of two or more steps folded.
pub(super) fn group(entries: &[Entry], range: Range<usize>) -> Vec<Row> {
    let mut out = Vec::new();
    let mut i = range.start;
    while i < range.end {
        if entries[i].is_step() {
            let mut j = i;
            while j + 1 < range.end && entries[j + 1].is_step() {
                j += 1;
            }
            out.push(if j > i { Row::Run(i, j) } else { Row::Entry(i) });
            i = j + 1;
        } else {
            out.push(Row::Entry(i));
            i += 1;
        }
    }
    out
}

/// A finished turn's last reply, if its work folds: there's work before
/// it, and nothing in the turn failed or waits.
fn folds(entries: &[Entry], user: usize, end: usize) -> Option<usize> {
    let reply = (user + 1..end)
        .rev()
        .find(|&i| matches!(&entries[i], Entry::Agent { text, .. } if !text.trim().is_empty()))?;
    if reply == user + 1 || entries[user + 1..end].iter().any(Entry::keeps_turn_open) {
        return None;
    }
    Some(reply)
}

/// The log's rows: each turn your message, then (finished and foldable)
/// its work folded and its answer, else its entries with runs folded.
/// `busy`: the last turn is still running.
pub(super) fn rows(entries: &[Entry], busy: bool) -> Vec<Row> {
    let users: Vec<usize> = (0..entries.len())
        .filter(|&i| matches!(entries[i], Entry::User { .. }))
        .collect();
    let mut out = group(entries, 0..users.first().copied().unwrap_or(entries.len()));
    for (k, &u) in users.iter().enumerate() {
        let end = users.get(k + 1).copied().unwrap_or(entries.len());
        let running = busy && k + 1 == users.len();
        out.push(Row::Entry(u));
        match (!running).then(|| folds(entries, u, end)).flatten() {
            Some(reply) => {
                out.push(Row::Turn(u, u + 1, reply - 1));
                // A compaction, and what the agent showed you, stay in
                // sight when the turn's work folds.
                out.extend(
                    (u + 1..reply)
                        .filter(|&i| {
                            matches!(entries[i], Entry::Compaction { .. } | Entry::Media { .. })
                        })
                        .map(Row::Entry),
                );
                out.extend(group(entries, reply..end));
            }
            None => out.extend(group(entries, u + 1..end)),
        }
    }
    out
}

/// What steps did, counted (OpenIDEA's summary).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Work {
    pub subagents: usize,
    pub edited: usize,
    pub run: usize,
    pub read: usize,
    pub search: usize,
    pub fetch: usize,
    pub other: usize,
    pub thoughts: usize,
    pub messages: usize,
    pub added: usize,
    pub removed: usize,
}

/// The work in `entries`: subagents launched (the calls in `subagents`;
/// D-1091), tools by kind; files edited (by path, from diffs or else
/// locations) with their lines added and removed.
pub(super) fn work(entries: &[Entry], subagents: &HashSet<String>) -> Work {
    let mut w = Work::default();
    let mut edited: HashSet<PathBuf> = HashSet::new();
    for e in entries {
        match e {
            Entry::Thought { .. } => w.thoughts += 1,
            Entry::Agent { text, .. } if !text.trim().is_empty() => w.messages += 1,
            Entry::Tool { call, .. } if subagents.contains(&call.id) => w.subagents += 1,
            Entry::Tool { call, .. } => match call.kind.as_str() {
                "read" => w.read += 1,
                "search" => w.search += 1,
                "execute" => w.run += 1,
                "fetch" => w.fetch += 1,
                "think" => {}
                "edit" | "delete" | "move" => {
                    let mut any = false;
                    for c in &call.content {
                        if let ToolContent::Diff { path, old, new } = c {
                            any = true;
                            edited.insert(path.clone());
                            let (a, r) = diff_counts(old.as_deref().unwrap_or(""), new);
                            w.added += a;
                            w.removed += r;
                        }
                    }
                    if !any {
                        edited.extend(call.locations.iter().map(|l| l.0.clone()));
                    }
                }
                _ => w.other += 1,
            },
            _ => {}
        }
    }
    w.edited = edited.len();
    w
}

/// Lines added and removed from `old` to `new`.
pub(super) fn diff_counts(old: &str, new: &str) -> (usize, usize) {
    oxide_git::line_changes(old, new)
        .iter()
        .fold((0, 0), |(a, r), c| (a + c.new.len(), r + c.old.len()))
}

/// "Edited 2 files · Ran 3 commands · Read 4 files" (`messages`: and the
/// replies, for a folded turn); "Reasoning" for thinking only.
pub(super) fn summary(w: &Work, messages: bool) -> String {
    let plural = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| {
            if n == 1 {
                one.to_string()
            } else {
                many.replace("{}", &n.to_string())
            }
        })
    };
    let parts: Vec<String> = [
        plural(w.subagents, "1 subagent", "{} subagents"),
        plural(w.edited, "Edited 1 file", "Edited {} files"),
        plural(w.run, "Ran 1 command", "Ran {} commands"),
        plural(w.read, "Read 1 file", "Read {} files"),
        plural(w.search, "Searched once", "Searched {} times"),
        plural(w.fetch, "Fetched 1 page", "Fetched {} pages"),
        plural(w.other, "1 other tool call", "{} other tool calls"),
        if messages {
            plural(w.messages, "1 message", "{} messages")
        } else {
            None
        },
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        return if w.thoughts > 0 {
            "Reasoning".into()
        } else {
            "No tool calls".into()
        };
    }
    parts.join(" · ")
}

/// A duration as OpenIDEA's: "450ms", "12s", "3m 05s", "1h 02m".
pub(super) fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0 => format!("{ms}ms"),
        1..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

/// A time of day, local: "14:05".
pub(super) fn clock(ms: u64) -> String {
    let offset = oxide_ui::local_utc_offset() as i64;
    let secs = ((ms / 1000) as i64 + offset).rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// A tool's title for a line, without the project's path in it.
/// `text`'s first line with anything in it, "…" after it if more follows.
fn first_line(text: &str) -> String {
    let mut lines = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        return String::new();
    };
    if lines.next().is_some() {
        format!("{first} \u{2026}")
    } else {
        first.to_string()
    }
}

fn short_title(call: &ToolCall, root: &Path) -> String {
    let root = format!("{}/", root.display());
    call.title.replace(&root, "")
}

/// What's happening now in `entries` (a run, the log's end): the last
/// running tool's title, or "Thinking".
fn current(entries: &[Entry], root: &Path) -> Option<String> {
    match entries.last()? {
        Entry::Thought { .. } => Some("Thinking".into()),
        Entry::Tool { call, .. } if call.status != "completed" && call.status != "failed" => {
            Some(short_title(call, root))
        }
        _ => None,
    }
}

/// The working line's text: what the last entry says is going on.
fn working_label(entries: &[Entry]) -> &'static str {
    // A question waiting on you (D-322), as OpenIDEA's; a plan (D-323).
    if entries
        .iter()
        .any(|e| matches!(e, Entry::Question { answered: None, .. }))
    {
        return "Waiting for your answer…";
    }
    if entries.iter().any(|e| {
        matches!(
            e,
            Entry::Permission {
                answered: None,
                plan: true,
                ..
            }
        )
    }) {
        return "Waiting for your review…";
    }
    match entries.last() {
        Some(Entry::Thought { .. }) => "Thinking…",
        Some(Entry::Agent { .. }) => "Writing…",
        // A step that's finished: the agent's thinking again (D-281).
        Some(Entry::Tool { call, .. }) if call.status == "completed" || call.status == "failed" => {
            "Thinking…"
        }
        Some(Entry::Tool { call, .. }) => match call.kind.as_str() {
            "read" => "Reading…",
            "edit" | "delete" | "move" => "Editing…",
            "search" => "Searching…",
            "execute" => "Running a command…",
            "fetch" => "Fetching…",
            _ => "Working…",
        },
        _ => "Thinking…",
    }
}

// ── References and artifacts ─────────────────────────────────────────

/// Something the session points at (OpenIDEA's pills above the prompt).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Asset {
    /// An issue, pull request, commit or discussion (GitHub, GitLab):
    /// what it is, its short name ("owner/repo#12"), its URL.
    Reference {
        kind: &'static str,
        label: String,
        url: String,
    },
    Website {
        label: String,
        url: String,
    },
    File(PathBuf),
}

impl Asset {
    pub fn is_reference(&self) -> bool {
        matches!(self, Asset::Reference { .. })
    }
}

/// The URLs in `text`.
pub(super) fn urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices("http") {
        let rest = &text[i..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || "<>\"'`()[]{}|".contains(c))
            .unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if url.len() > 10 && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
    out
}

/// A URL as a reference, if it's an issue, pull request, commit or
/// discussion on GitHub or GitLab.
pub(super) fn reference(url: &str) -> Option<Asset> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let rest = rest.split(['#', '?']).next()?;
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    let (host, owner, repo) = (*parts.first()?, *parts.get(1)?, *parts.get(2)?);
    let repo_name = format!("{owner}/{repo}");
    let (kind, id) = match host {
        "github.com" => match (parts.get(3).copied(), parts.get(4).copied()) {
            (Some("issues"), Some(n)) => ("Issue", format!("#{n}")),
            (Some("pull"), Some(n)) => ("Pull request", format!("#{n}")),
            (Some("commit"), Some(sha)) => ("Commit", format!("@{}", &sha[..sha.len().min(7)])),
            (Some("discussions"), Some(n)) => ("Discussion", format!("#{n}")),
            _ => return None,
        },
        h if h.starts_with("gitlab.") => {
            let dash = parts.iter().position(|p| *p == "-")?;
            let repo_name = parts[1..dash].join("/");
            let (k, id) = match (parts.get(dash + 1).copied(), parts.get(dash + 2).copied()) {
                (Some("issues"), Some(n)) => ("Issue", format!("#{n}")),
                (Some("merge_requests"), Some(n)) => ("Merge request", format!("!{n}")),
                (Some("commit"), Some(sha)) => ("Commit", format!("@{}", &sha[..sha.len().min(7)])),
                _ => return None,
            };
            return Some(Asset::Reference {
                kind: k,
                label: format!("{repo_name}{id}"),
                url: url.to_string(),
            });
        }
        _ => return None,
    };
    Some(Asset::Reference {
        kind,
        label: format!("{repo_name}{id}"),
        url: url.to_string(),
    })
}

/// Hosts never worth listing (badges, specs, package registries, APIs).
const NOISE_HOSTS: &[&str] = &[
    "w3.org",
    "www.w3.org",
    "shields.io",
    "img.shields.io",
    "raw.githubusercontent.com",
    "crates.io",
    "docs.rs",
    "api.github.com",
    "npmjs.com",
    "www.npmjs.com",
    "registry.npmjs.org",
    "schema.org",
    "json-schema.org",
    "example.com",
];

/// Hosts whose links count even from tool output: dashboards and docs.
const DASHBOARD_HOSTS: &[&str] = &[
    "datadoghq",
    "grafana",
    "kibana",
    "sentry.io",
    "notion.so",
    "figma.com",
    "docs.google.com",
    "atlassian.net",
    "slack.com",
    "linear.app",
];

fn host(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
}

/// A website's name for its row: its host and path, cut at 48 characters.
fn website_label(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let rest = rest
        .strip_prefix("www.")
        .unwrap_or(rest)
        .trim_end_matches('/');
    if rest.chars().count() > 48 {
        format!("{}…", rest.chars().take(47).collect::<String>())
    } else {
        rest.to_string()
    }
}

/// Files that count as artifacts: documents, images, notebooks, archives
/// (source code edits are changes, not artifacts).
const ARTIFACT_EXTENSIONS: &[&str] = &[
    "md",
    "mdx",
    "rst",
    "txt",
    "pdf",
    "docx",
    "xlsx",
    "pptx",
    "csv",
    "ipynb",
    "svg",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "mp4",
    "html",
    "zip",
    "excalidraw",
];
/// Of those, what counts even when only read.
const STANDALONE: &[&str] = &["pdf", "docx", "xlsx", "pptx", "ipynb", "excalidraw"];
fn extension(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Whether a file can be an artifact: not a project's own boilerplate
/// (a Markdown file named in capitals: README, CHANGELOG, agents'
/// instruction files), a licence, or anything in a hidden folder or a
/// dependency or build folder.
fn plain_file(p: &Path) -> bool {
    let stem = p
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let shouting = !stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_uppercase() || c == '_' || c == '-');
    let licence = stem.eq_ignore_ascii_case("license") || stem.eq_ignore_ascii_case("licence");
    let hidden = p.components().any(|c| {
        let c = c.as_os_str().to_string_lossy();
        (c.starts_with('.') && c.len() > 1 && c != "..")
            || matches!(c.as_ref(), "node_modules" | "target" | "dist" | "build")
    });
    !(shouting && extension(p) == "md") && !licence && !hidden
}

/// Paths in backticks in `text` (as agents name files).
fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter(|t| !t.contains(char::is_whitespace) && t.contains('.'))
        .map(str::to_string)
        .collect()
}

/// The session's references (newest first) and artifacts: issues, pull
/// requests and commits linked anywhere; websites from your and the
/// agent's words (and dashboards from tool output); documents the agent
/// wrote or edited, read (standalone ones) or named, that exist.
pub(super) fn assets(entries: &[Entry], root: &Path) -> Vec<Asset> {
    let mut out: Vec<Asset> = Vec::new();
    let push = |a: Asset, out: &mut Vec<Asset>| {
        if !out.contains(&a) {
            out.push(a);
        }
    };
    let from_url = |url: &str, prose: bool, out: &mut Vec<Asset>| {
        if let Some(r) = reference(url) {
            push(r, out);
            return;
        }
        let h = host(url);
        let local = h == "localhost" || h.starts_with("127.");
        if NOISE_HOSTS.contains(&h)
            || h.ends_with("github.com")
            || (local && !prose)
            || (!prose && !DASHBOARD_HOSTS.iter().any(|d| h.contains(d)))
        {
            return;
        }
        push(
            Asset::Website {
                label: website_label(url),
                url: url.to_string(),
            },
            out,
        );
    };
    let resolve = |p: &str| {
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        }
    };
    for e in entries {
        match e {
            Entry::User { text, .. } | Entry::Agent { text, .. } => {
                for u in urls(text) {
                    from_url(&u, true, &mut out);
                }
                if let Entry::Agent { text, .. } = e {
                    for t in backticked(text) {
                        let p = resolve(&t);
                        if ARTIFACT_EXTENSIONS.contains(&extension(&p).as_str())
                            && plain_file(&p)
                            && p.is_file()
                        {
                            push(Asset::File(p), &mut out);
                        }
                    }
                }
            }
            Entry::Tool { call, .. } => {
                if call.kind == "fetch" {
                    for u in urls(&call.title) {
                        from_url(&u, true, &mut out);
                    }
                }
                for c in &call.content {
                    match c {
                        ToolContent::Text(t) => {
                            for u in urls(t) {
                                from_url(&u, false, &mut out);
                            }
                        }
                        ToolContent::Diff { path, .. }
                            if ARTIFACT_EXTENSIONS.contains(&extension(path).as_str())
                                && plain_file(path) =>
                        {
                            push(Asset::File(path.clone()), &mut out);
                        }
                        _ => {}
                    }
                }
                let wrote = matches!(call.kind.as_str(), "edit" | "move");
                for (p, _) in &call.locations {
                    let ext = extension(p);
                    let counts = if wrote {
                        ARTIFACT_EXTENSIONS.contains(&ext.as_str())
                    } else {
                        call.kind == "read" && STANDALONE.contains(&ext.as_str())
                    };
                    if counts && plain_file(p) {
                        push(Asset::File(p.clone()), &mut out);
                    }
                }
            }
            _ => {}
        }
    }
    // References newest first, as OpenIDEA lists them.
    let (mut refs, rest): (Vec<Asset>, Vec<Asset>) = out.into_iter().partition(Asset::is_reference);
    refs.reverse();
    refs.extend(rest);
    refs
}

// ── The widgets ──────────────────────────────────────────────────────

/// Kind colours of a step's icon and texts (OpenIDEA's dark tokens).
pub(super) const FG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_LABEL;
pub(super) const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
pub(super) const SUBTLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::FILL_SUBTLE;
const RULE: oxide_ui::theme::Token = oxide_ui::theme::FILL;
const ROW_H: f32 = 24.0;

/// A part of a line: its text, and whether it shimmers while the line is
/// live.
struct Part {
    text: ShimmerText,
    shimmers: bool,
}

/// A folded line (OpenIDEA's summaries, step lines): a chevron if it
/// opens, an icon, its parts, and at the right a muted note (a duration)
/// and a status icon. Hovered, it's tinted; a click opens or closes it.
pub(super) struct FoldLine {
    open: Option<bool>,
    icon: Option<Icon>,
    parts: Vec<Part>,
    right: Option<ShimmerText>,
    status: Option<Icon>,
    /// An exit code's badge (its text; whether it's success).
    badge: Option<(ShimmerText, bool)>,
    /// Shimmering since (its parts that shimmer do).
    live: Option<Instant>,
    on_click: Box<dyn FnMut()>,
    label: String,
}

impl FoldLine {
    pub fn new(open: Option<bool>, f: impl FnMut() + 'static) -> Self {
        Self {
            open,
            icon: None,
            parts: Vec::new(),
            right: None,
            status: None,
            badge: None,
            live: None,
            on_click: Box::new(f),
            label: String::new(),
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A part in `color` (12 px); `shimmers`: while the line is live.
    pub fn part(
        mut self,
        text: &str,
        color: impl Into<oxide_ui::theme::Paint>,
        shimmers: bool,
    ) -> Self {
        // One line: a command's title may be a whole script (a heredoc),
        // whose next lines were drawn under the row, cut off (D-281).
        let text = &first_line(text);
        if text.is_empty() {
            return self;
        }
        if !self.label.is_empty() {
            self.label.push(' ');
        }
        self.label.push_str(text);
        self.parts.push(Part {
            text: ShimmerText::new(
                text,
                color,
                oxide_ui::kit::widgets::shimmer::GLOW,
                oxide_ui::kit::widgets::ui_style(12.0),
            ),
            shimmers,
        });
        self
    }

    pub fn right(mut self, text: &str) -> Self {
        if !text.is_empty() {
            self.right = Some(ShimmerText::new(
                text,
                SUBTLE,
                SUBTLE,
                oxide_ui::kit::widgets::ui_style(12.0),
            ));
        }
        self
    }

    /// A small tinted badge after the parts ("exit 0" green, else red).
    pub fn badge(mut self, text: &str, ok: bool) -> Self {
        self.badge = Some((
            ShimmerText::new(
                text,
                if ok { ADDED } else { REMOVED },
                FG,
                oxide_ui::kit::widgets::ui_style(11.0),
            ),
            ok,
        ));
        self
    }

    pub fn status(mut self, icon: Option<&Icon>) -> Self {
        self.status = icon.cloned();
        self
    }

    pub fn live(mut self, live: bool) -> Self {
        self.live = live.then(Instant::now);
        self
    }
}

impl Widget for FoldLine {
    /// The pointing hand on a line that folds, as a `Disclosure`.
    fn mouse_cursor(&self, _frame: Rect, _pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        self.open
            .is_some()
            .then_some(winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(ROW_H),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() && self.open.is_some() {
            cx.scene
                .quad(oxide_render::Quad::fill(b, HOVER.get()).rounded(4.0));
        }
        let mid = |h: f32| b.y + (b.h - h) / 2.0;
        let mut right = b.x + b.w - 4.0;
        if let Some(icon) = &self.status {
            right -= 14.0;
            cx.text
                .paint_icon(cx.scene, icon, (right, mid(14.0)), 14.0, 1.0);
            right -= 6.0;
        }
        if let Some(r) = &mut self.right {
            let (w, h) = r.size(cx.text, s);
            right -= w;
            r.paint(cx, (right, mid(h)), None);
            right -= 8.0;
        }
        let mut x = b.x + 4.0;
        if let Some(open) = self.open {
            let chevron = if open {
                oxide_ui::icons::chevron_down()
            } else {
                oxide_ui::icons::chevron_right()
            };
            cx.text
                .paint_icon(cx.scene, chevron, (x, mid(14.0)), 14.0, 0.8);
            x += 18.0;
        }
        if let Some(icon) = &self.icon {
            cx.text
                .paint_icon(cx.scene, icon, (x, mid(14.0)), 14.0, 1.0);
            x += 20.0;
        }
        let t = self.live.map(|t| t.elapsed().as_secs_f32());
        cx.scene
            .push_clip(Rect::new(b.x, b.y, (right - b.x).max(0.0), b.h));
        // Each part in the room left; one that doesn't fit is cut with "…"
        // and ends the line (D-298).
        let mut cut = false;
        for p in &mut self.parts {
            let (w, h) = p.text.size(cx.text, s);
            let room = right - x;
            if room < 12.0 {
                cut = true;
                break;
            }
            p.text
                .paint_within(cx, (x, mid(h)), if p.shimmers { t } else { None }, room);
            if w > room {
                cut = true;
                break;
            }
            x += w + 8.0;
        }
        if let Some((text, ok)) = &mut self.badge
            && !cut
            && text.size(cx.text, s).0 + 8.0 <= right - x
        {
            let (w, h) = text.size(cx.text, s);
            let tint = if *ok { ADDED } else { REMOVED };
            let pill = Rect::new(x, mid(h + 2.0), w + 8.0, h + 2.0);
            cx.scene
                .quad(oxide_render::Quad::fill(pill, tint.with_alpha(0.18)).rounded(3.0));
            text.paint(cx, (x + 4.0, mid(h)), None);
        }
        cx.scene.pop_clip();
        if self.live.is_some() && self.parts.iter().any(|p| p.shimmers) {
            cx.set_needs_display_in_at(b, Instant::now() + oxide_ui::kit::widgets::shimmer::FRAME);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.open.is_none() {
            return false;
        }
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                false
            }
            Event::MouseDown { .. } => {
                (self.on_click)();
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(if self.open.is_some() {
            accesskit::Role::Button
        } else {
            accesskit::Role::Label
        });
        cx.node.set_label(self.label.clone());
        if let Some(open) = self.open {
            cx.node.set_expanded(open);
            cx.node.add_action(accesskit::Action::Click);
        }
    }

    oxide_ui::impl_as_any!();
}

/// The working line at the log's end: what's going on, shimmering, and
/// for how long (ticking each second).
pub(super) struct WorkingLine {
    label: ShimmerText,
    since: u64,
    epoch: Instant,
}

impl WorkingLine {
    fn new(label: &str, since: u64) -> Self {
        Self {
            label: ShimmerText::new(
                label,
                MUTED,
                oxide_ui::kit::widgets::shimmer::GLOW,
                oxide_ui::kit::widgets::ui_style(12.0),
            ),
            since,
            epoch: Instant::now(),
        }
    }
}

impl Widget for WorkingLine {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(ROW_H),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let (w, h) = self.label.size(cx.text, s);
        let y = b.y + (b.h - h) / 2.0;
        let t = self.epoch.elapsed().as_secs_f32();
        self.label.paint(cx, (b.x + 4.0, y), Some(t));
        let elapsed = duration(now_ms().saturating_sub(self.since) / 1000 * 1000);
        let mut e = ShimmerText::new(
            elapsed,
            SUBTLE,
            SUBTLE,
            oxide_ui::kit::widgets::ui_style(12.0),
        );
        e.paint(cx, (b.x + 4.0 + w + 8.0, y), None);
        cx.set_needs_display_in_at(b, Instant::now() + oxide_ui::kit::widgets::shimmer::FRAME);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Status);
        cx.node.set_value(self.label.text());
    }

    oxide_ui::impl_as_any!();
}

/// What a conversation looks like while it loads (D-321): grey bars in
/// the log's own layout, your messages as bubbles at the right under
/// "You", the agent's as lines of text under its name, a folded step, as
/// far down as there's room, pulsing slowly. Shown in the transcript's
/// place while a session loads; drawn only then, so it costs nothing
/// otherwise.
pub(super) struct Skeleton {
    epoch: Instant,
}

impl Skeleton {
    pub(super) fn new() -> Self {
        Self {
            epoch: Instant::now(),
        }
    }

    /// The pulse: 1.0 to 0.5 and back every 1.6 s, eased.
    fn pulse(&self) -> f32 {
        let t = (self.epoch.elapsed().as_secs_f32() / 1.6).fract();
        let wave = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
        1.0 - 0.5 * wave
    }
}

/// A bar of the skeleton: where (fractions of the column's width from its
/// left, a height) and how far below the one before.
#[derive(Clone, Copy)]
enum Bar {
    /// From `x` (0–1 of the width), `w` wide (0–1), `h` tall, `gap` below
    /// the previous bar's bottom.
    Line { x: f32, w: f32, h: f32, gap: f32 },
    /// A bubble at the right, `w` wide (0–1), `h` tall.
    Bubble { w: f32, h: f32, gap: f32 },
}

/// One exchange: you, then the agent (name, lines, a folded step, lines).
/// Widths vary between the exchanges so it doesn't look stamped.
fn exchange(n: usize) -> Vec<Bar> {
    let v = [0.0, 0.08, -0.06, 0.04][n % 4];
    let line = |x: f32, w: f32, gap: f32| Bar::Line { x, w, h: 9.0, gap };
    vec![
        // "You", then the bubble.
        Bar::Line {
            x: 0.96,
            w: 0.04,
            h: 9.0,
            gap: if n == 0 { 4.0 } else { 26.0 },
        },
        Bar::Bubble {
            w: 0.38 + v,
            h: 34.0,
            gap: 8.0,
        },
        // The agent's name, its text, a folded step, more text.
        line(0.0, 0.07, 26.0),
        line(0.0, 0.92 - v / 2.0, 12.0),
        line(0.0, 0.86 + v / 2.0, 9.0),
        line(0.0, 0.58 - v, 9.0),
        Bar::Line {
            x: 0.0,
            w: 0.26 + v / 2.0,
            h: 12.0,
            gap: 18.0,
        },
        line(0.0, 0.9, 18.0),
        line(0.0, 0.44 + v, 9.0),
    ]
}

impl Widget for Skeleton {
    fn style(&self) -> Style {
        // As the log's column: at most its width, centred, padded alike.
        let pad = LengthPercentage::length;
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::auto(),
                height: LengthPercentageAuto::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            max_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(super::LOG_WIDTH),
                height: LengthPercentageAuto::auto(),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::auto(),
                right: LengthPercentageAuto::auto(),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(30.0),
                right: pad(30.0),
                top: pad(16.0),
                bottom: pad(16.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let snap = |v: f32| (v * s).round() / s;
        // The padding (as `style`'s).
        let (x0, w) = (b.x + 30.0, (b.w - 60.0).max(0.0));
        let bottom = b.y + b.h - 16.0;
        let alpha = self.pulse();
        let bar = RULE.with_alpha(alpha);
        let bubble = HOVER.with_alpha(alpha);
        let mut y = b.y + 16.0;
        'out: for n in 0.. {
            for part in exchange(n) {
                let (rect, color, radius) = match part {
                    Bar::Line { x, w: bw, h, gap } => {
                        y += gap;
                        (Rect::new(x0 + x * w, y, bw * w, h), bar, h / 2.0)
                    }
                    Bar::Bubble { w: bw, h, gap } => {
                        y += gap;
                        (Rect::new(x0 + w * (1.0 - bw), y, bw * w, h), bubble, 6.0)
                    }
                };
                if rect.y + rect.h > bottom {
                    break 'out;
                }
                let r = Rect::new(snap(rect.x), snap(rect.y), snap(rect.w), snap(rect.h));
                cx.scene
                    .quad(oxide_render::Quad::fill(r, color).rounded(radius));
                // A bubble's text: two bars inside it.
                if let Bar::Bubble { .. } = part {
                    for (i, f) in [0.8, 0.5].into_iter().enumerate() {
                        let t = Rect::new(
                            r.x + 10.0,
                            r.y + 7.0 + i as f32 * 12.0,
                            (r.w - 20.0) * f,
                            8.0,
                        );
                        cx.scene.quad(
                            oxide_render::Quad::fill(
                                Rect::new(snap(t.x), snap(t.y), snap(t.w), snap(t.h)),
                                bar,
                            )
                            .rounded(4.0),
                        );
                    }
                }
                y = rect.y + rect.h;
            }
        }
        cx.set_needs_display_in_at(b, Instant::now() + oxide_ui::kit::widgets::shimmer::FRAME);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ProgressIndicator);
        cx.node.set_label("Loading the conversation");
        cx.node.set_busy();
    }

    oxide_ui::impl_as_any!();
}

/// A step's icon by its kind.
fn kind_icon(kind: &str) -> &'static Icon {
    match kind {
        "read" => oxide_ui::icons::doc_read(),
        "edit" | "delete" | "move" => oxide_ui::icons::doc_edit(),
        "search" => oxide_ui::icons::general_search(),
        "execute" => oxide_ui::icons::shell(),
        "fetch" => oxide_ui::icons::inline_browse(),
        _ => oxide_ui::icons::config(),
    }
}

/// A step's status at the right: done, failed, or nothing while running.
fn step_status(call: &ToolCall) -> Option<&'static Icon> {
    match call.status.as_str() {
        "completed" => Some(oxide_ui::icons::test_passed()),
        "failed" => Some(oxide_ui::icons::test_error()),
        _ => None,
    }
}

/// A shown row: its key, what it was built from, its streamed text's
/// hash (a reply updated in place), its widget.
struct Shown {
    key: String,
    sig: u64,
    text: u64,
    widget: WidgetId,
}

/// A row to show.
struct Spec {
    key: String,
    sig: u64,
    text: u64,
    row: Row,
}

fn hash(h: &impl Hash) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

/// What an entry's widget is built from (not a reply's text: that's
/// updated in place).
fn entry_sig(e: &Entry, h: &mut std::collections::hash_map::DefaultHasher) {
    match e {
        Entry::User { text, resumed, .. } => (0, text, resumed).hash(h),
        Entry::Agent { .. } => 1.hash(h),
        Entry::Thought { text, done, .. } => (2, text, done.is_some()).hash(h),
        Entry::Tool { call, done, .. } => {
            (3, &call.title, &call.status, &call.kind, done.is_some()).hash(h);
            (&call.output, call.exit_code).hash(h);
            for c in &call.content {
                match c {
                    ToolContent::Text(t) => t.hash(h),
                    ToolContent::Diff { path, old, new } => (path, old, new).hash(h),
                    ToolContent::Terminal(t) => t.hash(h),
                }
            }
        }
        Entry::Permission {
            title,
            answered,
            plan,
            ..
        } => (4, title, answered, plan).hash(h),
        Entry::Plan(p) => {
            5.hash(h);
            for e in p {
                (&e.content, &e.status).hash(h);
            }
        }
        Entry::Note { text, error } => (6, text, error).hash(h),
        Entry::Question {
            title, answered, ..
        } => (8, title, answered).hash(h),
        Entry::Compaction { status, error, .. } => (7, status, error).hash(h),
        Entry::Summary { text } => (9, text).hash(h),
        Entry::Media { paths } => (10, paths).hash(h),
    }
}

/// A session's log and its widgets.
#[derive(Default)]
pub(super) struct Log {
    pub entries: Vec<Entry>,
    /// Folds opened (by row key: `run:3`, `turn:0`, `step:3`).
    pub open: HashSet<String>,
    /// The model changed since the widgets were last made to match.
    pub dirty: bool,
    /// Bumped each time the widgets are made to match a changed model
    /// (what's derived from it, the pills, follows).
    pub version: u64,
    /// How many rows show, from the end (D-265: long histories load in
    /// steps of [`PAGE`] as you scroll up); 0 before the first sync.
    pub limit: usize,
    /// The agent forks sessions (the final reply's Fork).
    pub can_fork: bool,
    /// The agent's name, over its part of each turn (D-277).
    pub agent_name: String,
    /// Who the messages sent to the agent are from, if not you (a
    /// subagent's tab: the agent that launched it; D-765).
    pub asker: Option<String>,
    /// Shown to read only (a subagent's tab): no Quote Reply.
    pub read_only: bool,
    /// Rows left out above, as of the last sync.
    hidden: usize,
    shown: Vec<Shown>,
    /// The working line, if shown (its label).
    working: Option<(WidgetId, &'static str)>,
    /// Subagents (D-368): the tool calls that launched one, and the work
    /// each did (its messages, thoughts and tool calls) by its launch's
    /// id, shown folded under the launch rather than in the log's flow.
    pub subagents: HashSet<String>,
    pub children: std::collections::HashMap<String, Vec<Entry>>,
    /// Launches whose subagent runs in the background (D-1091): when it
    /// ended, `None` while it works on after its call ended.
    pub background: std::collections::HashMap<String, Option<u64>>,
    /// Reports subagents handed back, by their launch's id (D-1091).
    pub reports: std::collections::HashMap<String, String>,
    /// The message the agent's last update was part of, and whether it
    /// changed since the last reply's text (D-1091).
    message: Option<String>,
    new_message: bool,
    /// The message last focused (clicked, selected in): selecting in
    /// another clears its selection, so the log shows one, the one ⌘C
    /// copies.
    selected_doc: Option<WidgetId>,
    /// The entry each entry's widgets show, by the widget built for it
    /// (its fold's key: `step:3`, `sub:<launch>:2`, `report:<launch>`):
    /// a rebuilt row's views pair with the same entry's, not another's
    /// with the same text.
    origins: RefCell<std::collections::HashMap<WidgetId, String>>,
}

/// What a session said and did so far, set aside while it's loaded again.
#[derive(Default)]
pub(super) struct History {
    entries: Vec<Entry>,
    subagents: HashSet<String>,
    children: std::collections::HashMap<String, Vec<Entry>>,
    background: std::collections::HashMap<String, Option<u64>>,
    reports: std::collections::HashMap<String, String>,
}

/// A subagent as Agent Sessions lists it: under its session, or under
/// the subagent that launched it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SubRow {
    /// Its launch's tool call id.
    pub launch: String,
    /// 1: launched by the session's agent; 2: by one of its subagents…
    pub depth: u16,
    /// "Explore: Find the parser".
    pub title: String,
    pub running: bool,
    pub failed: bool,
}

/// Rows shown at first, and added each time earlier ones are asked for
/// (OpenIDEA's 40).
pub(super) const PAGE: usize = 40;

impl Log {
    /// An empty log of a session with `agent` (its name over its turns).
    pub fn for_agent(agent: &str) -> Self {
        Self {
            agent_name: agent.to_string(),
            ..Self::default()
        }
    }

    /// Whether rows are left out above (earlier history to load).
    pub fn has_earlier(&self) -> bool {
        self.limit > 0 && self.hidden > 0
    }

    pub fn push(&mut self, e: Entry) {
        // Thinking ends when anything else comes.
        if let Some(Entry::Thought { done, .. }) = self.entries.last_mut()
            && done.is_none()
        {
            *done = Some(now_ms());
        }
        self.entries.push(e);
        self.dirty = true;
    }

    /// Its history taken out (the log is empty), for a replay to fill.
    pub fn take_history(&mut self) -> History {
        self.dirty = true;
        History {
            entries: std::mem::take(&mut self.entries),
            subagents: std::mem::take(&mut self.subagents),
            children: std::mem::take(&mut self.children),
            background: std::mem::take(&mut self.background),
            reports: std::mem::take(&mut self.reports),
        }
    }

    /// `h` in place of what's there (a replay that didn't finish).
    pub fn set_history(&mut self, h: History) {
        self.dirty = true;
        self.entries = h.entries;
        self.subagents = h.subagents;
        self.children = h.children;
        self.background = h.background;
        self.reports = h.reports;
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The tool call `id` launched a subagent: it shows as one, its work
    /// under it (D-368).
    pub fn mark_subagent(&mut self, id: &str) {
        if self.subagents.insert(id.to_string()) {
            self.dirty = true;
        }
    }

    /// The launch `id`'s subagent runs in the background (D-1091): it
    /// works on after the call ends.
    pub fn mark_background(&mut self, id: &str) {
        if !self.background.contains_key(id) {
            self.background.insert(id.to_string(), None);
            self.dirty = true;
        }
    }

    /// The input tool call `id` was last given, here or in a subagent's
    /// work.
    pub fn call_input(&self, id: &str) -> Option<&Value> {
        self.entries
            .iter()
            .rev()
            .chain(self.children.values().flatten())
            .find_map(|e| match e {
                Entry::Tool { call, .. } if call.id == id => Some(call),
                _ => None,
            })
            .and_then(|c| c.raw_input.as_ref())
    }

    /// The subagent launched by `launch` hands its report back: it has
    /// ended (D-1091).
    pub fn hand_back(&mut self, launch: &str, report: Option<String>) {
        self.subagents.insert(launch.to_string());
        if let Some(r) = report.filter(|r| !r.trim().is_empty()) {
            self.reports.insert(launch.to_string(), r);
        }
        if let Some(end @ None) = self.background.get_mut(launch) {
            *end = Some(now_ms());
        }
        self.dirty = true;
    }

    /// No background subagent works on: the turn ended, or the session
    /// was replayed (D-1091).
    pub fn settle_background(&mut self) {
        let t = now_ms();
        for end in self.background.values_mut().filter(|e| e.is_none()) {
            *end = Some(t);
            self.dirty = true;
        }
    }

    /// Whether the subagent `call` launched still works: its call runs,
    /// or it works on in the background (D-1091).
    pub fn sub_running(&self, call: &ToolCall) -> bool {
        (call.status != "completed" && call.status != "failed")
            || matches!(self.background.get(&call.id), Some(None))
    }

    /// When the subagent `call` launched ended, its call having ended at
    /// `done` (a background one's when it handed back; D-1091).
    fn sub_done(&self, call: &ToolCall, done: Option<u64>) -> Option<u64> {
        match self.background.get(&call.id) {
            Some(end) => *end,
            None => done,
        }
    }

    /// The report of the subagent `call` launched, once it's done: what it
    /// handed back, else the call's text (not a background launch's, which
    /// only says it started; D-1091).
    fn sub_report(&self, call: &ToolCall) -> Option<String> {
        if let Some(r) = self.reports.get(&call.id) {
            return Some(r.clone());
        }
        if self.background.contains_key(&call.id) {
            return None;
        }
        let report: Vec<&str> = call
            .content
            .iter()
            .filter_map(|c| match c {
                ToolContent::Text(t) if !t.trim().is_empty() => Some(t.as_str()),
                _ => None,
            })
            .collect();
        if report.is_empty() {
            return call
                .output
                .as_deref()
                .filter(|o| !o.trim().is_empty())
                .map(str::to_string);
        }
        Some(report.join("\n\n"))
    }

    /// An update a subagent made, under its launch `parent`: what it says
    /// and thinks streams into its own entries, its tool calls are kept
    /// there. Returns a tool call it reported or changed (for the
    /// session's changes).
    pub fn child_update(&mut self, parent: &str, u: SessionUpdate) -> Option<ToolCall> {
        self.subagents.insert(parent.to_string());
        let list = self.children.entry(parent.to_string()).or_default();
        // Thinking ends when anything else comes, as in the log.
        let close = |list: &mut Vec<Entry>| {
            if let Some(Entry::Thought { done, .. }) = list.last_mut()
                && done.is_none()
            {
                *done = Some(now_ms());
            }
        };
        let mut changed = None;
        match u {
            SessionUpdate::AgentChunk(t) => match list.last_mut() {
                Some(Entry::Agent { text }) => text.push_str(&t),
                _ => {
                    close(list);
                    list.push(Entry::Agent { text: t });
                }
            },
            SessionUpdate::ThoughtChunk(t) => match list.last_mut() {
                Some(Entry::Thought {
                    text, done: None, ..
                }) => text.push_str(&t),
                _ => {
                    close(list);
                    list.push(Entry::Thought {
                        text: t,
                        at: now_ms(),
                        done: None,
                    });
                }
            },
            SessionUpdate::ToolCall(call) => {
                close(list);
                let done = (call.status == "completed" || call.status == "failed").then(now_ms);
                changed = Some(call.clone());
                list.push(Entry::Tool {
                    call,
                    at: now_ms(),
                    done,
                });
            }
            SessionUpdate::ToolCallUpdate(p) => {
                self.dirty = true;
                return self.apply_patch(&p);
            }
            // Its plan, modes and the rest are the session's.
            _ => {}
        }
        self.dirty = true;
        changed
    }

    /// The subagents in this log, each followed by any it launched
    /// (Agent Sessions lists them under their session).
    pub fn subagent_rows(&self) -> Vec<SubRow> {
        let mut out = Vec::new();
        self.collect_subagents(&self.entries, 1, &mut out);
        out
    }

    fn collect_subagents(&self, list: &[Entry], depth: u16, out: &mut Vec<SubRow>) {
        for e in list {
            let Entry::Tool { call, .. } = e else {
                continue;
            };
            if !self.subagents.contains(&call.id) {
                continue;
            }
            let (kind, asked) = subagent_of(call);
            out.push(SubRow {
                launch: call.id.clone(),
                depth,
                title: format!("{kind}: {asked}"),
                running: self.sub_running(call),
                failed: call.status == "failed",
            });
            if let Some(work) = self.children.get(&call.id) {
                self.collect_subagents(work, depth + 1, out);
            }
        }
    }

    /// The launch of subagent `launch`, wherever it is (a nested one's is
    /// in its parent's work): the call and when it started and ended.
    fn find_launch(&self, launch: &str) -> Option<(&ToolCall, u64, Option<u64>)> {
        std::iter::once(&self.entries)
            .chain(self.children.values())
            .flatten()
            .find_map(|e| match e {
                Entry::Tool { call, at, done } if call.id == launch => Some((call, *at, *done)),
                _ => None,
            })
    }

    /// Subagent `launch`'s own transcript, into `into` (its tab's log):
    /// what it was asked, its work, then its report once it's done; the
    /// subagents it launched with their work. `None` if there's no such
    /// subagent; else its kind and what it was asked, and whether it's
    /// still running.
    pub fn subagent_log(&self, launch: &str, into: &mut Log) -> Option<(String, String, bool)> {
        if !self.subagents.contains(launch) {
            return None;
        }
        let (call, at, done) = self.find_launch(launch)?;
        let (kind, asked) = subagent_of(call);
        let running = self.sub_running(call);
        let done = self.sub_done(call, done);
        let prompt = call
            .raw_input
            .as_ref()
            .and_then(|v| v["prompt"].as_str())
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map_or_else(|| asked.clone(), str::to_string);
        let mut entries = vec![Entry::User {
            text: prompt,
            at,
            done: if running { None } else { done.or(Some(at)) },
            resumed: false,
        }];
        entries.extend(self.children.get(launch).into_iter().flatten().cloned());
        if !running && let Some(text) = self.sub_report(call) {
            entries.push(Entry::Agent { text });
        }
        // Its own subagents, with their work.
        let mut nested = HashSet::new();
        let mut children = std::collections::HashMap::new();
        let mut todo: Vec<&str> = vec![launch];
        while let Some(id) = todo.pop() {
            for e in self.children.get(id).into_iter().flatten() {
                if let Entry::Tool { call, .. } = e
                    && self.subagents.contains(&call.id)
                    && nested.insert(call.id.clone())
                {
                    if let Some(w) = self.children.get(&call.id) {
                        children.insert(call.id.clone(), w.clone());
                    }
                    todo.push(&call.id);
                }
            }
        }
        into.entries = entries;
        into.subagents = nested;
        into.children = children;
        into.background = self.background.clone();
        into.reports = self.reports.clone();
        into.dirty = true;
        Some((kind, asked, running))
    }

    /// A tool call's change, wherever it is: in the log, or in a
    /// subagent's work. Returns the call as it is now.
    pub fn apply_patch(&mut self, p: &oxide_acp::ToolCallPatch) -> Option<ToolCall> {
        let mut lists: Vec<&mut Vec<Entry>> = vec![&mut self.entries];
        lists.extend(self.children.values_mut());
        for list in lists {
            for e in list.iter_mut().rev() {
                if let Entry::Tool { call, done, .. } = e
                    && call.id == p.id
                {
                    call.apply(p);
                    if done.is_none() && (call.status == "completed" || call.status == "failed") {
                        *done = Some(now_ms());
                    }
                    self.dirty = true;
                    return Some(call.clone());
                }
            }
        }
        None
    }

    /// A compaction's progress: its line updated, else a new one.
    pub fn compaction(&mut self, id: &str, status: &str, error: Option<String>) {
        let found = self.entries.iter_mut().rev().find_map(|e| match e {
            Entry::Compaction {
                id: i,
                status,
                error,
            } if i == id => Some((status, error)),
            _ => None,
        });
        match found {
            Some((s, e)) => {
                *s = status.to_string();
                if error.is_some() {
                    *e = error;
                }
                self.dirty = true;
            }
            None => self.push(Entry::Compaction {
                id: id.to_string(),
                status: status.to_string(),
                error,
            }),
        }
    }

    /// Whether a message of yours that comes now is a compaction's summary
    /// (agents send it as one; D-305): a compaction is the latest of
    /// those and your messages.
    pub fn after_compaction(&self) -> bool {
        matches!(
            self.entries
                .iter()
                .rev()
                .find(|e| matches!(e, Entry::User { .. } | Entry::Compaction { .. })),
            Some(Entry::Compaction { .. })
        )
    }

    /// Pictures and videos the agent showed (D-1797660549): added to what
    /// it showed last if nothing came between, else shown on their own.
    pub fn show_media(&mut self, paths: Vec<PathBuf>) {
        if let Some(Entry::Media { paths: shown }) = self.entries.last_mut() {
            for p in paths {
                if !shown.contains(&p) {
                    shown.push(p);
                }
            }
            self.dirty = true;
        } else if !paths.is_empty() {
            self.push(Entry::Media { paths });
        }
    }

    /// A reply's or thought's text streamed on: added to the last one if
    /// it's of that kind, else a new one.
    pub fn stream(&mut self, agent: bool, chunk: &str) {
        let new_message = std::mem::take(&mut self.new_message);
        match self.entries.last_mut() {
            Some(Entry::Agent { text, .. }) if agent && !new_message => text.push_str(chunk),
            Some(Entry::Thought {
                text, done: None, ..
            }) if !agent => text.push_str(chunk),
            _ => {
                let at = now_ms();
                self.push(if agent {
                    Entry::Agent {
                        text: chunk.to_string(),
                    }
                } else {
                    Entry::Thought {
                        text: chunk.to_string(),
                        at,
                        done: None,
                    }
                });
            }
        }
        self.dirty = true;
    }

    /// The agent's next update is part of message `id` (ACP's
    /// `messageId`), if it says: text of another message than the last
    /// one's starts a reply of its own, though nothing shown came between
    /// (a subagent's work went under its launch; D-1091).
    pub fn message(&mut self, id: Option<&str>) {
        let Some(id) = id else { return };
        if self.message.as_deref() != Some(id) {
            self.new_message |= self.message.is_some();
            self.message = Some(id.to_string());
        }
    }

    /// The turn running ends now.
    pub fn end_turn(&mut self) {
        let t = now_ms();
        if let Some(Entry::User { done, .. }) = self
            .entries
            .iter_mut()
            .rev()
            .find(|e| matches!(e, Entry::User { .. }))
            && done.is_none()
        {
            *done = Some(t);
        }
        // (A replayed message is done already, its time unknown.)
        if let Some(Entry::Thought { done, .. }) = self.entries.last_mut()
            && done.is_none()
        {
            *done = Some(t);
        }
        // Background subagents that didn't hand back have stopped (D-1091).
        self.settle_background();
        self.dirty = true;
    }

    /// Time spent on turns, the running one up to now (OpenIDEA's work
    /// time).
    pub fn work_ms(&self) -> u64 {
        let now = now_ms();
        self.entries
            .iter()
            .map(|e| match e {
                Entry::User { at, done, .. } => done.unwrap_or(now).saturating_sub(*at),
                _ => 0,
            })
            .sum()
    }

    /// The rows to show, each with what it's built from.
    fn specs(&mut self, busy: bool, root: &Path) -> Vec<Spec> {
        if self.limit == 0 {
            self.limit = PAGE;
        }
        let rows = with_changes(
            &self.entries,
            &self.children,
            rows(&self.entries, busy),
            busy,
        );
        let mut rows = with_actors(&self.entries, rows);
        // Long histories: the last `limit` rows, a line for the rest.
        self.hidden = rows.len().saturating_sub(self.limit);
        rows.drain(..self.hidden);
        let earlier = self.hidden;
        let mut specs = self.row_specs(rows, busy, root);
        if earlier > 0 {
            specs.insert(
                0,
                Spec {
                    key: "earlier".into(),
                    sig: hash(&earlier),
                    text: 0,
                    row: Row::Earlier(earlier),
                },
            );
        }
        specs
    }

    fn row_specs(&self, rows: Vec<Row>, busy: bool, root: &Path) -> Vec<Spec> {
        let e = &self.entries;
        // The final replies of finished turns, signed.
        let mut footers: Vec<(usize, String)> = Vec::new();
        let users: Vec<usize> = (0..e.len())
            .filter(|&i| matches!(e[i], Entry::User { .. }))
            .collect();
        for (k, &u) in users.iter().enumerate() {
            let end = users.get(k + 1).copied().unwrap_or(e.len());
            if let Entry::User {
                at,
                done: Some(done),
                ..
            } = e[u]
                && at > 0
                && let Some(reply) = (u + 1..end).rev().find(
                    |&i| matches!(&e[i], Entry::Agent { text, .. } if !text.trim().is_empty()),
                )
            {
                footers.push((reply, format!("{} · {}", clock(done), duration(done - at))));
            }
        }
        let last = e.len().saturating_sub(1);
        rows.into_iter()
            .map(|row| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                let mut text = 0;
                let key = match &row {
                    Row::Entry(i) => {
                        entry_sig(&e[*i], &mut h);
                        self.subagent_sig(&e[*i], &mut h);
                        if let Entry::Agent { text: t, .. } = &e[*i] {
                            text = hash(t);
                            (self.latest_reply() == Some(*i), self.can_fork).hash(&mut h);
                            footers
                                .iter()
                                .find(|f| f.0 == *i)
                                .map(|f| &f.1)
                                .hash(&mut h);
                        }
                        let key = format!("step:{i}");
                        self.open.contains(&key).hash(&mut h);
                        format!("e:{i}")
                    }
                    Row::Run(a, b) => {
                        for x in &e[*a..=*b] {
                            entry_sig(x, &mut h);
                            self.subagent_sig(x, &mut h);
                        }
                        let key = format!("run:{a}");
                        let working = busy && *b == last;
                        (self.open.contains(&key), working).hash(&mut h);
                        if self.open.contains(&key) {
                            for i in *a..=*b {
                                self.open.contains(&format!("step:{i}")).hash(&mut h);
                            }
                        }
                        current(&e[*a..=*b], root).hash(&mut h);
                        key
                    }
                    Row::Earlier(n) => {
                        n.hash(&mut h);
                        "earlier".to_string()
                    }
                    Row::Actor(u) => {
                        self.agent_name.hash(&mut h);
                        format!("actor:{u}")
                    }
                    Row::Changes(u, last) => {
                        let key = format!("changes:{u}");
                        let files = files_changed(&e[*u + 1..=*last], &self.children);
                        for (p, steps) in &files {
                            (p, steps).hash(&mut h);
                        }
                        self.open.contains(&key).hash(&mut h);
                        key
                    }
                    Row::Turn(u, a, b) => {
                        let key = format!("turn:{u}");
                        let open = self.open.contains(&key);
                        open.hash(&mut h);
                        for x in &e[*a..=*b] {
                            entry_sig(x, &mut h);
                            self.subagent_sig(x, &mut h);
                            if let Entry::Agent { text: t, .. } = x {
                                t.len().hash(&mut h);
                            }
                        }
                        if open {
                            for k in self.open.iter().filter(|k| !k.starts_with("turn:")) {
                                k.hash(&mut h);
                            }
                        }
                        key
                    }
                };
                Spec {
                    key,
                    sig: h.finish(),
                    text,
                    row,
                }
            })
            .collect()
    }

    /// Make the widgets in `doc` match the log: rows whose inputs changed
    /// are rebuilt in place, a streaming reply has its text replaced, and
    /// the working line follows while `busy`.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        doc: WidgetId,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) {
        if self.dirty {
            self.dirty = false;
            self.version += 1;
            // The working line goes while rows are matched (it's last).
            if let Some((w, _)) = self.working.take() {
                tree.remove(w);
            }
            let specs = self.specs(busy, root);
            let mut next: Vec<Shown> = Vec::with_capacity(specs.len());
            for (pos, spec) in specs.into_iter().enumerate() {
                if let Some(old) = self.shown.get(pos)
                    && old.key == spec.key
                    && old.sig == spec.sig
                {
                    if old.text != spec.text
                        && let Row::Entry(i) = spec.row
                        && let Entry::Agent { text, .. } = &self.entries[i]
                        && let Some(md) = first_doc(tree, old.widget)
                        && let Some(d) = tree.get_mut::<DocPopup>(md)
                    {
                        d.set_markdown(text, None);
                    }
                    next.push(Shown {
                        widget: old.widget,
                        text: spec.text,
                        key: spec.key,
                        sig: spec.sig,
                    });
                    continue;
                }
                let spec_key = spec.key.clone();
                let mut w = self.build(tree, doc, &spec.row, clicks, busy, root);
                // A row new at the end fades in as it rises into place
                // (OpenIDEA's `entryIn`, D-266); one rebuilt in place
                // doesn't.
                if pos >= self.shown.len() {
                    let fade = tree.add_child(doc, FadeIn::new(column_style(0.0)));
                    tree.detach(w);
                    tree.insert_at(fade, 0, w);
                    w = fade;
                }
                // Built at the end: into place, the old row out, what you'd
                // selected in it (and its focus) kept.
                if let Some(old) = self.shown.get(pos) {
                    tree.detach(w);
                    tree.insert_at(doc, pos, w);
                    // Only the same row (its key) rebuilt: another one
                    // in its place may show the same text.
                    if old.key == spec_key {
                        carry_selection(
                            tree,
                            old.widget,
                            w,
                            &self.origins.borrow(),
                            &mut self.selected_doc,
                        );
                    }
                    tree.remove(old.widget);
                }
                next.push(Shown {
                    widget: w,
                    text: spec.text,
                    key: spec.key,
                    sig: spec.sig,
                });
            }
            // Rows past the new end go.
            for old in self.shown.iter().skip(next.len()) {
                tree.remove(old.widget);
            }
            self.shown = next;
            self.origins.borrow_mut().retain(|w, _| tree.contains(*w));
        }
        self.one_selection(tree, doc);
        // The working line, last while the turn runs.
        let label = working_label(&self.entries);
        match (&self.working, busy) {
            (Some((_, l)), true) if *l == label => {}
            (Some((w, _)), _) => {
                tree.remove(*w);
                self.working = None;
            }
            _ => {}
        }
        if busy && self.working.is_none() {
            let since = self
                .entries
                .iter()
                .rev()
                .find_map(|e| match e {
                    Entry::User { at, .. } => Some(*at),
                    _ => None,
                })
                .unwrap_or_else(now_ms);
            let w = tree.add_child(doc, WorkingLine::new(label, since));
            self.working = Some((w, label));
        }
    }

    /// One selection in the log, as in a page: a message focused (clicked
    /// or selected in) clears the selection of the one before.
    fn one_selection(&mut self, tree: &mut WidgetTree, doc: WidgetId) {
        let Some(f) = tree.focused() else {
            return;
        };
        if Some(f) == self.selected_doc
            || tree.get_mut_quiet::<DocPopup>(f).is_none()
            || !std::iter::successors(Some(f), |&w| tree.parent(w)).any(|w| w == doc)
        {
            return;
        }
        if let Some(old) = self.selected_doc.replace(f)
            && let Some(d) = tree.get_mut_quiet::<DocPopup>(old)
            && d.set_selection(None)
        {
            let r = tree.frame(old);
            tree.invalidate(r);
        }
    }

    /// A row's widget, added at the end of `parent`.
    fn build(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        row: &Row,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        let e = &self.entries;
        let fold = |key: String| {
            let c = clicks.clone();
            move || c.borrow_mut().push(ChatClick::Fold(key.clone()))
        };
        match *row {
            Row::Earlier(n) => {
                let c = clicks.clone();
                let holder = tree.add_child(parent, Panel::new(row_style(0.0)));
                tree.add_child(
                    holder,
                    FlatButton::new(
                        Some(oxide_ui::icons::chevron_right().clone()),
                        vec![(
                            if n == 1 {
                                "Show 1 earlier row".into()
                            } else {
                                format!("Show {n} earlier rows")
                            },
                            MUTED.into(),
                        )],
                        move || c.borrow_mut().push(ChatClick::ShowEarlier),
                    ),
                );
                holder
            }
            Row::Entry(i) => self.build_entry(tree, parent, i, clicks, busy, root),
            Row::Actor(_) => actor_label(tree, parent, &self.agent_name, false),
            Row::Changes(u, last) => {
                let key = format!("changes:{u}");
                let open = self.open.contains(&key);
                let files = files_changed(&e[u + 1..=last], &self.children);
                turn_changes(tree, parent, files, open, fold(key), clicks, root)
            }
            Row::Run(a, b) => {
                let key = format!("run:{a}");
                let open = self.open.contains(&key);
                let w = work(&e[a..=b], &self.subagents);
                let working = busy && b + 1 == e.len();
                let now = if working {
                    current(&e[a..=b], root)
                } else {
                    None
                };
                let column = tree.add_child(parent, Panel::new(column_style(2.0)));
                tree.add_child(
                    column,
                    changes_line(FoldLine::new(Some(open), fold(key)), &w, false)
                        .part(now.as_deref().unwrap_or(""), SUBTLE, true)
                        .live(working),
                );
                if open {
                    let body = ruled_body(tree, column);
                    for i in a..=b {
                        self.build_entry(tree, body, i, clicks, busy, root);
                    }
                }
                column
            }
            Row::Turn(u, a, b) => {
                let key = format!("turn:{u}");
                let open = self.open.contains(&key);
                let w = work(&e[a..=b], &self.subagents);
                let took = match e[u] {
                    Entry::User {
                        at, done: Some(d), ..
                    } if at > 0 => duration(d - at),
                    _ => String::new(),
                };
                let column = tree.add_child(parent, Panel::new(column_style(2.0)));
                tree.add_child(
                    column,
                    changes_line(FoldLine::new(Some(open), fold(key)), &w, true).right(&took),
                );
                if open {
                    let body = ruled_body(tree, column);
                    // A body that's one run shows its steps (its summary
                    // would repeat the turn's).
                    let rows = match group(e, a..b + 1).as_slice() {
                        [Row::Run(x, y)] => (*x..=*y).map(Row::Entry).collect(),
                        rows => rows.to_vec(),
                    };
                    for r in rows {
                        self.build(tree, body, &r, clicks, busy, root);
                    }
                }
                column
            }
        }
    }

    fn build_entry(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        i: usize,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        let w = self.entry_widgets(tree, parent, i, clicks, busy, root);
        self.origins.borrow_mut().insert(w, format!("step:{i}"));
        w
    }

    fn entry_widgets(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        i: usize,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        let key = format!("step:{i}");
        let open = self.open.contains(&key);
        let c = clicks.clone();
        let k = key.clone();
        let toggle = move || c.borrow_mut().push(ChatClick::Fold(k.clone()));
        match &self.entries[i] {
            // A turn the agent began on its own (D-1114): a line saying so.
            Entry::User {
                text,
                resumed: true,
                ..
            } => note(tree, parent, text, false),
            Entry::User { text, .. } => {
                let row = user_bubble(tree, parent, text, self.asker.as_deref(), clicks);
                with_menu(tree, row, clicks, i)
            }
            Entry::Agent { text, .. } => {
                let column = tree.add_child(parent, Panel::new(column_style(4.0)));
                tree.add_child(column, linked(text, clicks));
                let footer = self.footer(i);
                // The latest answer keeps its actions in sight (OpenIDEA's
                // final reply); any message has them on right-click.
                if footer.is_some() || self.latest_reply() == Some(i) {
                    let row = tree.add_child(column, Panel::new(row_style(2.0)));
                    if let Some(f) = footer {
                        tree.add_child(
                            row,
                            Label::new(f).color(SUBTLE).size(12.0).with_style(Style {
                                margin: oxide_ui::kit::taffy::Rect {
                                    left: LengthPercentageAuto::length(0.0),
                                    right: LengthPercentageAuto::length(6.0),
                                    top: LengthPercentageAuto::length(0.0),
                                    bottom: LengthPercentageAuto::length(0.0),
                                },
                                ..Default::default()
                            }),
                        );
                    }
                    if self.latest_reply() == Some(i) {
                        let mut acts = vec![("Copy", MessageAct::Copy)];
                        if !self.read_only {
                            acts.push(("Quote Reply", MessageAct::Quote));
                        }
                        if self.can_fork {
                            acts.push(("Fork", MessageAct::Fork));
                        }
                        for (title, act) in acts {
                            let c = clicks.clone();
                            tree.add_child(
                                row,
                                FlatButton::new(
                                    None,
                                    vec![(title.into(), SUBTLE.into())],
                                    move || c.borrow_mut().push(ChatClick::Message(i, act)),
                                ),
                            );
                        }
                    }
                }
                with_menu(tree, column, clicks, i)
            }
            Entry::Thought { text, at, done } => {
                thought_row(tree, parent, text, *at, *done, open, toggle, busy, clicks)
            }
            Entry::Tool { call, at, done } => {
                self.tool_row(tree, parent, call, *at, *done, &key, clicks, busy, root)
            }
            Entry::Permission {
                answered,
                plan: true,
                ..
            } => match answered {
                None => note(tree, parent, "Waiting for you to review the plan", false),
                Some(a) => note(tree, parent, &format!("Plan: {a}"), false),
            },
            Entry::Permission {
                title,
                options,
                answered,
                ..
            } => match answered {
                None => permission_card(tree, parent, title, options, i, clicks),
                Some(a) => note(tree, parent, &format!("{a}: {title}"), false),
            },
            Entry::Question {
                title, answered, ..
            } => match answered {
                None => note(
                    tree,
                    parent,
                    &format!("Waiting for your answer: {title}"),
                    false,
                ),
                Some(a) => note(tree, parent, &format!("{a}: {title}"), false),
            },
            Entry::Plan(entries) => plan_card(tree, parent, entries),
            Entry::Note { text, error } => note(tree, parent, text, *error),
            Entry::Compaction { status, error, .. } => {
                compaction_line(tree, parent, status, error.as_deref())
            }
            Entry::Summary { text } => summary_card(tree, parent, text, i, clicks),
            Entry::Media { paths } => agent_media(tree, parent, paths, clicks),
        }
    }

    /// A tool call's row (`key` its fold's key): its kind, title, lines
    /// changed, exit code and time; open, what it gave. One that launched
    /// a subagent shows as one (D-368).
    #[allow(clippy::too_many_arguments)]
    fn tool_row(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        call: &ToolCall,
        at: u64,
        done: Option<u64>,
        key: &str,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        if self.subagents.contains(&call.id) {
            return self.subagent_row(tree, parent, call, at, done, clicks, busy, root);
        }
        let open = self.open.contains(key);
        let c = clicks.clone();
        let k = key.to_string();
        let toggle = move || c.borrow_mut().push(ChatClick::Fold(k.clone()));
        let running = call.status != "completed" && call.status != "failed";
        let (mut added, mut removed) = (0, 0);
        for c in &call.content {
            if let ToolContent::Diff { old, new, .. } = c {
                let (a, r) = diff_counts(old.as_deref().unwrap_or(""), new);
                added += a;
                removed += r;
            }
        }
        let has_body = call.output.as_ref().is_some_and(|o| !o.trim().is_empty())
            || call.content.iter().any(|c| match c {
                ToolContent::Text(t) => !t.trim().is_empty(),
                ToolContent::Diff { .. } => true,
                ToolContent::Terminal(_) => false,
            });
        let took = done
            .map(|d| d.saturating_sub(at))
            .filter(|&ms| ms >= 1000)
            .map(duration)
            .unwrap_or_default();
        let mut line = FoldLine::new(has_body.then_some(open), toggle);
        // A file's edit says so (Air's "Edited main.rs"), its folder after
        // it; open, it previews the change.
        line = if edits_files(call) {
            let (verb, name, dir) = edit_title(call, root);
            line.icon(oxide_ui::icons::doc_edit().clone())
                .part(&verb, MUTED, true)
                .part(&name, FG, true)
                .part(&dir, SUBTLE, false)
        } else {
            line.icon(kind_icon(&call.kind).clone())
                .part(&short_title(call, root), FG, true)
        };
        // What it changed, leaving out a nought (a new file's "−0").
        if added > 0 {
            line = line.part(&format!("+{added}"), ADDED, false);
        }
        if removed > 0 {
            line = line.part(&format!("\u{2212}{removed}"), REMOVED, false);
        }
        // A command's exit code (OpenIDEA's badge).
        if let Some(code) = call.exit_code {
            line = line.badge(&format!("exit {code}"), code == 0);
        }
        let column = tree.add_child(parent, Panel::new(column_style(2.0)));
        tree.add_child(
            column,
            line.right(&took)
                .status(step_status(call))
                .live(running && busy),
        );
        if open && has_body {
            let body = ruled_body(tree, column);
            tool_body(tree, body, call, clicks);
        }
        column
    }

    /// A subagent (D-368): its kind, what it was asked, a summary of its
    /// work so far and, while it runs, what it's doing; open, its work
    /// (each step as in the log, its messages) and then its report.
    #[allow(clippy::too_many_arguments)]
    fn subagent_row(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        call: &ToolCall,
        at: u64,
        done: Option<u64>,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        let key = format!("sub:{}", call.id);
        let open = self.open.contains(&key);
        let c = clicks.clone();
        let k = key.clone();
        let toggle = move || c.borrow_mut().push(ChatClick::Fold(k.clone()));
        let children: &[Entry] = self.children.get(&call.id).map_or(&[], Vec::as_slice);
        let running = self.sub_running(call);
        let live = running && busy;
        let (kind, asked) = subagent_of(call);
        let took = self
            .sub_done(call, done)
            .map(|d| d.saturating_sub(at))
            .filter(|&ms| ms >= 1000)
            .map(duration)
            .unwrap_or_default();
        let mut line = FoldLine::new(Some(open), toggle)
            .icon(oxide_ui::icons::tool_window_agents().clone())
            .part(&kind, FG, true)
            .part(&asked, MUTED, true);
        if !children.is_empty() {
            line = changes_line(line, &work(children, &self.subagents), true);
        }
        let now = if live { current(children, root) } else { None };
        let column = tree.add_child(parent, Panel::new(column_style(2.0)));
        tree.add_child(
            column,
            line.part(now.as_deref().unwrap_or(""), SUBTLE, true)
                .right(&took)
                .status(if running { None } else { step_status(call) })
                .live(live),
        );
        if open {
            let body = ruled_body(tree, column);
            for (k, e) in children.iter().enumerate() {
                self.child_row(tree, body, &call.id, k, e, clicks, busy, root);
            }
            // Its report, once it's done: what it handed back, else the
            // call's own (D-1091).
            if !running {
                if let Some(r) = self.reports.get(&call.id) {
                    let column = tree.add_child(body, Panel::new(column_style(4.0)));
                    tree.add_child(column, linked(r, clicks));
                    self.origins
                        .borrow_mut()
                        .insert(column, format!("report:{}", call.id));
                } else if !self.background.contains_key(&call.id) {
                    tool_body(tree, body, call, clicks);
                }
            }
        }
        column
    }

    /// One entry of a subagent's work (`k`th under the launch `launch`).
    #[allow(clippy::too_many_arguments)]
    fn child_row(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        launch: &str,
        k: usize,
        e: &Entry,
        clicks: &Rc<RefCell<Vec<ChatClick>>>,
        busy: bool,
        root: &Path,
    ) -> WidgetId {
        let key = format!("sub:{launch}:{k}");
        let open = self.open.contains(&key);
        let c = clicks.clone();
        let kk = key.clone();
        let toggle = move || c.borrow_mut().push(ChatClick::Fold(kk.clone()));
        let w = match e {
            Entry::Agent { text } => {
                let column = tree.add_child(parent, Panel::new(column_style(4.0)));
                tree.add_child(column, linked(text, clicks));
                column
            }
            Entry::Thought { text, at, done } => {
                thought_row(tree, parent, text, *at, *done, open, toggle, busy, clicks)
            }
            Entry::Tool { call, at, done } => {
                self.tool_row(tree, parent, call, *at, *done, &key, clicks, busy, root)
            }
            _ => tree.add_child(parent, Panel::new(column_style(0.0))),
        };
        self.origins.borrow_mut().insert(w, key);
        w
    }

    /// What a row's widgets depend on besides its entries: the work of
    /// any subagents among them and which of its folds are open (D-368).
    fn subagent_sig(&self, e: &Entry, h: &mut std::collections::hash_map::DefaultHasher) {
        let Entry::Tool { call, .. } = e else { return };
        if !self.subagents.contains(&call.id) {
            return;
        }
        true.hash(h);
        self.background.get(&call.id).hash(h);
        self.reports.get(&call.id).hash(h);
        let prefix = format!("sub:{}", call.id);
        for k in self.open.iter().filter(|k| k.starts_with(&prefix)) {
            k.hash(h);
        }
        for c in self.children.get(&call.id).into_iter().flatten() {
            entry_sig(c, h);
            if let Entry::Agent { text } = c {
                text.hash(h);
            }
            self.subagent_sig(c, h);
        }
    }

    /// The last non-empty reply, if it's the log's answer so far (no
    /// message of yours after it).
    fn latest_reply(&self) -> Option<usize> {
        let e = &self.entries;
        let i = (0..e.len())
            .rev()
            .find(|&i| matches!(&e[i], Entry::Agent { text, .. } if !text.trim().is_empty()))?;
        (!e[i..].iter().any(|x| matches!(x, Entry::User { .. }))).then_some(i)
    }

    /// The footer of a finished turn's final reply: "14:05 · 1m 12s".
    fn footer(&self, reply: usize) -> Option<String> {
        let e = &self.entries;
        let u = (0..reply)
            .rev()
            .find(|&i| matches!(e[i], Entry::User { .. }))?;
        let end = (reply + 1..e.len())
            .find(|&i| matches!(e[i], Entry::User { .. }))
            .unwrap_or(e.len());
        let last = (u + 1..end)
            .rev()
            .find(|&i| matches!(&e[i], Entry::Agent { text, .. } if !text.trim().is_empty()))?;
        match e[u] {
            Entry::User {
                at, done: Some(d), ..
            } if last == reply && at > 0 => Some(format!("{} · {}", clock(d), duration(d - at))),
            _ => None,
        }
    }
}

/// What a message's actions do (D-265).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MessageAct {
    /// Its Markdown to the clipboard.
    Copy,
    /// Quoted into the prompt.
    Quote,
    /// Into the prompt to change and send again (yours).
    Edit,
    /// Sent again as it is (yours).
    RunAgain,
    /// The session copied into a new one (`session/fork`).
    Fork,
}

/// `row` with a right-click menu for entry `i` (its actions).
fn with_menu(
    tree: &mut WidgetTree,
    row: WidgetId,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
    i: usize,
) -> WidgetId {
    let c = clicks.clone();
    let parent = tree.parent(row).expect("a row has a parent");
    let holder = tree.add_child(
        parent,
        MenuHolder {
            on_menu: Box::new(move |at| c.borrow_mut().push(ChatClick::MessageMenu(i, at))),
        },
    );
    tree.detach(row);
    tree.insert_at(holder, 0, row);
    holder
}

/// A message's holder: a right-click anywhere in it asks for its menu.
struct MenuHolder {
    on_menu: Box<dyn FnMut((f32, f32))>,
}

impl Widget for MenuHolder {
    fn style(&self) -> Style {
        column_style(0.0)
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Right,
                ..
            } => {
                (self.on_menu)(*pos);
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Article);
    }

    oxide_ui::impl_as_any!();
}

/// A streaming thought's last lines, fading upwards (OpenIDEA's: four
/// rows at most, a mask to transparent at the top).
struct ThoughtTail {
    lines: Vec<String>,
}

const TAIL_LINES: usize = 4;
const TAIL_LINE_H: f32 = 17.0;

impl ThoughtTail {
    fn new(text: &str) -> Self {
        let lines: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        let skip = lines.len().saturating_sub(TAIL_LINES);
        Self {
            lines: lines[skip..].to_vec(),
        }
    }
}

impl Widget for ThoughtTail {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.lines.len() as f32 * TAIL_LINE_H),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_ui::kit::widgets::ui_style(12.0);
        let n = self.lines.len();
        cx.scene.push_clip(b);
        for (k, line) in self.lines.iter().enumerate() {
            // The newest line whole, older ones fainter.
            let alpha = 1.0 - (n - 1 - k) as f32 * 0.28;
            let color = MUTED.with_alpha(alpha.max(0.12));
            let shaped = cx.text.shape_line(line, &[], color, &style, s);
            let y = b.y + k as f32 * TAIL_LINE_H + (TAIL_LINE_H - shaped.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &shaped, (b.x, (y * s).round() / s));
        }
        cx.scene.pop_clip();
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(self.lines.join("\n"));
    }

    oxide_ui::impl_as_any!();
}

/// A message's Markdown, shown in place; its links open (D-1161).
fn linked(markdown: &str, clicks: &Rc<RefCell<Vec<ChatClick>>>) -> DocPopup {
    let c = clicks.clone();
    DocPopup::embedded(markdown, None)
        .on_link(move |url| c.borrow_mut().push(ChatClick::OpenLink(url.to_string())))
}

/// The Markdown views in a row, in order.
pub(super) fn docs_in(tree: &mut WidgetTree, row: WidgetId, out: &mut Vec<WidgetId>) {
    if tree.get_mut_quiet::<DocPopup>(row).is_some() {
        out.push(row);
    }
    for c in tree.children(row).to_vec() {
        docs_in(tree, c, out);
    }
}

/// A row rebuilt (a reply no longer the latest loses its actions; a turn
/// ends; a step in it opens): each of its Markdown views keeps what was
/// selected in it, and focus if it had it, so ⌘C still copies it, and
/// which of its long code blocks were unfolded. Views
/// pair by the entry they show (`origins`) and their place among its
/// views, then only if they show the same text: a step opened before
/// another with the same output doesn't take its selection.
fn carry_selection(
    tree: &mut WidgetTree,
    old: WidgetId,
    new: WidgetId,
    origins: &std::collections::HashMap<WidgetId, String>,
    selected_doc: &mut Option<WidgetId>,
) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    docs_in(tree, old, &mut before);
    if before.is_empty() {
        return;
    }
    docs_in(tree, new, &mut after);
    let after = identities(tree, &after, origins);
    let focused = tree.focused();
    for (id, b) in identities(tree, &before, origins) {
        let Some(&(_, a)) = after.iter().find(|(i, _)| *i == id) else {
            continue;
        };
        let Some(from) = tree.get_mut_quiet::<DocPopup>(b) else {
            continue;
        };
        let (markdown, selection, unfolded) = (
            from.markdown().to_string(),
            from.selection(),
            from.unfolded().clone(),
        );
        let Some(to) = tree.get_mut_quiet::<DocPopup>(a) else {
            continue;
        };
        if to.markdown() != markdown {
            continue;
        }
        // Long code you'd unfolded stays so (a selection in it in sight);
        // the log is laid out again after a rebuild.
        to.set_unfolded(unfolded);
        to.set_selection(selection);
        if *selected_doc == Some(b) {
            *selected_doc = Some(a);
        }
        // Not scrolled to: it isn't laid out yet, and stands where the
        // old one was.
        if focused == Some(b) {
            tree.set_focus_in_place(Some(a));
        }
    }
}

/// Each view in `docs` (a row's, in order) by what it shows: the entry
/// it's part of (its nearest tagged ancestor in `origins`, none for a
/// row's own) and its place among that entry's views.
fn identities(
    tree: &WidgetTree,
    docs: &[WidgetId],
    origins: &std::collections::HashMap<WidgetId, String>,
) -> Vec<((Option<String>, usize), WidgetId)> {
    let mut seen: std::collections::HashMap<Option<String>, usize> = Default::default();
    docs.iter()
        .map(|&d| {
            let mut w = Some(d);
            let origin = loop {
                match w {
                    None => break None,
                    Some(x) => match origins.get(&x) {
                        Some(o) => break Some(o.clone()),
                        None => w = tree.parent(x),
                    },
                }
            };
            let n = seen.entry(origin.clone()).or_default();
            *n += 1;
            ((origin, *n - 1), d)
        })
        .collect()
}

/// The first Markdown view in a row (a reply's, inside its menu holder
/// and its fade).
fn first_doc(tree: &mut WidgetTree, row: WidgetId) -> Option<WidgetId> {
    if tree.get_mut_quiet::<DocPopup>(row).is_some() {
        return Some(row);
    }
    let children = tree.children(row).to_vec();
    children.into_iter().find_map(|c| first_doc(tree, c))
}

fn column_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// A thought's row: its first line (or "Thinking" while it streams),
/// folded; open, all of it.
#[allow(clippy::too_many_arguments)]
fn thought_row(
    tree: &mut WidgetTree,
    parent: WidgetId,
    text: &str,
    at: u64,
    done: Option<u64>,
    open: bool,
    toggle: impl FnMut() + 'static,
    busy: bool,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let live = done.is_none() && busy;
    let first = text
        .lines()
        .map(|l| l.trim().trim_matches(['*', '_', '#']))
        .find(|l| !l.is_empty())
        .unwrap_or("Thinking");
    let label = if live { "Thinking" } else { first };
    let took = done.map(|d| d.saturating_sub(at)).filter(|&ms| ms >= 1000);
    let column = tree.add_child(parent, Panel::new(column_style(2.0)));
    tree.add_child(
        column,
        FoldLine::new(Some(open), toggle)
            .part(label, MUTED, true)
            .right(&took.map(duration).unwrap_or_default())
            .live(live),
    );
    if open {
        let body = ruled_body(tree, column);
        tree.add_child(body, linked(&format!("*{}*", text.trim()), clicks));
    } else if live {
        // Streaming: its last lines, fading upwards.
        let body = ruled_body(tree, column);
        tree.add_child(body, ThoughtTail::new(text));
    }
    column
}

/// A subagent's kind ("Explore", else "Agent") and what it was asked
/// (its description, else the call's title), from the launch's input.
pub(super) fn subagent_of(call: &ToolCall) -> (String, String) {
    let input = call.raw_input.as_ref();
    let field = |k: &str| {
        input
            .and_then(|v| v[k].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let kind = field("subagent_type")
        .map(|k| {
            let mut c = k.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or(k)
        })
        .unwrap_or_else(|| "Agent".into());
    (
        kind,
        field("description").unwrap_or_else(|| call.title.clone()),
    )
}

/// A summary line: the work's counts, then its lines added and removed.
fn changes_line(line: FoldLine, w: &Work, messages: bool) -> FoldLine {
    let mut line = line.part(&summary(w, messages), MUTED, true);
    if w.added + w.removed > 0 {
        line = line.part(&format!("+{}", w.added), ADDED, false).part(
            &format!("\u{2212}{}", w.removed),
            REMOVED,
            false,
        );
    }
    line
}

/// The session summed up (D-1077): "Summary" over the agent's words,
/// with Copy.
fn summary_card(
    tree: &mut WidgetTree,
    parent: WidgetId,
    text: &str,
    entry: usize,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let card = card(tree, parent, theme::BORDER);
    let head = tree.add_child(card, Panel::new(row_style(6.0)));
    tree.add_child(
        head,
        IconView(oxide_ui::icons::tool_window_agents().clone()),
    );
    tree.add_child(
        head,
        Label::new("Summary".to_string())
            .color(FG)
            .size(12.0)
            .bold(),
    );
    tree.add_child(head, Panel::new(spacer()));
    let c = clicks.clone();
    tree.add_child(
        head,
        FlatButton::new(
            None,
            vec![("Copy".into(), theme::UI_TEXT.into())],
            move || {
                c.borrow_mut()
                    .push(ChatClick::Message(entry, MessageAct::Copy))
            },
        ),
    );
    tree.add_child(card, linked(text, clicks));
    card
}

/// Files listed in a turn's changes before "Show N more" (Air's).
const TURN_FILES: usize = 5;

/// A finished turn's changes (Air's summary after each turn): "3 files
/// changed +12 −4" with Review and Undo, then each file (a click reviews
/// its edits in the turn), the first few unless `open`.
fn turn_changes(
    tree: &mut WidgetTree,
    parent: WidgetId,
    files: Vec<(PathBuf, Vec<Step>)>,
    open: bool,
    more: impl FnMut() + 'static,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
    root: &Path,
) -> WidgetId {
    let (added, removed) = files
        .iter()
        .map(|(_, s)| steps_counts(s))
        .fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    let card = card(tree, parent, theme::BORDER);
    let head = tree.add_child(card, Panel::new(row_style(6.0)));
    let n = files.len();
    tree.add_child(
        head,
        Label::new(if n == 1 {
            "1 file changed".to_string()
        } else {
            format!("{n} files changed")
        })
        .color(FG)
        .size(12.0),
    );
    tree.add_child(
        head,
        Label::new(format!("+{added}")).color(ADDED).size(12.0),
    );
    tree.add_child(
        head,
        Label::new(format!("\u{2212}{removed}"))
            .color(REMOVED)
            .size(12.0),
    );
    tree.add_child(head, Panel::new(spacer()));
    let (r, u) = (clicks.clone(), clicks.clone());
    let (fr, fu) = (files.clone(), files.clone());
    tree.add_child(
        head,
        FlatButton::new(
            None,
            vec![("Review".into(), theme::UI_TEXT.into())],
            move || r.borrow_mut().push(ChatClick::ReviewFiles(fr.clone())),
        )
        .tip("Show the turn's changes as diffs"),
    );
    tree.add_child(
        head,
        FlatButton::new(
            None,
            vec![("Undo".into(), theme::UI_TEXT.into())],
            move || u.borrow_mut().push(ChatClick::UndoFiles(fu.clone())),
        )
        .tip("Put back what the turn changed (Local History keeps it)"),
    );
    let shown = if open { n } else { n.min(TURN_FILES) };
    for (path, steps) in files.into_iter().take(shown) {
        let (a, r) = steps_counts(&steps);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        let dir = path
            .parent()
            .map(|d| d.strip_prefix(root).unwrap_or(d).display().to_string())
            .unwrap_or_default();
        let made = steps.first().is_some_and(|s| s.0.is_none());
        let mut runs: Vec<(String, oxide_ui::theme::Paint)> = vec![(name, FG.into())];
        if made {
            runs.push(("new".into(), ADDED.into()));
        }
        if !dir.is_empty() {
            runs.push((dir, SUBTLE.into()));
        }
        if a > 0 {
            runs.push((format!("+{a}"), ADDED.into()));
        }
        if r > 0 {
            runs.push((format!("\u{2212}{r}"), REMOVED.into()));
        }
        let c = clicks.clone();
        let one = vec![(path.clone(), steps)];
        let row = tree.add_child(card, Panel::new(row_style(0.0)));
        tree.add_child(
            row,
            FlatButton::new(Some(oxide_ui::icons::doc_edit().clone()), runs, move || {
                c.borrow_mut().push(ChatClick::ReviewFiles(one.clone()))
            })
            .tip(&path.display().to_string()),
        );
    }
    if n > TURN_FILES {
        let row = tree.add_child(card, Panel::new(row_style(0.0)));
        let label = if open {
            "Show fewer".to_string()
        } else {
            format!("Show {} more", n - TURN_FILES)
        };
        tree.add_child(
            row,
            FlatButton::new(None, vec![(label, MUTED.into())], more),
        );
    }
    card
}

/// An opened fold's body: indented, a rule down its left.
fn ruled_body(tree: &mut WidgetTree, parent: WidgetId) -> WidgetId {
    let row = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: AlignItems::STRETCH,
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(10.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(4.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(11.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        row,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        })
        .background(RULE),
    );
    tree.add_child(
        row,
        Panel::new(Style {
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            // The rest of the row (not 100 %: the rule and gap beside it).
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::auto(),
            },
            ..column_style(2.0)
        }),
    )
}

/// The rows with the agent's name after each message of yours that the
/// agent has answered (anything of its after it, before your next).
fn with_actors(entries: &[Entry], rows: Vec<Row>) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len() + rows.len() / 2);
    for row in rows {
        let user = match row {
            Row::Entry(u) if matches!(entries[u], Entry::User { .. }) => Some(u),
            _ => None,
        };
        out.push(row);
        if let Some(u) = user
            && entries
                .get(u + 1)
                .is_some_and(|e| !matches!(e, Entry::User { .. }))
        {
            out.push(Row::Actor(u));
        }
    }
    out
}

/// Who wrote what follows: bold, at the right for you, else the left.
fn actor_label(tree: &mut WidgetTree, parent: WidgetId, name: &str, right: bool) -> WidgetId {
    let row = tree.add_child(
        parent,
        Panel::new(Style {
            justify_content: if right {
                oxide_ui::kit::taffy::JustifyContent::FLEX_END
            } else {
                oxide_ui::kit::taffy::JustifyContent::FLEX_START
            },
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..row_style(0.0)
        }),
    );
    tree.add_child(row, Label::new(name.to_string()).color(FG).bold());
    row
}

/// What the agent showed you (D-1797660549): its pictures and videos as
/// thumbnails at the left, as wide as they are up to 80 % of the log's.
fn agent_media(
    tree: &mut WidgetTree,
    parent: WidgetId,
    paths: &[PathBuf],
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let holder = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            max_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::percent(0.8),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }),
    );
    let c = clicks.clone();
    let strip = super::media::MediaStrip::add(tree, holder, paths.to_vec(), move |path| {
        c.borrow_mut().push(ChatClick::OpenMedia(path))
    });
    super::media::MediaStrip::at_left(tree, strip);
    holder
}

/// Your message: "You" (or who it's `from`), what's attached to it, then a
/// bubble at the right, as wide as its text up to 80 % of the log's
/// (D-277). With nothing typed there's no bubble.
fn user_bubble(
    tree: &mut WidgetTree,
    parent: WidgetId,
    text: &str,
    from: Option<&str>,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let super::media::Message { text, media, files } = super::media::message(text);
    let bare = media.is_empty() && files.is_empty();
    // Attachments as far apart as thumbnails are.
    let gap = if bare { 4.0 } else { 6.0 };
    let column = tree.add_child(parent, Panel::new(column_style(gap)));
    actor_label(tree, column, from.unwrap_or("You"), true);
    let at_right = || Style {
        flex_direction: FlexDirection::Row,
        flex_shrink: 0.0,
        justify_content: oxide_ui::kit::taffy::JustifyContent::FLEX_END,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    };
    let at_most = oxide_ui::kit::taffy::Size {
        width: LengthPercentageAuto::percent(0.8),
        height: LengthPercentageAuto::auto(),
    };
    // Its pictures and videos as thumbnails (D-1137).
    if !media.is_empty() {
        let row = tree.add_child(column, Panel::new(at_right()));
        let holder = tree.add_child(
            row,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 1.0,
                max_size: at_most,
                ..Default::default()
            }),
        );
        let c = clicks.clone();
        super::media::MediaStrip::add(tree, holder, media, move |path| {
            c.borrow_mut().push(ChatClick::OpenMedia(path))
        });
    }
    // Its other attachments by name, as the composer's chips.
    if !files.is_empty() {
        let row = tree.add_child(column, Panel::new(at_right()));
        let chips = tree.add_child(
            row,
            Panel::new(Style {
                flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
                flex_shrink: 1.0,
                justify_content: oxide_ui::kit::taffy::JustifyContent::FLEX_END,
                max_size: at_most,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(6.0),
                    height: LengthPercentage::length(4.0),
                },
                ..Default::default()
            }),
        );
        for name in files {
            let chip = tree.add_child(
                chips,
                Panel::new(Style {
                    padding: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentage::length(6.0),
                        right: LengthPercentage::length(8.0),
                        top: LengthPercentage::length(3.0),
                        bottom: LengthPercentage::length(3.0),
                    },
                    ..row_style(4.0)
                })
                .background(oxide_ui::theme::FILL)
                .rounded(6.0),
            );
            tree.add_child(chip, IconView(oxide_ui::icons::attach().clone()));
            tree.add_child(chip, Label::new(name).color(theme::UI_TEXT));
        }
    }
    if text.is_empty() && !bare {
        return column;
    }
    let row = tree.add_child(column, Panel::new(at_right()));
    let bubble = tree.add_child(
        row,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 1.0,
            max_size: at_most,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(10.0),
                right: LengthPercentage::length(10.0),
                top: LengthPercentage::length(6.0),
                bottom: LengthPercentage::length(6.0),
            },
            ..Default::default()
        })
        .background(HOVER)
        .rounded(6.0),
    );
    tree.add_child(bubble, linked(&text, clicks).fit());
    column
}

/// An opened step: its diffs (compact, with Review and Undo once done) and
/// its output (a few lines, as code).
fn tool_body(
    tree: &mut WidgetTree,
    body: WidgetId,
    call: &ToolCall,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) {
    // A command: `$ command`, then its output (OpenIDEA's terminal block).
    if let Some(out) = &call.output {
        let command = call
            .raw_input
            .as_ref()
            .and_then(|r| r["command"].as_str())
            .unwrap_or("");
        let text = if command.is_empty() {
            out.clone()
        } else {
            format!("$ {command}\n{out}")
        };
        if !text.trim().is_empty() {
            tree.add_child(body, linked(&output_markdown(&text), clicks));
        }
    }
    for content in &call.content {
        match content {
            ToolContent::Diff { path, old, new } => {
                tree.add_child(body, DiffView::new(path, old.as_deref().unwrap_or(""), new));
                if call.status != "completed" {
                    continue;
                }
                let row = tree.add_child(body, Panel::new(row_style(6.0)));
                let (r, u) = (clicks.clone(), clicks.clone());
                let step: Step = (old.clone(), new.clone());
                let (pr, pu, sr, su) = (path.clone(), path.clone(), step.clone(), step);
                tree.add_child(
                    row,
                    FlatButton::new(
                        None,
                        vec![("Review".into(), theme::UI_TEXT.into())],
                        move || {
                            r.borrow_mut()
                                .push(ChatClick::Review(pr.clone(), sr.clone()))
                        },
                    ),
                );
                tree.add_child(
                    row,
                    FlatButton::new(
                        None,
                        vec![("Undo".into(), theme::UI_TEXT.into())],
                        move || u.borrow_mut().push(ChatClick::Undo(pu.clone(), su.clone())),
                    ),
                );
            }
            ToolContent::Text(t) if !t.trim().is_empty() => {
                tree.add_child(body, linked(&output_markdown(t), clicks));
            }
            _ => {}
        }
    }
}

/// A tool's output as Markdown: its first lines as code (as they come if
/// already fenced), tabs and "→" after line numbers as spaces.
pub(super) fn output_markdown(t: &str) -> String {
    let t = t.replace(['\t', '\u{2192}'], "  ");
    let lines: Vec<&str> = t.lines().take(12).collect();
    let more = t.lines().count() > 12;
    let mut md = if t.trim_start().starts_with("```") {
        let mut m = lines.join("\n");
        if more {
            m.push_str("\n```");
        }
        m
    } else {
        format!("```\n{}\n```", lines.join("\n"))
    };
    if more {
        md.push_str("\n\n…");
    }
    md
}

/// A compaction's line (D-305): its words centred between two hairlines,
/// shimmering while it runs.
fn compaction_line(
    tree: &mut WidgetTree,
    parent: WidgetId,
    status: &str,
    error: Option<&str>,
) -> WidgetId {
    let row = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(10.0),
                height: LengthPercentage::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(0.0),
                right: LengthPercentage::length(0.0),
                top: LengthPercentage::length(4.0),
                bottom: LengthPercentage::length(4.0),
            },
            ..Default::default()
        }),
    );
    let rule = |tree: &mut WidgetTree| {
        let side = tree.add_child(
            row,
            Panel::new(Style {
                flex_grow: 1.0,
                flex_basis: Dimension::length(0.0),
                ..Default::default()
            }),
        );
        tree.add_child(side, oxide_ui::kit::widgets::Hairline(theme::BORDER.into()));
    };
    rule(tree);
    match status {
        "in_progress" => {
            tree.add_child(
                row,
                oxide_ui::kit::widgets::Shimmer::small("Compacting conversation"),
            );
        }
        _ => {
            let (text, color) = match status {
                "failed" => (
                    match error {
                        Some(e) => format!("Compaction failed: {e}"),
                        None => "Compaction failed".to_string(),
                    },
                    oxide_ui::theme::ERROR,
                ),
                "cancelled" => ("Compaction stopped".to_string(), theme::TEXT_MUTED),
                _ => ("Conversation was compacted".to_string(), theme::TEXT_MUTED),
            };
            tree.add_child(row, Label::new(text).color(color).size(12.0));
        }
    }
    rule(tree);
    row
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn tool(kind: &str, status: &str) -> Entry {
        Entry::Tool {
            call: ToolCall {
                id: "t".into(),
                title: format!("{kind} it"),
                kind: kind.into(),
                status: status.into(),
                content: Vec::new(),
                locations: Vec::new(),
                raw_input: None,
                output: None,
                exit_code: None,
            },
            at: 0,
            done: None,
        }
    }
    fn user() -> Entry {
        Entry::User {
            text: "do it".into(),
            at: 1_000,
            done: Some(73_000),
            resumed: false,
        }
    }
    fn agent(t: &str) -> Entry {
        Entry::Agent { text: t.into() }
    }
    fn thought() -> Entry {
        Entry::Thought {
            text: "hmm".into(),
            at: 0,
            done: Some(0),
        }
    }

    fn edit(id: &str, path: &str, old: Option<&str>, new: &str, status: &str) -> Entry {
        let Entry::Tool { mut call, at, done } = tool("edit", status) else {
            unreachable!()
        };
        call.id = id.into();
        call.content = vec![ToolContent::Diff {
            path: PathBuf::from(path),
            old: old.map(str::to_string),
            new: new.into(),
        }];
        Entry::Tool { call, at, done }
    }

    /// A file's edit is a line of its own, splitting the steps around it
    /// into runs; it says what it did to which file.
    #[test]
    fn edits_are_lines_of_their_own() {
        let e = vec![
            thought(),
            tool("read", "completed"),
            edit("e", "/p/src/main.rs", Some("a\n"), "b\n", "completed"),
            tool("read", "completed"),
            tool("execute", "completed"),
        ];
        assert_eq!(
            group(&e, 0..5),
            [Row::Run(0, 1), Row::Entry(2), Row::Run(3, 4)]
        );
        let Entry::Tool { call, .. } = &e[2] else {
            unreachable!()
        };
        let root = Path::new("/p");
        assert_eq!(
            edit_title(call, root),
            ("Edited".into(), "main.rs".into(), "src".into())
        );
        let Entry::Tool { call, .. } = edit("m", "/p/new.rs", None, "x", "in_progress") else {
            unreachable!()
        };
        assert_eq!(edit_title(&call, root).0, "Creating");
        let Entry::Tool { mut call, .. } = edit("m", "/p/new.rs", None, "x", "completed") else {
            unreachable!()
        };
        assert_eq!(edit_title(&call, root).0, "Created");
        call.content = vec![ToolContent::Diff {
            path: PathBuf::from("/p/old.rs"),
            old: Some("gone".into()),
            new: String::new(),
        }];
        assert_eq!(
            edit_title(&call, root),
            ("Deleted".into(), "old.rs".into(), "".into())
        );
    }

    /// A finished turn that changed files ends with its changes (each
    /// file once, its edits in order, a subagent's too); a running one,
    /// or one that changed nothing, doesn't.
    #[test]
    fn finished_turns_list_their_changes() {
        let mut e = vec![
            user(),
            edit("a", "/p/a.rs", Some("1"), "2", "completed"),
            tool("task", "completed"),
            edit("b", "/p/a.rs", Some("2"), "3", "completed"),
            // A repeat of the same update isn't a second edit; a failed
            // one changed nothing.
            edit("b", "/p/a.rs", Some("2"), "3", "completed"),
            edit("c", "/p/c.rs", Some("1"), "2", "failed"),
            agent("done"),
            user(),
            agent("nothing to change"),
        ];
        if let Entry::Tool { call, .. } = &mut e[2] {
            call.id = "sub".into();
        }
        let mut children = std::collections::HashMap::new();
        children.insert(
            "sub".to_string(),
            vec![edit("s", "/p/b.rs", None, "new\n", "completed")],
        );
        let files = files_changed(&e[1..7], &children);
        assert_eq!(
            files
                .iter()
                .map(|f| (f.0.to_str().unwrap(), f.1.len()))
                .collect::<Vec<_>>(),
            [("/p/a.rs", 2), ("/p/b.rs", 1)]
        );
        assert_eq!(steps_counts(&files[1].1), (1, 0));
        let rows = with_changes(&e, &children, rows(&e, false), false);
        let k = rows.iter().position(|r| *r == Row::Entry(7)).unwrap();
        assert_eq!(rows[k - 1], Row::Changes(0, 6), "before the next message");
        assert!(!rows[k..].iter().any(|r| matches!(r, Row::Changes(..))));
        // The last turn, still running, has none yet.
        let running = &e[..7];
        let rows = with_changes(running, &children, super::rows(running, true), true);
        assert!(!rows.iter().any(|r| matches!(r, Row::Changes(..))));
        let rows = with_changes(running, &children, super::rows(running, false), false);
        assert_eq!(rows.last(), Some(&Row::Changes(0, 6)));
    }

    /// Two or more steps in a row are one run; one alone stays a line.
    #[test]
    fn steps_in_a_row_are_one_run() {
        let e = vec![
            thought(),
            tool("read", "completed"),
            agent("a"),
            tool("execute", "completed"),
        ];
        assert_eq!(
            group(&e, 0..4),
            [Row::Run(0, 1), Row::Entry(2), Row::Entry(3)]
        );
    }

    /// A finished turn folds its work before the last reply; a running
    /// one, or one with a failure or an open question, doesn't.
    #[test]
    fn finished_turns_fold_their_work() {
        let e = vec![
            user(),
            tool("read", "completed"),
            agent("looking"),
            tool("edit", "completed"),
            agent("done"),
        ];
        assert_eq!(
            rows(&e, false),
            [Row::Entry(0), Row::Turn(0, 1, 3), Row::Entry(4)]
        );
        assert_eq!(
            rows(&e, true),
            [
                Row::Entry(0),
                Row::Entry(1),
                Row::Entry(2),
                Row::Entry(3),
                Row::Entry(4)
            ],
            "running"
        );
        let mut failed = e.clone();
        failed.insert(
            2,
            Entry::Note {
                text: "no".into(),
                error: true,
            },
        );
        assert!(
            !rows(&failed, false)
                .iter()
                .any(|r| matches!(r, Row::Turn(..)))
        );
        // A reply right after the message: nothing to fold.
        let quick = vec![user(), agent("hi")];
        assert_eq!(rows(&quick, false), [Row::Entry(0), Row::Entry(1)]);
    }

    /// The summary counts by kind, files edited once each with their
    /// lines, in OpenIDEA's order and words.
    #[test]
    fn work_is_summarised() {
        let mut edit = tool("edit", "completed");
        if let Entry::Tool { call, .. } = &mut edit {
            call.content = vec![
                ToolContent::Diff {
                    path: "/p/a.rs".into(),
                    old: Some("a\n".into()),
                    new: "a\nb\nc\n".into(),
                },
                ToolContent::Diff {
                    path: "/p/a.rs".into(),
                    old: Some("x\n".into()),
                    new: "y\n".into(),
                },
            ];
        }
        let e = vec![
            edit,
            tool("execute", "completed"),
            tool("execute", "completed"),
            tool("read", "completed"),
            tool("search", "completed"),
            agent("one"),
        ];
        let w = work(&e, &HashSet::new());
        assert_eq!((w.edited, w.added, w.removed), (1, 3, 1));
        assert_eq!(
            summary(&w, false),
            "Edited 1 file · Ran 2 commands · Read 1 file · Searched once"
        );
        assert!(summary(&w, true).ends_with("· 1 message"));
        assert_eq!(
            summary(&work(&[thought()], &HashSet::new()), false),
            "Reasoning"
        );
        // A subagent's launch is one (D-1091), whatever its kind.
        let launched = HashSet::from(["t".to_string()]);
        let w = work(&[tool("think", "completed"), agent("done")], &launched);
        assert_eq!(summary(&w, true), "1 subagent · 1 message");
        assert_eq!(duration(450), "450ms");
        assert_eq!(duration(12_000), "12s");
        assert_eq!(duration(185_000), "3m 05s");
        assert_eq!(duration(3_720_000), "1h 02m");
    }

    /// References from GitHub and GitLab links; websites from words, but
    /// from tool output only dashboards; noise left out.
    #[test]
    fn references_and_artifacts_are_found() {
        assert_eq!(
            urls("see https://github.com/a/b/pull/12, and (http://x.io/y)."),
            ["https://github.com/a/b/pull/12", "http://x.io/y"]
        );
        let r = |u: &str| match reference(u) {
            Some(Asset::Reference { kind, label, .. }) => Some((kind, label)),
            _ => None,
        };
        assert_eq!(
            r("https://github.com/a/b/issues/3"),
            Some(("Issue", "a/b#3".into()))
        );
        assert_eq!(
            r("https://github.com/a/b/commit/0123456789abc"),
            Some(("Commit", "a/b@0123456".into()))
        );
        assert_eq!(
            r("https://gitlab.com/g/sub/p/-/merge_requests/9"),
            Some(("Merge request", "g/sub/p!9".into()))
        );
        assert_eq!(r("https://github.com/a/b"), None);
        let mut fetched = tool("execute", "completed");
        if let Entry::Tool { call, .. } = &mut fetched {
            call.content = vec![ToolContent::Text(
                "https://docs.rs/x https://acme.grafana.net/d/1 https://random.dev/z".into(),
            )];
        }
        let e = vec![
            Entry::User {
                text: "fix https://github.com/a/b/issues/3 like https://blog.dev/post".into(),
                at: 0,
                done: None,
                resumed: false,
            },
            fetched,
        ];
        let a = assets(&e, Path::new("/p"));
        assert!(matches!(&a[0], Asset::Reference { label, .. } if label == "a/b#3"));
        let sites: Vec<&str> = a
            .iter()
            .filter_map(|x| match x {
                Asset::Website { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(sites, ["blog.dev/post", "acme.grafana.net/d/1"]);
    }

    /// Your messages are signed "You" in their bubble's row; the agent's
    /// name heads what it did after each, once it's done anything
    /// (D-277).
    #[test]
    fn the_agent_is_named_over_its_part_of_each_turn() {
        let e = vec![
            user(),
            tool("read", "completed"),
            agent("done"),
            user(),
            user(),
            agent("ok"),
        ];
        let all = with_actors(&e, rows(&e, false));
        let actors: Vec<&Row> = all.iter().filter(|r| matches!(r, Row::Actor(_))).collect();
        assert_eq!(actors, [&Row::Actor(0), &Row::Actor(4)], "{all:?}");
        let at = all.iter().position(|r| *r == Row::Actor(0)).unwrap();
        assert_eq!(all[at - 1], Row::Entry(0), "right after the message");
        assert!(
            with_actors(&e[..1], rows(&e[..1], true)).len() == 1,
            "not yet"
        );

        let mut tree = WidgetTree::new();
        let doc = tree.add(Panel::new(column_style(0.0)));
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let mut log = Log::for_agent("Stand-in");
        log.push(user());
        log.push(agent("hello"));
        log.sync(&mut tree, doc, &clicks, false, Path::new("/p"));
        let labels: Vec<String> = all_labels(&mut tree, doc);
        assert_eq!(
            labels.iter().filter(|l| *l == "You").count(),
            1,
            "{labels:?}"
        );
        assert_eq!(
            labels.iter().filter(|l| *l == "Stand-in").count(),
            1,
            "{labels:?}"
        );
    }

    /// A step opened in a run, before another with the same output that
    /// you'd selected in: the selection stays with the step it was in.
    #[test]
    fn a_selection_stays_with_its_step_when_another_opens() {
        let out = |id: &str| {
            let Entry::Tool { mut call, at, done } = tool("read", "completed") else {
                unreachable!()
            };
            call.id = id.into();
            call.output = Some("same output".into());
            Entry::Tool { call, at, done }
        };
        let mut tree = WidgetTree::new();
        let doc = tree.add(Panel::new(column_style(0.0)));
        tree.set_root(doc);
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let mut log = Log::for_agent("Stand-in");
        log.push(user());
        log.push(out("a"));
        log.push(out("b"));
        log.push(agent("done"));
        let run = log
            .specs(true, Path::new("/p"))
            .into_iter()
            .find_map(|s| match s.row {
                Row::Run(a, _) => Some(a),
                _ => None,
            })
            .expect("a run");
        log.open.insert(format!("run:{run}"));
        log.open.insert(format!("step:{}", run + 1));
        log.dirty = true;
        let mut text = oxide_render::TextSystem::new();
        let mut frame = |tree: &mut WidgetTree, log: &mut Log| {
            // Working: the turn's steps stay in sight, not folded.
            log.sync(tree, doc, &clicks, true, Path::new("/p"));
            tree.layout((900.0, 800.0), 2.0, &mut text);
        };
        frame(&mut tree, &mut log);
        let outputs = |tree: &mut WidgetTree| {
            let mut all = Vec::new();
            docs_in(tree, doc, &mut all);
            all.retain(|&d| {
                tree.get_mut_quiet::<DocPopup>(d)
                    .is_some_and(|p| p.plain_text().contains("same output"))
            });
            all
        };
        let [second] = outputs(&mut tree)[..] else {
            panic!("the second step's output")
        };
        tree.set_focus(Some(second));
        tree.perform_action(&oxide_ui::kit::actions::SELECT_ALL);
        let selection = tree.get_mut_quiet::<DocPopup>(second).unwrap().selection();
        assert!(selection.is_some());
        // The first step opens: the run is rebuilt, two outputs alike.
        log.open.insert(format!("step:{run}"));
        log.dirty = true;
        frame(&mut tree, &mut log);
        let [first, second] = outputs(&mut tree)[..] else {
            panic!("both steps' outputs")
        };
        let sel = |tree: &mut WidgetTree, d| tree.get_mut_quiet::<DocPopup>(d).unwrap().selection();
        assert_eq!(sel(&mut tree, first), None, "not the first step's");
        assert_eq!(sel(&mut tree, second), selection, "the second's kept");
        assert_eq!(tree.focused(), Some(second));
    }

    /// A reply rebuilt (you send again) keeps the long code you'd
    /// unfolded unfolded, so a selection in it stays in sight.
    #[test]
    fn unfolded_code_stays_unfolded_when_its_reply_is_rebuilt() {
        let code: Vec<String> = (0..30).map(|n| format!("let x{n} = {n};")).collect();
        let reply = format!("Here:\n\n```\n{}\n```", code.join("\n"));
        let mut tree = WidgetTree::new();
        let doc = tree.add(Panel::new(column_style(0.0)));
        tree.set_root(doc);
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let mut log = Log::for_agent("Stand-in");
        log.push(user());
        log.push(agent(&reply));
        let mut text = oxide_render::TextSystem::new();
        let mut frame = |tree: &mut WidgetTree, log: &mut Log| {
            log.sync(tree, doc, &clicks, false, Path::new("/p"));
            tree.layout((900.0, 800.0), 2.0, &mut text);
        };
        frame(&mut tree, &mut log);
        let the_reply = |tree: &mut WidgetTree| {
            let mut all = Vec::new();
            docs_in(tree, doc, &mut all);
            all.into_iter()
                .find(|&d| {
                    tree.get_mut_quiet::<DocPopup>(d)
                        .is_some_and(|p| p.markdown().starts_with("Here"))
                })
                .expect("the reply")
        };
        let before = the_reply(&mut tree);
        let p = tree.get_mut::<DocPopup>(before).unwrap();
        assert!(p.unfolded().is_empty(), "folded at first");
        assert!(p.set_unfolded([1].into()));
        frame(&mut tree, &mut log);
        tree.set_focus(Some(before));
        tree.perform_action(&oxide_ui::kit::actions::SELECT_ALL);
        let selection = tree.get_mut_quiet::<DocPopup>(before).unwrap().selection();
        // You send again: the reply isn't the latest, its row is rebuilt.
        log.push(Entry::User {
            text: "more".into(),
            at: 2_000,
            done: None,
            resumed: false,
        });
        frame(&mut tree, &mut log);
        let after = the_reply(&mut tree);
        assert_ne!(after, before, "rebuilt");
        let p = tree.get_mut_quiet::<DocPopup>(after).unwrap();
        assert_eq!(p.unfolded(), &[1].into(), "still unfolded");
        assert_eq!(p.selection(), selection);
    }

    pub(in crate::agents) fn all_labels(tree: &mut WidgetTree, w: WidgetId) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(l) = tree.get_mut_quiet::<Label>(w) {
            out.push(l.text().to_string());
        }
        if let Some(l) = tree.get_mut_quiet::<FoldLine>(w) {
            out.push(l.label.clone());
        }
        for c in tree.children(w).to_vec() {
            out.extend(all_labels(tree, c));
        }
        out
    }

    /// A step's line is one line: a command that's a script shows its
    /// first line and "…" (D-281).
    #[test]
    fn a_multi_line_title_shows_its_first_line() {
        assert_eq!(first_line("make test"), "make test");
        assert_eq!(
            first_line("python3 - <<'EOF'\nprint(1)\nEOF"),
            "python3 - <<'EOF' \u{2026}"
        );
        assert_eq!(first_line("\n  \nls -la  \n"), "ls -la");
        assert_eq!(first_line(" \n"), "");
        let line = FoldLine::new(None, || {}).part("python3 - <<'EOF'\nprint(1)", FG, true);
        assert_eq!(line.label, "python3 - <<'EOF' \u{2026}");
        // Running, it's named; finished, the agent's thinking again.
        let mut e = vec![user(), tool("execute", "in_progress")];
        assert_eq!(working_label(&e), "Running a command…");
        e[1] = tool("execute", "completed");
        assert_eq!(working_label(&e), "Thinking…");
    }

    /// A step's line too narrow for its text cuts the part that doesn't
    /// fit with "…" and draws nothing after it (D-298).
    #[test]
    fn a_long_line_is_cut_where_it_ends() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let row = tree.add_child(
            root,
            Panel::new(Style {
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(260.0),
                    height: Dimension::length(24.0),
                },
                ..Default::default()
            }),
        );
        let long = "Running make test --keep-going --jobs 8 --output-sync in the background";
        let line = tree.add_child(
            row,
            FoldLine::new(Some(false), || {})
                .part("Ran 2 commands", MUTED, false)
                .part(long, SUBTLE, true)
                .badge("exit 0", true),
        );
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((800.0, 200.0), 2.0, &mut ts);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut ts);
        let l = tree.get_mut_quiet::<FoldLine>(line).unwrap();
        assert!(!l.parts[0].text.was_cut(), "the first fits");
        assert!(l.parts[1].text.was_cut(), "the long one is cut");
    }

    /// A long log shows its last 40 rows and a line for the rest; more
    /// come 40 at a time (D-265). The latest reply is the last answer with
    /// nothing of yours after it.
    #[test]
    fn long_logs_show_their_end_first() {
        let mut log = Log::default();
        for k in 0..50 {
            log.entries.push(Entry::User {
                text: format!("q{k}"),
                at: 1,
                done: Some(2),
                resumed: false,
            });
        }
        let specs = log.specs(false, Path::new("/p"));
        assert_eq!(specs.len(), PAGE + 1);
        assert_eq!(specs[0].row, Row::Earlier(10));
        assert!(log.has_earlier());
        log.limit += PAGE;
        assert_eq!(log.specs(false, Path::new("/p")).len(), 50);
        assert!(!log.has_earlier());
        assert_eq!(log.latest_reply(), None);
        log.entries.push(agent("a"));
        assert_eq!(log.latest_reply(), Some(50));
        log.entries.push(user());
        assert_eq!(log.latest_reply(), None, "a message after it");
    }

    /// A streaming reply is updated in place, through its menu holder and
    /// fade; new rows fade in (D-266), a row rebuilt in place doesn't.
    #[test]
    fn replies_stream_in_place_and_new_rows_fade_in() {
        let mut tree = WidgetTree::new();
        let doc = tree.add(Panel::new(column_style(0.0)));
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let root = Path::new("/p");
        let mut log = Log::default();
        log.push(Entry::User {
            text: "hi".into(),
            at: 1_000,
            done: None,
            resumed: false,
        });
        log.stream(true, "Hello");
        log.sync(&mut tree, doc, &clicks, true, root);
        // Your message, the agent's name (D-277), its reply.
        let rows = tree.children(doc).to_vec();
        assert!(
            rows.iter()
                .take(3)
                .all(|&r| tree.get_mut_quiet::<FadeIn>(r).is_some())
        );
        let reply = rows[2];
        log.stream(true, ", world");
        log.sync(&mut tree, doc, &clicks, true, root);
        assert_eq!(tree.children(doc)[2], reply, "the same row");
        let md = first_doc(&mut tree, reply).unwrap();
        let text = tree.get_mut_quiet::<DocPopup>(md).unwrap().plain_text();
        assert!(text.contains("Hello, world"), "{text}");
        // The turn ends: the reply's row is rebuilt (its footer), unfaded.
        log.end_turn();
        log.sync(&mut tree, doc, &clicks, false, root);
        let rebuilt = tree.children(doc)[2];
        assert_ne!(rebuilt, reply);
        assert!(tree.get_mut_quiet::<FadeIn>(rebuilt).is_none());
    }

    /// Text of another message than the last one's is a reply of its own,
    /// though nothing came between (a subagent's work went under its
    /// launch; D-1091); chunks of one message, or with no id, join.
    #[test]
    fn a_new_message_is_a_new_reply() {
        let mut log = Log::default();
        let replies = |log: &Log| -> Vec<String> {
            log.entries
                .iter()
                .filter_map(|e| match e {
                    Entry::Agent { text } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        log.message(Some("m1"));
        log.stream(true, "I've started it.");
        log.message(Some("m1"));
        log.stream(true, " It'll report.");
        log.message(Some("m2"));
        log.stream(true, "It reported.");
        log.message(None);
        log.stream(true, " Done.");
        assert_eq!(
            replies(&log),
            ["I've started it. It'll report.", "It reported. Done."]
        );
    }

    /// Edited documents are artifacts; source files and boilerplate are
    /// not.
    #[test]
    fn edited_documents_are_artifacts() {
        let mut edit = tool("edit", "completed");
        if let Entry::Tool { call, .. } = &mut edit {
            call.content = [
                "/p/docs/plan.md",
                "/p/src/main.rs",
                "/p/README.md",
                "/p/AGENTS.md",
                "/p/.github/notes.md",
            ]
            .iter()
            .map(|p| ToolContent::Diff {
                path: p.into(),
                old: None,
                new: "x".into(),
            })
            .collect();
        }
        assert_eq!(
            assets(&[edit], Path::new("/p")),
            [Asset::File("/p/docs/plan.md".into())]
        );
    }
}
