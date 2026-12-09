//! Command completion in the terminal (S12), as RustRover's: a popup at
//! the shell's prompt, as you type (Settings ▸ Tools ▸ Terminal), or on
//! ⌃Space: the commands on `PATH` and the shell's builtins first in a
//! line, then a known command's subcommands and options (the platform's
//! `git` and `cd`, and languages' tools, `LanguageContributions::
//! shell_commands`), the repository's branches where a command takes one,
//! and files and folders from the shell's working folder. ↑↓ choose, Enter
//! or Tab insert, Escape closes; typing narrows it.
//!
//! What's typed is read from the terminal's grid, from where the line
//! started (`TerminalView::command_line`): no shell integration, so it
//! works in any shell.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use oxide_render::Rect;
use oxide_terminal::{Input, TerminalView};
use oxide_ui::kit::widgets::{Accepted, Popup, PopupItem, PopupList};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};

use crate::language::{ShellArgs, ShellCommand, ShellOption, ShellSubcommand};

/// The most items offered.
const MAX_ITEMS: usize = 200;
/// How long to wait for the shell to echo what was typed before reading
/// the line anyway.
const ECHO_WAIT: Duration = Duration::from_millis(150);

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Subcommand,
    Option,
    Branch,
    Folder,
    File,
    Command,
}

/// One completion.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// What the word becomes (escaped for the shell).
    pub text: String,
    /// What the popup shows.
    pub label: String,
    pub detail: String,
    pub kind: Kind,
}

/// What completing a line needs from outside it.
pub struct Context<'a> {
    pub cwd: &'a Path,
    pub home: Option<&'a Path>,
    pub specs: &'a [ShellCommand],
    pub commands: &'a [String],
    /// How the session's shell takes special characters (D-850).
    pub shell: ShellKind,
}

/// The shell's builtins, offered as commands.
const BUILTINS: &[&str] = &[
    "alias", "bg", "builtin", "cd", "command", "dirs", "echo", "eval", "exec", "exit", "export",
    "false", "fg", "hash", "help", "history", "jobs", "kill", "popd", "printf", "pushd", "pwd",
    "read", "set", "source", "test", "trap", "true", "type", "ulimit", "umask", "unalias", "unset",
    "wait", "which",
];

/// The words of `line` (the text before the cursor) in the command being
/// typed (after the last `|`, `;`, `&&` or `||`), unquoted; the last is the
/// word being typed (empty after a space). Also the last word as typed
/// (its quotes and escapes), what completing it replaces.
pub fn words(line: &str) -> (Vec<String>, String) {
    let mut words: Vec<String> = Vec::new();
    let mut raw: Vec<String> = Vec::new();
    let (mut word, mut typed) = (String::new(), String::new());
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                typed.push(c);
            }
            (Some('"'), '\\') => {
                typed.push(c);
                if let Some(n) = chars.next() {
                    word.push(n);
                    typed.push(n);
                }
            }
            (Some(_), c) => {
                word.push(c);
                typed.push(c);
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
                typed.push(c);
            }
            (None, '\\') => {
                in_word = true;
                typed.push(c);
                if let Some(n) = chars.next() {
                    word.push(n);
                    typed.push(n);
                }
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    raw.push(std::mem::take(&mut typed));
                    in_word = false;
                }
            }
            (None, '|' | ';' | '&') => {
                // A new command starts.
                while chars.peek().is_some_and(|n| matches!(n, '|' | '&')) {
                    chars.next();
                }
                words.clear();
                raw.clear();
                word.clear();
                typed.clear();
                in_word = false;
            }
            (None, c) => {
                word.push(c);
                typed.push(c);
                in_word = true;
            }
        }
    }
    if in_word || quote.is_some() {
        words.push(word);
        raw.push(typed.clone());
    } else {
        words.push(String::new());
        typed.clear();
    }
    let last_raw = raw.last().cloned().filter(|_| in_word || quote.is_some());
    (words, last_raw.unwrap_or(typed))
}

/// A control character (C0 or DEL, as IntelliJ's terminal counts them):
/// no quoting keeps it from the terminal's driver (⌃C interrupts, ⌃U
/// clears the line, a new line runs what's before it), so a name holding
/// one is never typed as it is (D-850).
pub fn is_control(c: char) -> bool {
    (c as u32) < 0x20 || c == '\x7f'
}

/// How a session's shell takes a word with special characters in it
/// (D-850), as IntelliJ's terminal escapes for each: backslashes in the
/// Unix shells, single quotes in PowerShell, double quotes in `cmd`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellKind {
    #[default]
    Posix,
    /// fish: backslashes, but no `$'…'`.
    Fish,
    PowerShell,
    Cmd,
}

impl ShellKind {
    /// The kind of the shell at `path` (by its name; any other is a Unix
    /// shell's).
    pub fn of(path: &str) -> Self {
        let name = Path::new(path)
            .file_stem()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match name.as_str() {
            "fish" => Self::Fish,
            "powershell" | "pwsh" => Self::PowerShell,
            "cmd" => Self::Cmd,
            _ => Self::Posix,
        }
    }
}

/// `s` as one word for a `kind` shell, as IntelliJ's terminal escapes
/// dropped paths and completions (D-850): in a Unix shell, a backslash
/// before a space or special character, and a control character written
/// `$'\ooo'` (fish: `\xHH`), so the word still names the file and the
/// character itself never reaches the terminal; in PowerShell and `cmd`,
/// quoted if need be, control characters left out (they have no way to
/// write them).
pub fn escape_for(s: &str, kind: ShellKind) -> String {
    match kind {
        ShellKind::Posix | ShellKind::Fish => {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                if is_control(c) {
                    out.push_str(&if kind == ShellKind::Fish {
                        format!("\\x{:02x}", c as u32)
                    } else {
                        format!("$'\\{:03o}'", c as u32)
                    });
                    continue;
                }
                if c.is_whitespace() || "\\'\"`$&|;<>()[]{}*?!#~".contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
            out
        }
        ShellKind::PowerShell => {
            let s: String = s.chars().filter(|&c| !is_control(c)).collect();
            if s.chars()
                .any(|c| c.is_whitespace() || "`$'\"(){}[]<>|;&,@#".contains(c))
            {
                format!("'{}'", s.replace('\'', "''"))
            } else {
                s
            }
        }
        ShellKind::Cmd => {
            let s: String = s.chars().filter(|&c| !is_control(c)).collect();
            if s.chars()
                .any(|c| c.is_whitespace() || "\"()<>|^&%".contains(c))
            {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s
            }
        }
    }
}

/// The completions of the last word of `line`, best first.
pub fn complete(line: &str, cx: &Context) -> Vec<Item> {
    let (words, _) = words(line);
    let current = words.last().cloned().unwrap_or_default();
    let n = words.len();
    let mut items: Vec<Item> = Vec::new();
    if n <= 1 {
        // A path typed as a command (`./run.sh`, `bin/x`).
        if current.contains('/') {
            items.extend(paths(&current, cx, false));
        } else {
            items.extend(commands(cx));
        }
        return filter(items, &current);
    }
    let command = Path::new(&words[0])
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let spec = cx.specs.iter().find(|s| s.name == command);
    let sub: Option<&ShellSubcommand> = spec.and_then(|s| {
        words[1..n - 1].iter().find_map(|w| {
            s.subcommands
                .iter()
                .find(|sub| sub.names.contains(&w.as_str()))
        })
    });
    if current.starts_with('-') {
        let mut opts: Vec<&ShellOption> = Vec::new();
        if let Some(sub) = sub {
            opts.extend(sub.options);
        }
        if let Some(spec) = spec {
            opts.extend(spec.options);
        }
        items.extend(opts.into_iter().flat_map(|o| {
            o.names.iter().map(|name| Item {
                text: name.to_string(),
                label: name.to_string(),
                detail: o.description.to_string(),
                kind: Kind::Option,
            })
        }));
        return filter(items, &current);
    }
    if let Some(spec) = spec
        && sub.is_none()
        && !spec.subcommands.is_empty()
        && words[1..n - 1].iter().all(|w| w.starts_with('-'))
    {
        items.extend(spec.subcommands.iter().map(|s| Item {
            text: s.names[0].to_string(),
            label: s.names[0].to_string(),
            detail: s.description.to_string(),
            kind: Kind::Subcommand,
        }));
        return filter(items, &current);
    }
    let args = match (sub, spec) {
        (Some(sub), _) => sub.args,
        (None, Some(spec)) => spec.args,
        (None, None) => ShellArgs::Paths,
    };
    match args {
        ShellArgs::Nothing => {}
        ShellArgs::Folders => items.extend(paths(&current, cx, true)),
        ShellArgs::Paths => items.extend(paths(&current, cx, false)),
        ShellArgs::Branches => {
            items.extend(branches(cx.cwd).into_iter().map(|b| Item {
                text: escape_for(&b, cx.shell),
                label: b,
                detail: "branch".into(),
                kind: Kind::Branch,
            }));
            items.extend(paths(&current, cx, false));
        }
    }
    filter(items, &current)
}

/// Items starting with `typed` (any case; same case first), sorted by
/// kind then name, at most `MAX_ITEMS`. An item that's exactly what's
/// typed is left out when it's the only one (nothing to complete).
fn filter(items: Vec<Item>, typed: &str) -> Vec<Item> {
    let lower = typed.to_lowercase();
    let mut out: Vec<Item> = items
        .into_iter()
        .filter(|i| i.label.to_lowercase().starts_with(&lower))
        .collect();
    out.sort_by(|a, b| {
        let case = |i: &Item| !i.label.starts_with(typed);
        (case(a), a.kind, &a.label).cmp(&(case(b), b.kind, &b.label))
    });
    out.dedup_by(|a, b| a.label == b.label && a.kind == b.kind);
    out.truncate(MAX_ITEMS);
    if out.len() == 1 && out[0].label == typed {
        out.clear();
    }
    out
}

/// The commands: builtins, known commands' names and what's on `PATH`.
fn commands(cx: &Context) -> Vec<Item> {
    let mut items: Vec<Item> = cx
        .specs
        .iter()
        .map(|s| Item {
            text: s.name.to_string(),
            label: s.name.to_string(),
            detail: s.description.to_string(),
            kind: Kind::Command,
        })
        .collect();
    items.extend(BUILTINS.iter().map(|b| Item {
        text: b.to_string(),
        label: b.to_string(),
        detail: "builtin".into(),
        kind: Kind::Command,
    }));
    items.extend(cx.commands.iter().map(|c| Item {
        text: escape_for(c, cx.shell),
        label: c.clone(),
        detail: String::new(),
        kind: Kind::Command,
    }));
    items
}

/// Files and folders (`folders`: only those) matching the word `current`
/// (a path typed so far): relative to the shell's folder, `~` home.
fn paths(current: &str, cx: &Context, folders: bool) -> Vec<Item> {
    let (dir_part, prefix) = match current.rfind('/') {
        Some(i) => (&current[..=i], &current[i + 1..]),
        None => ("", current),
    };
    let base: PathBuf = if let Some(rest) = dir_part.strip_prefix("~/") {
        match cx.home {
            Some(h) => h.join(rest),
            None => return Vec::new(),
        }
    } else if dir_part.starts_with('/') {
        PathBuf::from(dir_part)
    } else {
        cx.cwd.join(dir_part)
    };
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for e in entries.flatten().take(5_000) {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && !prefix.starts_with('.') {
            continue;
        }
        let is_dir = e.path().is_dir();
        if folders && !is_dir {
            continue;
        }
        // Control characters shown as `?`, as they're typed (D-850).
        let shown: String = name
            .chars()
            .map(|c| if is_control(c) { '?' } else { c })
            .collect();
        let label = format!("{dir_part}{shown}{}", if is_dir { "/" } else { "" });
        let text = format!(
            "{}{}{}",
            escape_dir_part(dir_part, cx.shell),
            escape_for(&name, cx.shell),
            if is_dir { "/" } else { "" }
        );
        items.push(Item {
            text,
            label,
            detail: String::new(),
            kind: if is_dir { Kind::Folder } else { Kind::File },
        });
    }
    items
}

/// The folder part of a typed path, escaped but for a leading `~`.
fn escape_dir_part(dir: &str, shell: ShellKind) -> String {
    match dir.strip_prefix('~') {
        Some(rest) => format!("~{}", escape_for(rest, shell)),
        None => escape_for(dir, shell),
    }
}

/// The repository's branches around `dir` (local, then remote ones),
/// read from its files: `refs/heads`, `refs/remotes` and `packed-refs`.
pub fn branches(dir: &Path) -> Vec<String> {
    let Some(common) = git_common_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let heads = common.join("refs/heads");
    walk(&heads, &heads, &mut out);
    let remotes = common.join("refs/remotes");
    let mut remote: Vec<String> = Vec::new();
    walk(&remotes, &remotes, &mut remote);
    if let Ok(packed) = std::fs::read_to_string(common.join("packed-refs")) {
        for line in packed.lines() {
            let Some((_, r)) = line.split_once(' ') else {
                continue;
            };
            if let Some(b) = r.strip_prefix("refs/heads/") {
                out.push(b.to_string());
            } else if let Some(b) = r.strip_prefix("refs/remotes/") {
                remote.push(b.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    remote.retain(|r| !r.ends_with("/HEAD"));
    remote.sort();
    remote.dedup();
    out.extend(remote);
    out.truncate(1_000);
    out
}

/// The repository's common folder (`.git`, or a worktree's main one),
/// from `dir` up.
fn git_common_dir(dir: &Path) -> Option<PathBuf> {
    let mut at = Some(dir);
    while let Some(d) = at {
        let git = d.join(".git");
        if git.is_dir() {
            return Some(git);
        }
        if git.is_file() {
            // A worktree: `gitdir: <its folder>`, whose `commondir` names
            // the repository's.
            let text = std::fs::read_to_string(&git).ok()?;
            let gitdir = d.join(text.trim().strip_prefix("gitdir:")?.trim());
            return Some(match std::fs::read_to_string(gitdir.join("commondir")) {
                Ok(c) => gitdir.join(c.trim()),
                Err(_) => gitdir,
            });
        }
        at = d.parent();
    }
    None
}

/// The commands on `PATH`, found once on a thread of its own (S12).
fn path_commands() -> Option<Arc<Vec<String>>> {
    static FOUND: OnceLock<Mutex<Option<Arc<Vec<String>>>>> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let found = FOUND.get_or_init(Mutex::default);
    STARTED.call_once(|| {
        std::thread::Builder::new()
            .name("terminal-commands".into())
            .spawn(|| {
                let list = scan_path(std::env::var_os("PATH").as_deref());
                if let Some(f) = FOUND.get() {
                    *f.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(list));
                }
            })
            .ok();
    });
    found.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The executables in `path`'s folders, by name, once each.
fn scan_path(path: Option<&std::ffi::OsStr>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for dir in path.map(std::env::split_paths).into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            #[cfg(unix)]
            let runs = {
                use std::os::unix::fs::PermissionsExt;
                meta.is_file() && meta.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let runs = meta.is_file();
            if runs {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The popup for one session at a time: open, typed into, chosen from.
#[derive(Default)]
pub(crate) struct Completer {
    /// The popup and its list, and the session it's for.
    open: Option<(WidgetId, WidgetId, WidgetId)>,
    chosen: Rc<Cell<Option<(usize, Accepted)>>>,
    shown: Vec<Item>,
    /// The word the items complete, as typed.
    word: String,
    /// A line to read once the shell echoes what was typed: the session,
    /// its content version then, when, and whether asked for (⌃Space).
    pending: Option<(WidgetId, u64, Instant, bool)>,
}

impl Completer {
    pub fn is_open(&self, tree: &WidgetTree) -> bool {
        self.open.is_some_and(|(o, ..)| tree.is_overlay(o))
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((o, ..)) = self.open.take()
            && tree.is_overlay(o)
        {
            tree.close_overlay(o);
        }
        self.shown.clear();
        self.pending = None;
    }

    /// ⌃Space in session `view`: complete now.
    pub fn request(&mut self, tree: &mut WidgetTree, view: WidgetId) {
        let version = tree
            .get_mut_quiet::<TerminalView>(view)
            .map_or(0, |v| v.session.version);
        self.pending = Some((view, version, Instant::now() - ECHO_WAIT, true));
    }

    /// Each frame, for the focused session and how its shell escapes
    /// (`None`: none has the focus, or it isn't a local shell's: an SSH
    /// session or an agent's command, whose commands and files aren't
    /// this machine's, D-854): follow what's typed, read the line once
    /// the shell has echoed it, and insert what's chosen.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        focused: Option<(WidgetId, ShellKind)>,
        auto: bool,
        specs: &[ShellCommand],
    ) {
        let (focused, shell) = match focused {
            Some((v, k)) => (Some(v), k),
            None => (None, ShellKind::Posix),
        };
        // Closed by Escape or a click elsewhere.
        if self.open.is_some() && !self.is_open(tree) {
            self.open = None;
            self.shown.clear();
        }
        // The focus left the session it was for.
        let for_view = self.open.map(|(_, _, v)| v).or(self.pending.map(|p| p.0));
        if for_view.is_some() && for_view != focused {
            self.close(tree);
        }
        let Some(view) = focused else {
            return;
        };
        // Chosen: the word replaced by it; Enter on what's typed already
        // runs the line (D-853).
        if let Some((i, how)) = self.chosen.take() {
            if let Some(item) = self.shown.get(i).cloned() {
                let text = chosen_text(&self.word, &item, how);
                if let Some(v) = tree.get_mut_quiet::<TerminalView>(view) {
                    v.type_text(&text);
                    let _ = v.take_input();
                }
            }
            self.close(tree);
            return;
        }
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return;
        };
        let version = v.session.version;
        match v.take_input() {
            Some(Input::Text) if auto || self.open.is_some() => {
                self.pending = Some((view, version, Instant::now(), false));
            }
            Some(Input::Delete) if self.open.is_some() => {
                self.pending = Some((view, version, Instant::now(), false));
            }
            Some(Input::Text | Input::Delete) => {}
            Some(Input::Other) => {
                self.close(tree);
                return;
            }
            None => {}
        }
        let Some((_, at, when, asked)) = self.pending else {
            return;
        };
        let now = Instant::now();
        if version == at && now.duration_since(when) < ECHO_WAIT {
            // Waiting for the echo; a frame then in case none comes.
            tree.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), when + ECHO_WAIT);
            return;
        }
        self.pending = None;
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return;
        };
        let Some((line, cursor)) = v.command_line() else {
            self.close(tree);
            return;
        };
        let cell_w = v.cell_width();
        let cwd = v
            .session
            .current_dir()
            .unwrap_or_else(|| v.session.cwd.clone());
        let (words, typed) = words(&line);
        let current = words.last().cloned().unwrap_or_default();
        // Typing shows it only within a word: a space closes it.
        if !asked && current.is_empty() {
            self.close(tree);
            return;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let commands = path_commands();
        let cx = Context {
            cwd: &cwd,
            home: home.as_deref(),
            specs,
            commands: commands.as_deref().map_or(&[], |c| c.as_slice()),
            shell,
        };
        let items = complete(&line, &cx);
        if items.is_empty() {
            self.close(tree);
            return;
        }
        let back = typed.chars().count() as f32 * cell_w;
        let anchor = Rect::new(cursor.x - back, cursor.y, cursor.w, cursor.h);
        self.present(tree, view, anchor, items, typed);
    }

    fn present(
        &mut self,
        tree: &mut WidgetTree,
        view: WidgetId,
        anchor: Rect,
        items: Vec<Item>,
        word: String,
    ) {
        let rows: Vec<PopupItem> = items
            .iter()
            .map(|i| PopupItem {
                label: i.label.clone(),
                detail: i.detail.clone(),
                matches: Vec::new(),
                label_detail: String::new(),
                hint: String::new(),
                badge: None,
                // Choosing it with Enter runs the line, as IntelliJ shows
                // (D-853).
                icon: Some(if fully_typed(&word, i) {
                    oxide_ui::icons::run_run().clone()
                } else {
                    icon(i.kind)
                }),
                inline: Vec::new(),
                submenu: false,
                deprecated: false,
                font: None,
            })
            .collect();
        self.shown = items;
        self.word = word;
        if let Some((popup, list, v)) = self.open
            && v == view
            && tree.is_overlay(popup)
        {
            if let Some(l) = tree.get_mut::<PopupList>(list) {
                l.set_items(rows, 0);
                l.set_selected(0);
            }
            tree.move_overlay(popup, anchor);
            return;
        }
        self.close(tree);
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen = self.chosen.clone();
        let mut list = PopupList::new(rows, 0)
            .max_rows(10)
            .max_width(520.0)
            .on_accept_by(move |_, i, how| chosen.set(Some((i, how))));
        list.set_selected(0);
        list.overlay = Some(popup);
        let list = tree.add_child(popup, list);
        self.open = Some((popup, list, view));
    }
}

/// What to type to turn the word typed (`word`, as typed) into `item`:
/// only what's missing when it starts with it, else backspaces over it
/// first; then a space after a whole word (not after a folder).
pub fn insertion(word: &str, item: &Item) -> String {
    let mut out = match item.text.strip_prefix(word) {
        Some(rest) => rest.to_string(),
        None => "\x7f".repeat(word.chars().count()) + &item.text,
    };
    if item.kind != Kind::Folder {
        out.push(' ');
    }
    out
}

/// Whether `item` is what's typed (`word`, as typed) already, any case,
/// or but for its folder's `/` (IntelliJ's `isItemFullyTyped`, D-853):
/// Enter on it runs the line rather than only inserting it.
pub fn fully_typed(word: &str, item: &Item) -> bool {
    let w = word.to_lowercase();
    let t = item.text.to_lowercase();
    !w.is_empty() && (t == w || t.strip_suffix('/') == Some(w.as_str()))
}

/// What to type for `item` chosen by `how` (D-853), as IntelliJ's
/// terminal: Tab or a click inserts it ([`insertion`]); Enter too, then
/// runs the line when the item is what was typed already
/// ([`fully_typed`]), so `ls`⏎ runs `ls` and `cd src`⏎ runs `cd src/`.
pub fn chosen_text(word: &str, item: &Item, how: Accepted) -> String {
    let mut text = insertion(word, item);
    if how == Accepted::Enter && fully_typed(word, item) {
        if text.ends_with(' ') {
            text.pop();
        }
        text.push('\r');
    }
    text
}

fn icon(kind: Kind) -> oxide_render::Icon {
    match kind {
        Kind::Folder => oxide_ui::icons::folder().clone(),
        Kind::File => oxide_ui::icons::text().clone(),
        Kind::Branch => oxide_ui::icons::vcs_branch().clone(),
        Kind::Option => oxide_ui::icons::general_settings().clone(),
        Kind::Subcommand | Kind::Command => oxide_ui::icons::tool_window_terminal().clone(),
    }
}

macro_rules! opt {
    ($d:literal, $($n:literal),+) => {
        ShellOption { names: &[$($n),+], description: $d }
    };
}

macro_rules! sub {
    ($d:literal, [$($n:literal),+], $args:expr, [$($o:expr),* $(,)?]) => {
        ShellSubcommand { names: &[$($n),+], description: $d, options: &[$($o),*], args: $args }
    };
}

/// The platform's own commands: `cd` (folders) and Git (its subcommands,
/// their options and branches).
pub fn builtin_specs() -> Vec<ShellCommand> {
    use ShellArgs::{Branches, Folders, Nothing, Paths};
    const GIT_SUBS: &[ShellSubcommand] = &[
        sub!(
            "Add file contents to the index",
            ["add"],
            Paths,
            [
                opt!(
                    "Add changes from all tracked and untracked files",
                    "-A",
                    "--all"
                ),
                opt!("Interactively choose hunks", "-p", "--patch"),
                opt!("Update tracked files only", "-u", "--update"),
                opt!("Don't actually add, just show", "-n", "--dry-run"),
            ]
        ),
        sub!(
            "Show changes between commits, commit and working tree",
            ["diff"],
            Branches,
            [
                opt!("Changes staged for the next commit", "--staged", "--cached"),
                opt!("Show only names of changed files", "--name-only"),
                opt!("Show a diffstat", "--stat"),
            ]
        ),
        sub!(
            "List, create, or delete branches",
            ["branch"],
            Branches,
            [
                opt!("Delete a branch", "-d", "--delete"),
                opt!("Force delete a branch", "-D"),
                opt!("Move or rename a branch", "-m", "--move"),
                opt!("List both remote and local branches", "-a", "--all"),
                opt!("List remote branches", "-r", "--remotes"),
                opt!("Show hash and subject for each head", "-v", "--verbose"),
            ]
        ),
        sub!(
            "Switch branches or restore working tree files",
            ["checkout"],
            Branches,
            [
                opt!("Create and switch to a new branch", "-b"),
                opt!("Create or reset a branch and switch to it", "-B"),
                opt!("Discard local changes", "-f", "--force"),
            ]
        ),
        sub!(
            "Switch branches",
            ["switch"],
            Branches,
            [
                opt!("Create a new branch and switch to it", "-c", "--create"),
                opt!(
                    "Create or reset a branch and switch to it",
                    "-C",
                    "--force-create"
                ),
                opt!("Switch to a commit for inspection", "-d", "--detach"),
            ]
        ),
        sub!(
            "Restore working tree files",
            ["restore"],
            Paths,
            [
                opt!("Restore the index", "-S", "--staged"),
                opt!("Restore from this tree", "-s", "--source"),
            ]
        ),
        sub!(
            "Record changes to the repository",
            ["commit"],
            Paths,
            [
                opt!("Use the given message", "-m", "--message"),
                opt!("Stage modified and deleted files first", "-a", "--all"),
                opt!("Replace the tip of the current branch", "--amend"),
                opt!("Don't edit the message", "--no-edit"),
                opt!(
                    "Bypass the pre-commit and commit-msg hooks",
                    "-n",
                    "--no-verify"
                ),
                opt!("Add a Signed-off-by trailer", "-s", "--signoff"),
            ]
        ),
        sub!(
            "Join two or more development histories together",
            ["merge"],
            Branches,
            [
                opt!(
                    "Create a merge commit even when fast-forward is possible",
                    "--no-ff"
                ),
                opt!("Refuse to merge unless fast-forward", "--ff-only"),
                opt!("Squash the commits", "--squash"),
                opt!("Abort the current merge", "--abort"),
                opt!("Continue the current merge", "--continue"),
            ]
        ),
        sub!(
            "Reapply commits on top of another base tip",
            ["rebase"],
            Branches,
            [
                opt!("Interactive rebase", "-i", "--interactive"),
                opt!("Continue a rebase after resolving conflicts", "--continue"),
                opt!("Abort the rebase", "--abort"),
                opt!("Skip the current patch", "--skip"),
                opt!("Rebase onto a given branch", "--onto"),
                opt!("Squash fixup! commits automatically", "--autosquash"),
            ]
        ),
        sub!(
            "Apply the changes introduced by some existing commits",
            ["cherry-pick"],
            Branches,
            [
                opt!("Continue the operation", "--continue"),
                opt!("Abort the operation", "--abort"),
                opt!("Don't commit", "-n", "--no-commit"),
            ]
        ),
        sub!(
            "Reset current HEAD to the specified state",
            ["reset"],
            Branches,
            [
                opt!("Reset the index and working tree", "--hard"),
                opt!("Keep changes in the index and working tree", "--soft"),
                opt!("Reset the index but not the working tree", "--mixed"),
            ]
        ),
        sub!(
            "Revert some existing commits",
            ["revert"],
            Branches,
            [opt!("Don't commit", "-n", "--no-commit"),]
        ),
        sub!(
            "Update remote refs along with associated objects",
            ["push"],
            Branches,
            [
                opt!("Force the update", "-f", "--force"),
                opt!(
                    "Force the update unless the remote changed",
                    "--force-with-lease"
                ),
                opt!("Set the upstream", "-u", "--set-upstream"),
                opt!("Push tags too", "--tags"),
                opt!("Delete the remote branch", "-d", "--delete"),
            ]
        ),
        sub!(
            "Fetch from and integrate with another repository",
            ["pull"],
            Branches,
            [
                opt!("Rebase instead of merging", "-r", "--rebase"),
                opt!("Only fast-forward", "--ff-only"),
            ]
        ),
        sub!(
            "Download objects and refs from another repository",
            ["fetch"],
            Nothing,
            [
                opt!("Fetch all remotes", "--all"),
                opt!(
                    "Remove remote-tracking refs that no longer exist",
                    "-p",
                    "--prune"
                ),
                opt!("Fetch tags", "-t", "--tags"),
            ]
        ),
        sub!(
            "Show the working tree status",
            ["status"],
            Paths,
            [
                opt!("Give the output in the short format", "-s", "--short"),
                opt!("Show the branch even in short format", "-b", "--branch"),
            ]
        ),
        sub!(
            "Show commit logs",
            ["log"],
            Branches,
            [
                opt!("One commit per line", "--oneline"),
                opt!("Draw the history graph", "--graph"),
                opt!("Show all refs", "--all"),
                opt!("Show the diff of each commit", "-p", "--patch"),
                opt!("Limit the number of commits", "-n", "--max-count"),
                opt!("Show changed files", "--stat"),
            ]
        ),
        sub!(
            "Show various types of objects",
            ["show"],
            Branches,
            [
                opt!("Show changed files", "--stat"),
                opt!("Show only names of changed files", "--name-only"),
            ]
        ),
        sub!(
            "Stash the changes in a dirty working directory away",
            ["stash"],
            Nothing,
            [
                opt!("Include untracked files", "-u", "--include-untracked"),
                opt!("Stash message", "-m", "--message"),
            ]
        ),
        sub!(
            "Create, list, delete or verify a tag",
            ["tag"],
            Nothing,
            [
                opt!("Annotated tag", "-a", "--annotate"),
                opt!("Delete tags", "-d", "--delete"),
                opt!("Tag message", "-m", "--message"),
                opt!("List tags", "-l", "--list"),
            ]
        ),
        sub!(
            "Clone a repository into a new directory",
            ["clone"],
            Paths,
            [
                opt!("Shallow clone with this many commits", "--depth"),
                opt!("Check out this branch", "-b", "--branch"),
                opt!("Clone submodules too", "--recurse-submodules"),
            ]
        ),
        sub!(
            "Create an empty Git repository",
            ["init"],
            Folders,
            [opt!("Initial branch name", "-b", "--initial-branch"),]
        ),
        sub!(
            "Move or rename a file, a directory, or a symlink",
            ["mv"],
            Paths,
            []
        ),
        sub!(
            "Remove files from the working tree and the index",
            ["rm"],
            Paths,
            [
                opt!("Only remove from the index", "--cached"),
                opt!("Allow recursive removal", "-r"),
            ]
        ),
        sub!(
            "Manage set of tracked repositories",
            ["remote"],
            Nothing,
            [opt!("Show remote URLs", "-v", "--verbose"),]
        ),
        sub!("Manage multiple working trees", ["worktree"], Paths, []),
        sub!(
            "Show what revision last modified each line",
            ["blame"],
            Paths,
            []
        ),
        sub!(
            "Remove untracked files from the working tree",
            ["clean"],
            Paths,
            [
                opt!("Remove directories too", "-d"),
                opt!("Force", "-f", "--force"),
                opt!("Don't actually remove anything", "-n", "--dry-run"),
                opt!("Remove ignored files too", "-x"),
            ]
        ),
        sub!(
            "Get and set repository or global options",
            ["config"],
            Nothing,
            [
                opt!("Use the global config file", "--global"),
                opt!("Use the repository config file", "--local"),
                opt!("List all variables", "-l", "--list"),
            ]
        ),
        sub!(
            "Print lines matching a pattern",
            ["grep"],
            Paths,
            [
                opt!("Ignore case", "-i", "--ignore-case"),
                opt!("Show line numbers", "-n", "--line-number"),
            ]
        ),
        sub!("Manage reflog information", ["reflog"], Nothing, []),
        sub!(
            "Use binary search to find the commit that introduced a bug",
            ["bisect"],
            Nothing,
            []
        ),
    ];
    vec![
        ShellCommand {
            name: "git",
            description: "Git",
            subcommands: GIT_SUBS,
            options: &[
                opt!("Run as if started in this folder", "-C"),
                opt!("Show help", "--help"),
                opt!("Print the version", "--version"),
            ],
            args: Paths,
        },
        ShellCommand {
            name: "cd",
            description: "Change the working folder",
            subcommands: &[],
            options: &[],
            args: Folders,
        },
        ShellCommand {
            name: "pushd",
            description: "Change the working folder, remembering this one",
            subcommands: &[],
            options: &[],
            args: Folders,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escape(s: &str) -> String {
        escape_for(s, ShellKind::Posix)
    }

    #[test]
    fn the_word_being_typed_and_its_command() {
        assert_eq!(words("git sw").0, ["git", "sw"]);
        assert_eq!(words("git sw").1, "sw");
        assert_eq!(words("git ").0, ["git", ""]);
        assert_eq!(words("git ").1, "");
        assert_eq!(words("ls -la | gr").0, ["gr"], "a pipe starts a command");
        assert_eq!(words("make && car").0, ["car"]);
        assert_eq!(words(r"cd My\ Fo").0, ["cd", "My Fo"]);
        assert_eq!(words(r"cd My\ Fo").1, r"My\ Fo", "as typed");
        assert_eq!(words("cat 'a b").0, ["cat", "a b"]);
        assert_eq!(words("").0, [""]);
    }

    #[test]
    fn quoting_and_escaping_for_the_shell() {
        assert_eq!(escape("/tmp/a.rs"), "/tmp/a.rs");
        assert_eq!(escape("/tmp/my file.rs"), r"/tmp/my\ file.rs");
        assert_eq!(escape("/tmp/it's"), r"/tmp/it\'s");
        assert_eq!(escape("my file (1)"), r"my\ file\ \(1\)");
    }

    /// D-850: a name with ⌃C or a new line in it never sends them to the
    /// terminal (⌃C would drop the line typed and the rest would run): as
    /// IntelliJ's terminal, `$'\ooo'` in a Unix shell, `\xHH` in fish,
    /// left out in PowerShell and `cmd`.
    #[test]
    fn control_characters_are_never_typed() {
        let name = "/tmp/x\x03\ntouch PWNED\n";
        assert_eq!(
            escape_for(name, ShellKind::Posix),
            r"/tmp/x$'\003'$'\012'touch\ PWNED$'\012'"
        );
        assert_eq!(
            escape_for(name, ShellKind::Fish),
            r"/tmp/x\x03\x0atouch\ PWNED\x0a"
        );
        assert_eq!(
            escape_for(name, ShellKind::PowerShell),
            "'/tmp/xtouch PWNED'"
        );
        assert_eq!(escape_for("C:\\a b\x7f", ShellKind::Cmd), "\"C:\\a b\"");
        assert_eq!(escape_for("it's", ShellKind::PowerShell), "'it''s'");
        for kind in [
            ShellKind::Posix,
            ShellKind::Fish,
            ShellKind::PowerShell,
            ShellKind::Cmd,
        ] {
            let s = escape_for(name, kind);
            assert!(!s.chars().any(is_control), "{kind:?}: {s:?}");
        }
        assert_eq!(ShellKind::of("/opt/homebrew/bin/fish"), ShellKind::Fish);
        assert_eq!(ShellKind::of("/bin/zsh"), ShellKind::Posix);
        assert_eq!(ShellKind::of("pwsh.exe"), ShellKind::PowerShell);
    }

    #[test]
    fn insertion_types_what_is_missing() {
        let item = |text: &str, kind| Item {
            text: text.into(),
            label: text.into(),
            detail: String::new(),
            kind,
        };
        assert_eq!(insertion("sw", &item("switch", Kind::Subcommand)), "itch ");
        assert_eq!(insertion("sr", &item("src/", Kind::Folder)), "c/");
        assert_eq!(
            insertion("Sw", &item("switch", Kind::Subcommand)),
            "\x7f\x7fswitch ",
            "another case: typed again"
        );
    }

    /// D-853: Enter on an item that's what's typed (any case, or but for
    /// a folder's `/`) inserts it and runs the line; on another it only
    /// inserts it; Tab never runs it.
    #[test]
    fn enter_runs_the_line_when_the_item_is_typed_already() {
        let item = |text: &str, kind| Item {
            text: text.into(),
            label: text.into(),
            detail: String::new(),
            kind,
        };
        let ls = item("ls", Kind::Command);
        assert_eq!(chosen_text("ls", &ls, Accepted::Enter), "\r");
        assert_eq!(chosen_text("LS", &ls, Accepted::Enter), "\x7f\x7fls\r");
        assert_eq!(chosen_text("ls", &ls, Accepted::Tab), " ");
        let src = item("src/", Kind::Folder);
        assert_eq!(chosen_text("src", &src, Accepted::Enter), "/\r");
        assert_eq!(chosen_text("src/", &src, Accepted::Enter), "\r");
        assert_eq!(chosen_text("sr", &src, Accepted::Enter), "c/");
        let lsof = item("lsof", Kind::Command);
        assert_eq!(chosen_text("ls", &lsof, Accepted::Enter), "of ");
        assert!(!fully_typed("", &ls));
    }

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-term-complete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/bin")).unwrap();
        std::fs::create_dir_all(dir.join("My Folder")).unwrap();
        std::fs::write(dir.join("notes.toml"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        // A repository's branches, as files.
        std::fs::create_dir_all(dir.join(".git/refs/heads/feature")).unwrap();
        std::fs::create_dir_all(dir.join(".git/refs/remotes/origin")).unwrap();
        std::fs::write(dir.join(".git/refs/heads/main"), "x").unwrap();
        std::fs::write(dir.join(".git/refs/heads/feature/search"), "x").unwrap();
        std::fs::write(dir.join(".git/refs/remotes/origin/HEAD"), "x").unwrap();
        std::fs::write(dir.join(".git/refs/remotes/origin/main"), "x").unwrap();
        std::fs::write(
            dir.join(".git/packed-refs"),
            "# pack-refs\nabc refs/heads/old-packed\nabc refs/tags/v1\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn commands_subcommands_options_branches_and_paths() {
        let dir = fixture();
        let specs = builtin_specs();
        let commands = vec!["gitk".to_string(), "grep".to_string()];
        let cx = Context {
            cwd: &dir,
            home: None,
            specs: &specs,
            commands: &commands,
            shell: ShellKind::Posix,
        };
        let labels = |line: &str| -> Vec<String> {
            complete(line, &cx).into_iter().map(|i| i.label).collect()
        };
        assert_eq!(labels("gi"), ["git", "gitk"]);
        assert_eq!(labels("git sw"), ["switch"]);
        assert_eq!(labels("git switch --cr"), ["--create"]);
        assert_eq!(
            labels("git switch "),
            [
                "feature/search",
                "main",
                "old-packed",
                "origin/main",
                "My Folder/",
                "src/",
                "notes.toml",
            ]
        );
        // `cd`: folders only; a folder's name escaped as it's inserted.
        assert_eq!(labels("cd "), ["My Folder/", "src/"]);
        let my = complete("cd My", &cx);
        assert_eq!(my[0].text, r"My\ Folder/");
        assert_eq!(labels("cat src/"), ["src/bin/", "src/main.rs"]);
        assert_eq!(
            labels("cat ."),
            [".git/", ".hidden"],
            "hidden files when asked"
        );
        assert!(labels("git switch main").is_empty(), "nothing more to add");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
