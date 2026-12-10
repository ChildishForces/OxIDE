//! The Run window's console (D-181): a program run on pipes, and its
//! output as a styled document shown in a read-only editor, so it scrolls
//! as the editor does (pixel by pixel, a scrollbar, momentum, blits)
//! rather than a terminal's lines.
//!
//! - `Program` runs a command with piped standard input, output and error
//!   in its own process group; output arrives as chunks with a waker.
//! - `ConsoleDoc` is the text and its styles: standard error red, the
//!   command line italic grey, typed input green, the program's own ANSI
//!   colours (SGR) kept and other escape sequences dropped; a carriage
//!   return rewrites its line (progress counters). It caps at
//!   `MAX_LINES`, dropping the oldest.
//! - `ConsoleStyles` hands the editor each row's styles, `file:line` links
//!   underlined (`oxide_terminal::find_link`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_editor::LineStyles;
use oxide_render::{Color, SpanStyle};
use oxide_terminal::LinkTarget;
use oxide_ui::theme::Paint;

use crate::profile::RunConfig;

/// What the program sent.
#[derive(Debug, PartialEq)]
pub enum Chunk {
    Out(Vec<u8>),
    Err(Vec<u8>),
    /// It ended: its exit code (128 + the signal when killed).
    Exit(Option<i32>),
    /// A task's (D-801): the IDE's own grey text.
    System(String),
    /// A task's: text highlighted as a file of this extension's.
    Styled(String, String),
    /// A task's: a link of the IDE's own (`open:<path>` opens a file).
    Link(String, String),
    /// A task's: an edit of a file, worked out from its text as it is
    /// then (open in an editor, else on disk).
    Edit(PathBuf, TextEdit),
}

/// An edit worked out from a file's text (bytes; `None`: none).
#[derive(Clone)]
pub struct TextEdit(pub Arc<EditFn>);

/// Works out an edit from a file's text.
pub type EditFn = dyn Fn(&str) -> Option<(Range<usize>, String)> + Send + Sync;

impl std::fmt::Debug for TextEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextEdit")
    }
}

impl PartialEq for TextEdit {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Work a run does in the process (D-801): given where to write, it
/// returns its exit code (`None`: stopped).
#[derive(Clone)]
pub struct RunTask(pub Arc<TaskFn>);

/// A task's work.
pub type TaskFn = dyn Fn(&TaskOut) -> Option<i32> + Send + Sync;

impl RunTask {
    pub fn new(f: impl Fn(&TaskOut) -> Option<i32> + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }
}

impl std::fmt::Debug for RunTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunTask")
    }
}

impl PartialEq for RunTask {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Where a task writes (D-801), from its thread.
pub struct TaskOut {
    tx: Sender<Chunk>,
    wake: Wake,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl TaskOut {
    /// One not tied to a run, and what it's sent (a task's tests).
    pub fn channel() -> (Self, Receiver<Chunk>) {
        let (tx, rx) = channel();
        (
            Self {
                tx,
                wake: Arc::new(|| {}),
                cancel: Arc::default(),
            },
            rx,
        )
    }

    fn send(&self, c: Chunk) {
        if self.tx.send(c).is_ok() {
            (self.wake)();
        }
    }

    /// Output, as a program's standard output (ANSI colours kept).
    pub fn out(&self, text: &str) {
        self.send(Chunk::Out(text.as_bytes().to_vec()));
    }

    /// An error, red.
    pub fn err(&self, text: &str) {
        self.send(Chunk::Err(text.as_bytes().to_vec()));
    }

    /// The IDE's own words, grey.
    pub fn system(&self, text: &str) {
        self.send(Chunk::System(text.to_string()));
    }

    /// Text highlighted as a file of extension `ext` is (a body).
    pub fn styled(&self, text: &str, ext: &str) {
        self.send(Chunk::Styled(text.to_string(), ext.to_string()));
    }

    /// A link: a click gives `target` to the IDE (`open:<path>`).
    pub fn link(&self, text: &str, target: &str) {
        self.send(Chunk::Link(text.to_string(), target.to_string()));
    }

    /// Edit `path` (its editor's text if open) with what `f` works out.
    pub fn edit(
        &self,
        path: PathBuf,
        f: impl Fn(&str) -> Option<(Range<usize>, String)> + Send + Sync + 'static,
    ) {
        self.send(Chunk::Edit(path, TextEdit(Arc::new(f))));
    }

    /// Stop was asked for.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Acquire)
    }

    /// A flag that turns on when Stop is asked for (for a call that can
    /// look while it waits).
    pub fn cancel_flag(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.cancel.clone()
    }
}

/// A running program on pipes.
pub struct Program {
    stdin: Option<std::process::ChildStdin>,
    #[cfg_attr(not(unix), allow(dead_code))]
    pid: u32,
    chunks: Receiver<Chunk>,
    /// It has exited.
    pub exited: bool,
    /// A task's (D-801): set by Stop.
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// Called (on a reader thread) when output arrives.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

fn pump(mut from: impl std::io::Read, tx: Sender<Chunk>, wake: Wake, err: bool) {
    let mut buf = [0u8; 16384];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let bytes = buf[..n].to_vec();
                let c = if err {
                    Chunk::Err(bytes)
                } else {
                    Chunk::Out(bytes)
                };
                if tx.send(c).is_err() {
                    break;
                }
                wake();
            }
        }
    }
}

impl Program {
    /// Start `cmd` (its environment added), in its own process group so
    /// Stop reaches what it starts.
    pub fn spawn(cmd: &RunConfig, wake: Wake) -> std::io::Result<Self> {
        use std::process::{Command, Stdio};
        let mut c = Command::new(&cmd.program);
        c.args(&cmd.args)
            .current_dir(&cmd.cwd)
            .env("TERM_PROGRAM", "OxIDE")
            .envs(cmd.env.iter().cloned())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its input from a file (D-638: "Redirect input from"), else
        // typed in the console.
        match &cmd.input {
            Some(path) => {
                c.stdin(std::fs::File::open(path).map_err(|e| {
                    std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
                })?)
            }
            None => c.stdin(Stdio::piped()),
        };
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut child = c.spawn()?;
        let (tx, chunks) = channel();
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        let readers = [
            {
                let (tx, w) = (tx.clone(), wake.clone());
                std::thread::Builder::new()
                    .name("run-stdout".into())
                    .spawn(move || pump(out, tx, w, false))?
            },
            {
                let (tx, w) = (tx.clone(), wake.clone());
                std::thread::Builder::new()
                    .name("run-stderr".into())
                    .spawn(move || pump(err, tx, w, true))?
            },
        ];
        let pid = child.id();
        let stdin = child.stdin.take();
        let w = wake.clone();
        // The exit, once all output is in.
        std::thread::Builder::new()
            .name("run-wait".into())
            .spawn(move || {
                for r in readers {
                    let _ = r.join();
                }
                let code = child.wait().ok().and_then(|s| {
                    #[cfg(unix)]
                    {
                        use std::os::unix::process::ExitStatusExt;
                        s.code().or(s.signal().map(|n| 128 + n))
                    }
                    #[cfg(not(unix))]
                    {
                        s.code()
                    }
                });
                let _ = tx.send(Chunk::Exit(code));
                w();
            })?;
        Ok(Self {
            stdin,
            pid,
            chunks,
            exited: false,
            cancel: None,
        })
    }

    /// Run `task` on a thread of its own (D-801): its output arrives as
    /// a program's does, and Stop asks it to end (it's no process).
    pub fn task(task: &RunTask, wake: Wake) -> std::io::Result<Self> {
        let (tx, chunks) = channel();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let out = TaskOut {
            tx,
            wake,
            cancel: cancel.clone(),
        };
        let f = task.0.clone();
        std::thread::Builder::new()
            .name("run-task".into())
            .spawn(move || {
                let code = f(&out);
                let code = if out.cancelled() { None } else { code };
                out.send(Chunk::Exit(code));
            })?;
        Ok(Self {
            stdin: None,
            pid: 0,
            chunks,
            exited: false,
            cancel: Some(cancel),
        })
    }

    /// Whether it's a task, not a process.
    pub fn is_task(&self) -> bool {
        self.cancel.is_some()
    }

    /// What arrived since the last call.
    pub fn poll(&mut self) -> Vec<Chunk> {
        let v: Vec<Chunk> = self.chunks.try_iter().collect();
        if v.iter().any(|c| matches!(c, Chunk::Exit(_))) {
            self.exited = true;
        }
        v
    }

    /// Send a typed line to its input.
    pub fn send_line(&mut self, line: &str) {
        if let Some(w) = self.stdin.as_mut() {
            use std::io::Write;
            let _ = w
                .write_all(format!("{line}\n").as_bytes())
                .and_then(|_| w.flush());
        }
    }

    /// End its input (⌃D).
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    #[cfg(unix)]
    fn signal(&self, sig: i32) {
        if let Some(c) = &self.cancel {
            c.store(true, std::sync::atomic::Ordering::Release);
            return;
        }
        if !self.exited {
            // SAFETY: kill only sends a signal to the group we started.
            unsafe {
                libc::kill(-(self.pid as i32), sig);
            }
        }
    }

    /// Ask it to stop: SIGINT to its process group, as ⌃C would (Windows:
    /// not yet).
    pub fn interrupt(&self) {
        if let Some(c) = &self.cancel {
            c.store(true, std::sync::atomic::Ordering::Release);
        }
        #[cfg(unix)]
        self.signal(libc::SIGINT);
    }

    /// End it at once (S19: a second Stop): SIGKILL to its group.
    pub fn kill(&self) {
        if let Some(c) = &self.cancel {
            c.store(true, std::sync::atomic::Ordering::Release);
        }
        #[cfg(unix)]
        self.signal(libc::SIGKILL);
    }

    /// End it and what it started (SIGTERM to its group).
    pub fn terminate(&self) {
        if let Some(c) = &self.cancel {
            c.store(true, std::sync::atomic::Ordering::Release);
        }
        #[cfg(unix)]
        self.signal(libc::SIGTERM);
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.terminate();
    }
}

// ── The document ────────────────────────────────────────────────────────

/// What a piece of console text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Out,
    Err,
    /// The command line, first.
    Command,
    /// What the user typed.
    Input,
    /// The IDE's own lines ("Process finished…").
    System,
}

/// Standard error: a light red, sampled from the maintainer's reference (D-183).
pub const RED: oxide_ui::theme::Token = oxide_ui::theme::CONSOLE_RED;
pub const GREY: oxide_ui::theme::Token = oxide_ui::theme::CONSOLE_GREY;
pub const GREEN: oxide_ui::theme::Token = oxide_ui::theme::CONSOLE_GREEN;
const LINK: oxide_ui::theme::Token = oxide_ui::theme::CONSOLE_LINK;

/// The oldest lines go beyond this many.
pub const MAX_LINES: usize = 50_000;

/// The ANSI colours (normal, then bright), the theme's `[console]`
/// (IntelliJ's console's).
const ANSI: [oxide_ui::theme::Token; 16] = oxide_ui::theme::CONSOLE_ANSI;

/// A run's style: kept as a theme colour, so output already shown follows a
/// theme switch (D-339).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Style {
    color: Paint,
    bold: bool,
    italic: bool,
}

impl Style {
    fn span(self) -> SpanStyle {
        SpanStyle {
            color: self.color.get(),
            bold: self.bold,
            italic: self.italic,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Sgr {
    fg: Option<Paint>,
    bold: bool,
    italic: bool,
}

impl Sgr {
    fn apply(&mut self, params: &str) {
        let codes: Vec<u32> = if params.is_empty() {
            vec![0]
        } else {
            params.split(';').filter_map(|p| p.parse().ok()).collect()
        };
        let mut i = 0;
        while i < codes.len() {
            match codes[i] {
                0 => *self = Sgr::default(),
                1 => self.bold = true,
                3 => self.italic = true,
                22 => self.bold = false,
                23 => self.italic = false,
                39 => self.fg = None,
                c @ 30..=37 => self.fg = Some(ANSI[(c - 30) as usize].into()),
                c @ 90..=97 => self.fg = Some(ANSI[(c - 90 + 8) as usize].into()),
                38 if codes.get(i + 1) == Some(&5) => {
                    if let Some(&n) = codes.get(i + 2) {
                        self.fg = (n < 16).then(|| ANSI[n as usize].into());
                    }
                    i += 2;
                }
                38 if codes.get(i + 1) == Some(&2) => {
                    if let (Some(&r), Some(&g), Some(&b)) =
                        (codes.get(i + 2), codes.get(i + 3), codes.get(i + 4))
                    {
                        self.fg = Some(Paint::Fixed(Color::hex((r << 16) | (g << 8) | b)));
                    }
                    i += 4;
                }
                _ => {}
            }
            i += 1;
        }
    }
}

/// The console's text and styles.
#[derive(Default)]
pub struct ConsoleDoc {
    pub lines: Vec<String>,
    /// Per line: byte ranges and their styles.
    spans: Vec<Vec<(Range<usize>, Style)>>,
    /// The first line changed since `take_change` (`None`: nothing).
    dirty_from: Option<usize>,
    /// Lines dropped from the front since `take_change`.
    dropped: usize,
    /// A `\r` was seen: the next text rewrites the line.
    pending_cr: bool,
    /// Per stream: an escape sequence cut by a chunk's end, and the
    /// program's SGR state.
    escape: HashMap<u8, String>,
    sgr: HashMap<u8, Sgr>,
    /// Bytes of the line being typed (at the end of the last line).
    input: usize,
    /// The IDE's own links (D-632: a failed comparison's `<Click to see
    /// difference>`): line, byte range, and what the link is for.
    hyperlinks: Vec<(usize, Range<usize>, String)>,
    /// Highlighted text (D-801, a response's body), styled again when
    /// the theme changes.
    regions: Vec<Region>,
    next_region: u64,
}

/// A run of highlighted lines.
struct Region {
    id: u64,
    first: usize,
    ext: String,
    text: String,
    /// Its highlighting worked out on a worker (D-838): kept, so a theme
    /// change only maps it to colours again. `None` while it's being
    /// worked out (shown plain meanwhile), or styled at once by a styler.
    layers: Option<std::sync::Arc<Vec<oxide_syntax::Layer>>>,
    pending: bool,
}

/// Highlights text as a file of an extension's: each line's byte ranges
/// and styles (the workbench's grammars, `Syntax::code_styler`).
pub type Styler = oxide_ui::kit::widgets::CodeStyler;

/// Works out text's highlighting as a file of an extension's, on any
/// thread (D-838): its layers, mapped to the theme's colours on the UI
/// thread (`Syntax::highlighter`).
pub type Highlighter = Arc<dyn Fn(&str, &str) -> Vec<oxide_syntax::Layer> + Send + Sync>;

fn style_for(kind: Kind, sgr: Sgr) -> Style {
    let (color, italic) = match kind {
        Kind::Err => (RED.into(), false),
        Kind::Command => (GREY.into(), true),
        Kind::Input => (GREEN.into(), false),
        Kind::System => (GREY.into(), false),
        Kind::Out => (sgr.fg.unwrap_or(oxide_ui::theme::TEXT.into()), false),
    };
    Style {
        color,
        bold: sgr.bold,
        italic: italic || sgr.italic,
    }
}

impl ConsoleDoc {
    fn last(&mut self) -> usize {
        if self.lines.is_empty() {
            self.lines.push(String::new());
            self.spans.push(Vec::new());
        }
        self.lines.len() - 1
    }

    fn touch(&mut self, line: usize) {
        self.dirty_from = Some(self.dirty_from.map_or(line, |d| d.min(line)));
    }

    /// Text on the last line, styled (runs of the same style merge).
    fn put(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let l = self.last();
        if self.pending_cr {
            // A carriage return: the line is rewritten.
            self.pending_cr = false;
            self.lines[l].clear();
            self.spans[l].clear();
        }
        let start = self.lines[l].len();
        self.lines[l].push_str(text);
        let end = self.lines[l].len();
        match self.spans[l].last_mut() {
            Some((r, s)) if r.end == start && *s == style => r.end = end,
            _ => self.spans[l].push((start..end, style)),
        }
        self.touch(l);
    }

    fn newline(&mut self) {
        let l = self.last();
        self.pending_cr = false;
        self.touch(l);
        self.lines.push(String::new());
        self.spans.push(Vec::new());
        self.touch(l + 1);
    }

    /// Plain text of a kind (no escape sequences in it).
    pub fn write(&mut self, text: &str, kind: Kind) {
        self.write_bytes(text.as_bytes(), kind);
    }

    /// Output as it arrives: ANSI SGR applied, other escapes dropped (an
    /// escape cut at the chunk's end waits for the next), `\r` rewrites
    /// the line.
    pub fn write_bytes(&mut self, bytes: &[u8], kind: Kind) {
        let stream = kind as u8;
        let mut text = self.escape.remove(&stream).unwrap_or_default();
        text.push_str(&String::from_utf8_lossy(bytes));
        let mut sgr = self.sgr.get(&stream).copied().unwrap_or_default();
        let mut run = String::new();
        let mut chars = text.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            match c {
                '\x1b' => {
                    // An escape: CSI (`ESC [ … final`) or a two-byte one.
                    let rest = &text[i..];
                    let Some(len) = escape_len(rest) else {
                        self.escape.insert(stream, rest.to_string());
                        break;
                    };
                    let seq = &rest[..len];
                    if let Some(p) = seq.strip_prefix("\x1b[").and_then(|s| s.strip_suffix('m')) {
                        self.put(&std::mem::take(&mut run), style_for(kind, sgr));
                        sgr.apply(p);
                    }
                    for _ in 1..seq.chars().count() {
                        chars.next();
                    }
                }
                '\n' => {
                    self.put(&std::mem::take(&mut run), style_for(kind, sgr));
                    self.newline();
                }
                '\r' => {
                    self.put(&std::mem::take(&mut run), style_for(kind, sgr));
                    if chars.peek().is_none_or(|&(_, n)| n != '\n') {
                        self.pending_cr = true;
                    }
                }
                c if c < ' ' && c != '\t' => {}
                c => run.push(c),
            }
        }
        self.put(&run, style_for(kind, sgr));
        self.sgr.insert(stream, sgr);
        self.input = 0;
        // The oldest lines go.
        if self.lines.len() > MAX_LINES {
            let n = self.lines.len() - MAX_LINES;
            self.lines.drain(..n);
            self.spans.drain(..n);
            self.hyperlinks.retain_mut(|(l, _, _)| {
                let keep = *l >= n;
                *l = l.saturating_sub(n);
                keep
            });
            self.regions.retain_mut(|r| {
                let keep = r.first >= n;
                r.first = r.first.saturating_sub(n);
                keep
            });
            self.dropped += n;
            self.dirty_from = self.dirty_from.map(|d| d.saturating_sub(n));
        }
    }

    /// A link of the IDE's own at the end (D-632): `text` in the link
    /// style; a click on it gives `target` back (`hyperlink_at`).
    pub fn write_hyperlink(&mut self, text: &str, target: &str) {
        let l = self.last();
        let start = self.lines[l].len();
        self.write(text, Kind::System);
        let l2 = self.last();
        if l2 == l {
            let end = self.lines[l].len();
            self.hyperlinks.push((l, start..end, target.to_string()));
        }
    }

    /// `text` highlighted as a file of extension `ext` is (D-801), from a
    /// new line; plain without a styler or a grammar for it.
    pub fn write_styled(&mut self, text: &str, ext: &str, styler: Option<&Styler>) {
        if self.lines.last().is_some_and(|l| !l.is_empty()) {
            self.newline();
        }
        let first = self.last();
        let spans = styler.map(|s| s(ext, text)).unwrap_or_default();
        let plain = style_for(Kind::Out, Sgr::default());
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.newline();
            }
            self.put_spans(line, spans.get(i).map_or(&[][..], Vec::as_slice), plain);
        }
        self.next_region += 1;
        self.regions.push(Region {
            id: self.next_region,
            first,
            ext: ext.to_string(),
            text: text.to_string(),
            layers: None,
            pending: false,
        });
    }

    /// `text`, to be highlighted as a file of extension `ext` is, from a
    /// new line: plain now, its colours when [`apply_layers`] gives its
    /// highlighting (worked out off the UI thread, D-838). Gives the
    /// region's id.
    ///
    /// [`apply_layers`]: Self::apply_layers
    pub fn write_styled_later(&mut self, text: &str, ext: &str) -> u64 {
        if self.lines.last().is_some_and(|l| !l.is_empty()) {
            self.newline();
        }
        let first = self.last();
        let plain = style_for(Kind::Out, Sgr::default());
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.newline();
            }
            self.put(line, plain);
        }
        self.next_region += 1;
        self.regions.push(Region {
            id: self.next_region,
            first,
            ext: ext.to_string(),
            text: text.to_string(),
            layers: None,
            pending: true,
        });
        self.next_region
    }

    /// Region `id`'s highlighting arrived: its lines take its colours (if
    /// they're still there).
    pub fn apply_layers(&mut self, id: u64, layers: Vec<oxide_syntax::Layer>) {
        let Some(i) = self.regions.iter().position(|r| r.id == id) else {
            return;
        };
        self.regions[i].layers = Some(std::sync::Arc::new(layers));
        self.regions[i].pending = false;
        self.style_region(i);
    }

    /// A region's lines styled from its layers, in the current theme.
    fn style_region(&mut self, i: usize) {
        let Some(layers) = self.regions[i].layers.clone() else {
            return;
        };
        let first = self.regions[i].first;
        let text = std::mem::take(&mut self.regions[i].text);
        let n = text.split('\n').count();
        let styles = crate::syntax_theme::layer_styles((*layers).clone(), n);
        let spans: Vec<Vec<(Range<usize>, SpanStyle)>> = styles
            .into_iter()
            .map(|line| line.into_iter().map(|(r, h)| (r, h.span_style())).collect())
            .collect();
        self.set_region_spans(first, &text, &spans);
        self.regions[i].text = text;
    }

    /// Lines from `first` (as long as they still hold `text`'s) take
    /// `spans`, the rest plain.
    fn set_region_spans(
        &mut self,
        first: usize,
        text: &str,
        spans: &[Vec<(Range<usize>, SpanStyle)>],
    ) {
        let plain = style_for(Kind::Out, Sgr::default());
        for (i, line) in text.split('\n').enumerate() {
            let l = first + i;
            if l >= self.lines.len() || self.lines[l] != line {
                break;
            }
            let mut seg: Vec<(Range<usize>, Style)> = Vec::new();
            let mut at = 0;
            for (r, s) in spans.get(i).map_or(&[][..], Vec::as_slice) {
                if r.start < at || r.end > line.len() || r.start >= r.end {
                    continue;
                }
                if at < r.start {
                    seg.push((at..r.start, plain));
                }
                seg.push((
                    r.clone(),
                    Style {
                        color: Paint::Fixed(s.color),
                        bold: s.bold,
                        italic: s.italic,
                    },
                ));
                at = r.end;
            }
            if at < line.len() {
                seg.push((at..line.len(), plain));
            }
            self.spans[l] = seg;
            self.touch(l);
        }
    }

    /// A line's text with its highlighted ranges, the rest `plain`.
    fn put_spans(&mut self, line: &str, spans: &[(Range<usize>, SpanStyle)], plain: Style) {
        let mut at = 0;
        for (r, s) in spans {
            if r.start < at || r.end > line.len() || r.start >= r.end {
                continue;
            }
            self.put(&line[at..r.start], plain);
            self.put(
                &line[r.clone()],
                Style {
                    color: Paint::Fixed(s.color),
                    bold: s.bold,
                    italic: s.italic,
                },
            );
            at = r.end;
        }
        self.put(&line[at..], plain);
    }

    /// Highlight the highlighted regions again (the theme changed): those
    /// worked out on a worker from their kept layers (no parse), others
    /// by `styler`; those still being worked out get the theme when they
    /// arrive.
    pub fn restyle(&mut self, styler: &Styler) {
        for i in 0..self.regions.len() {
            if self.regions[i].pending {
                continue;
            }
            if self.regions[i].layers.is_some() {
                self.style_region(i);
                continue;
            }
            let (first, text) = (
                self.regions[i].first,
                std::mem::take(&mut self.regions[i].text),
            );
            let spans = styler(&self.regions[i].ext, &text);
            self.set_region_spans(first, &text, &spans);
            self.regions[i].text = text;
        }
    }

    /// Line `line`'s styled runs and their colours (tests, and anyone
    /// reading what's shown).
    pub fn line_colors(&self, line: usize) -> Vec<(Range<usize>, Color)> {
        self.spans
            .get(line)
            .map(|s| {
                s.iter()
                    .map(|(r, st)| (r.clone(), st.color.get()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether anything in it is highlighted.
    pub fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    /// The IDE's own link at char `col` of line `line`, if any.
    pub fn hyperlink_at(&self, line: usize, col: usize) -> Option<&str> {
        let text = self.lines.get(line)?;
        let byte = text.char_indices().nth(col).map_or(text.len(), |(b, _)| b);
        self.hyperlinks
            .iter()
            .find(|(l, r, _)| *l == line && r.contains(&byte))
            .map(|(_, _, t)| t.as_str())
    }

    /// A typed character (green, at the end) and Backspace.
    pub fn type_text(&mut self, text: &str) {
        self.put(text, style_for(Kind::Input, Sgr::default()));
        self.input += text.len();
    }

    pub fn backspace(&mut self) -> bool {
        if self.input == 0 {
            return false;
        }
        let l = self.last();
        let line = &mut self.lines[l];
        if let Some(c) = line.pop() {
            self.input -= c.len_utf8();
            let end = line.len();
            let spans = &mut self.spans[l];
            spans.retain(|(r, _)| r.start < end);
            if let Some((r, _)) = spans.last_mut() {
                r.end = r.end.min(end);
            }
            self.touch(l);
        }
        true
    }

    /// The typed line (sent on Return): its text, and a new line.
    pub fn take_input(&mut self) -> String {
        let l = self.last();
        let line = &self.lines[l];
        let typed = line[line.len() - self.input.min(line.len())..].to_string();
        self.input = 0;
        self.newline();
        typed
    }

    pub fn clear(&mut self) {
        let dropped = self.lines.len();
        *self = Self::default();
        self.dropped = dropped;
        self.dirty_from = Some(0);
    }

    /// Everything changed, nothing dropped: for an editor that's new to
    /// the document (D-896: a log shown again).
    pub fn mark_all_changed(&mut self) {
        self.dirty_from = Some(0);
        self.dropped = 0;
    }

    /// What changed since the last call: lines dropped from the front,
    /// and the first changed line (all after it to be replaced).
    pub fn take_change(&mut self) -> Option<(usize, usize)> {
        let d = self.dirty_from.take()?;
        let dropped = std::mem::take(&mut self.dropped);
        Some((dropped, d))
    }

    /// The text from line `from` on, as the editor holds it.
    pub fn text_from(&self, from: usize) -> String {
        self.lines
            .get(from..)
            .map(|l| l.join("\n"))
            .unwrap_or_default()
    }
}

/// The length of the escape sequence at the start of `s`, if complete.
fn escape_len(s: &str) -> Option<usize> {
    let mut it = s.char_indices().skip(1);
    let (_, c) = it.next()?;
    if c != '[' {
        return Some(1 + c.len_utf8());
    }
    for (i, c) in it {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            return Some(i + 1);
        }
    }
    None
}

/// The editor's styles from the console's, links underlined.
pub struct ConsoleStyles {
    pub doc: Rc<RefCell<ConsoleDoc>>,
    /// Where relative links resolve (the run's folder).
    pub cwd: PathBuf,
    exists: RefCell<HashMap<String, bool>>,
    /// An external tool's output filters (D-818): their links first.
    pub filters: Vec<crate::external_tools::OutputFilter>,
}

impl ConsoleStyles {
    pub fn new(doc: Rc<RefCell<ConsoleDoc>>, cwd: PathBuf) -> Self {
        Self {
            doc,
            cwd,
            exists: RefCell::default(),
            filters: Vec::new(),
        }
    }

    /// Whether `path` is a file (a folder isn't a link: opening one as
    /// a file fails).
    fn exists(&self, path: &str) -> bool {
        *self
            .exists
            .borrow_mut()
            .entry(path.to_string())
            .or_insert_with(|| self.cwd.join(path).is_file())
    }

    /// The links in a line: their char ranges and targets.
    pub fn links(&self, line: &str) -> Vec<(Range<usize>, LinkTarget)> {
        let chars: Vec<char> = line.chars().collect();
        let mut out: Vec<(Range<usize>, LinkTarget)> = Vec::new();
        // A tool's filters' (D-818), where they match.
        for f in &self.filters {
            for (r, path, line, col) in f.find(line) {
                if !out.iter().any(|(o, _)| o.start < r.end && r.start < o.end) {
                    out.push((r, LinkTarget::File { path, line, col }));
                }
            }
        }
        let taken = out.clone();
        let mut col = 0;
        while col < chars.len() {
            if let Some((r, _)) = taken.iter().find(|(r, _)| r.contains(&col)) {
                col = r.end;
                continue;
            }
            match oxide_terminal::find_link(&chars, col, &|p| self.exists(p)) {
                Some((r, t)) => {
                    col = r.end.max(col + 1);
                    if !taken
                        .iter()
                        .any(|(o, _)| o.start < r.end && r.start < o.end)
                    {
                        out.push((r, t));
                    }
                }
                None => col += 1,
            }
        }
        out.sort_by_key(|(r, _)| r.start);
        out
    }

    /// The link at char `col` of `line`, if any.
    pub fn link_at(&self, line: &str, col: usize) -> Option<LinkTarget> {
        self.links(line)
            .into_iter()
            .find(|(r, _)| r.contains(&col))
            .map(|(_, t)| t)
    }

    pub fn resolve(&self, path: &str) -> PathBuf {
        let p = Path::new(path);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.cwd.join(p)
        }
    }
}

impl LineStyles for ConsoleStyles {
    fn line_styles(
        &self,
        rope: &ropey::Rope,
        rows: Range<usize>,
    ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
        let doc = self.doc.borrow();
        rows.map(|row| {
            let mut spans: Vec<(Range<usize>, SpanStyle)> = doc
                .spans
                .get(row)
                .map(|s| s.iter().map(|(r, s)| (r.clone(), s.span())).collect())
                .unwrap_or_default();
            // Links: underlined, in the link colour.
            let text: String = if row < rope.len_lines() {
                rope.line(row).chars().filter(|c| *c != '\n').collect()
            } else {
                String::new()
            };
            // The IDE's own links (D-632).
            for (l, r, _) in &doc.hyperlinks {
                if *l == row {
                    spans.push((
                        r.clone(),
                        SpanStyle {
                            color: LINK.get(),
                            underline: true,
                            ..Default::default()
                        },
                    ));
                }
            }
            for (r, _) in self.links(&text) {
                let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
                spans.push((
                    byte(r.start)..byte(r.end),
                    SpanStyle {
                        color: LINK.get(),
                        underline: true,
                        ..Default::default()
                    },
                ));
            }
            spans
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task (D-801): run on its thread, its chunks as a program's, its
    /// exit last; Stop sets its flag; highlighted text keeps its styles
    /// and is styled again on a theme change; links and edits arrive.
    /// Stop, then Stop again (S19): a program that ignores ⌃C goes on
    /// after the interrupt and ends at the kill.
    #[cfg(unix)]
    #[test]
    fn a_second_stop_kills_what_ignores_the_first() {
        let cmd = RunConfig {
            name: "stubborn".into(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "trap '' INT; echo ready; while :; do sleep 0.05; done".into(),
            ],
            cwd: std::env::temp_dir(),
            ..Default::default()
        };
        let mut p = Program::spawn(&cmd, Arc::new(|| {})).unwrap();
        let until = |p: &mut Program, f: &dyn Fn(&Chunk) -> bool, ms: u64| {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                if p.poll().iter().any(f) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        let ready = |c: &Chunk| matches!(c, Chunk::Out(b) if b.starts_with(b"ready"));
        assert!(until(&mut p, &ready, 5000));
        let exit = |c: &Chunk| matches!(c, Chunk::Exit(_));
        p.interrupt();
        assert!(!until(&mut p, &exit, 400), "still going after ⌃C");
        p.kill();
        assert!(until(&mut p, &exit, 5000), "killed");
    }

    #[test]
    fn tasks_run_in_process_with_styled_output() {
        let task = RunTask::new(|out| {
            out.system("GET x\n");
            out.styled("{\"a\": 1}", "json");
            out.link("> f.json", "open:/tmp/f.json");
            out.edit(PathBuf::from("/tmp/a.http"), |_| Some((0..0, "x".into())));
            while !out.cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Some(0)
        });
        let mut p = Program::task(&task, Arc::new(|| {})).unwrap();
        assert!(p.is_task());
        let mut got = Vec::new();
        let start = std::time::Instant::now();
        while got.len() < 4 && start.elapsed().as_secs() < 5 {
            got.extend(p.poll());
        }
        assert_eq!(got[0], Chunk::System("GET x\n".into()));
        assert_eq!(got[1], Chunk::Styled("{\"a\": 1}".into(), "json".into()));
        assert_eq!(
            got[2],
            Chunk::Link("> f.json".into(), "open:/tmp/f.json".into())
        );
        assert!(matches!(&got[3], Chunk::Edit(p, _) if p == Path::new("/tmp/a.http")));
        p.terminate();
        let mut exit = None;
        while exit.is_none() && start.elapsed().as_secs() < 5 {
            exit = p.poll().into_iter().find(|c| matches!(c, Chunk::Exit(_)));
        }
        assert_eq!(exit, Some(Chunk::Exit(None)), "stopped");
        // Styled text: its spans, the rest plain; restyled in place.
        let styler: Styler = std::rc::Rc::new(|_: &str, text: &str| {
            text.split('\n')
                .map(|l| {
                    if l.is_empty() {
                        Vec::new()
                    } else {
                        vec![(
                            0..1,
                            SpanStyle {
                                color: Color::hex(0x123456),
                                ..Default::default()
                            },
                        )]
                    }
                })
                .collect()
        });
        let mut doc = ConsoleDoc::default();
        doc.write("before", Kind::System);
        doc.write_styled("ab\ncd", "json", Some(&styler));
        assert_eq!(doc.lines, ["before", "ab", "cd"]);
        assert_eq!(doc.spans[1][0].1.color, Paint::Fixed(Color::hex(0x123456)));
        assert_eq!(doc.spans[1][1].0, 1..2);
        assert!(doc.has_regions());
        let other: Styler = std::rc::Rc::new(|_: &str, text: &str| {
            text.split('\n')
                .map(|_| {
                    vec![(
                        1..2,
                        SpanStyle {
                            color: Color::hex(0x654321),
                            ..Default::default()
                        },
                    )]
                })
                .collect()
        });
        doc.restyle(&other);
        assert_eq!(doc.spans[2][1].1.color, Paint::Fixed(Color::hex(0x654321)));
        assert_eq!(doc.spans[2][0].0, 0..1);
        doc.write_hyperlink("open it", "open:/x");
        assert_eq!(doc.hyperlink_at(2, 3), Some("open:/x"));
    }

    fn colors(doc: &ConsoleDoc, line: usize) -> Vec<(String, Color)> {
        doc.spans[line]
            .iter()
            .map(|(r, s)| (doc.lines[line][r.clone()].to_string(), s.color.get()))
            .collect()
    }

    /// An external tool's output filter (D-818) makes its own links,
    /// where the usual ones would read the text differently; the usual
    /// ones stay elsewhere.
    #[test]
    fn a_tools_filters_make_links() {
        let mut st = ConsoleStyles::new(Rc::default(), PathBuf::from("/nowhere"));
        st.filters = vec![
            crate::external_tools::OutputFilter::compile("in $FILE_PATH$ at line $LINE$").unwrap(),
        ];
        let links = st.links("error in /p/a b.txt at line 7, see https://x.org");
        assert_eq!(links.len(), 2, "{links:?}");
        assert_eq!(
            links[0].1,
            LinkTarget::File {
                path: "/p/a b.txt".into(),
                line: Some(7),
                col: None
            }
        );
        assert_eq!(links[0].0, 9.."error in /p/a b.txt at line 7".len());
        assert_eq!(links[1].1, LinkTarget::Url("https://x.org".into()));
    }

    #[test]
    fn output_is_styled_by_stream_and_ansi_and_carriage_returns_rewrite() {
        let mut d = ConsoleDoc::default();
        d.write("tool run\n", Kind::Command);
        d.write_bytes(b"   Compiling app\n", Kind::Err);
        d.write_bytes(b"plain \x1b[32mgreen\x1b[0m done\x1b[K\n", Kind::Out);
        // An escape cut at the chunk's end waits for the rest.
        d.write_bytes(b"a\x1b[3", Kind::Out);
        d.write_bytes(b"1mred\x1b[0m\n", Kind::Out);
        d.write_bytes(b"10%\r50%\r100%\n", Kind::Out);
        assert_eq!(
            d.lines,
            [
                "tool run",
                "   Compiling app",
                "plain green done",
                "ared",
                "100%",
                ""
            ]
        );
        assert!(d.spans[0][0].1.italic, "the command line is italic");
        assert_eq!(colors(&d, 1)[0].1, RED.get());
        let c = colors(&d, 2);
        assert_eq!(c[1], ("green".into(), ANSI[2].get()));
        assert_eq!(c[2].1, oxide_ui::theme::TEXT.get());
        assert_eq!(colors(&d, 3)[1], ("red".into(), ANSI[1].get()));
        assert_eq!(d.take_change(), Some((0, 0)));
        assert_eq!(d.take_change(), None);
    }

    #[test]
    fn typing_edits_the_input_and_the_document_caps() {
        let mut d = ConsoleDoc::default();
        d.write("name? ", Kind::Out);
        d.type_text("bob");
        d.type_text("x");
        assert!(d.backspace());
        assert_eq!(d.take_input(), "bob");
        assert_eq!(d.lines, ["name? bob", ""]);
        assert!(!d.backspace(), "only what was typed");
        let _ = d.take_change();
        for i in 0..MAX_LINES + 5 {
            d.write(&format!("{i}\n"), Kind::Out);
        }
        assert_eq!(d.lines.len(), MAX_LINES);
        let (dropped, _) = d.take_change().unwrap();
        // Two lines before, MAX_LINES + 5 more: seven over.
        assert_eq!(dropped, 7, "the oldest lines go");
    }

    #[test]
    fn links_are_found_and_resolved_against_the_run_folder() {
        let dir = std::env::temp_dir().join(format!("oxide-console-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        let s = ConsoleStyles::new(Rc::default(), dir.clone());
        let line = "error at src/main.rs:12:5 and src/nope.rs:3";
        let links = s.links(line);
        assert_eq!(links.len(), 1, "only files that exist");
        assert!(matches!(
            s.link_at(line, 12),
            Some(LinkTarget::File { line: Some(12), .. })
        ));
        assert_eq!(s.resolve("src/main.rs"), dir.join("src/main.rs"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_sends_output_errors_and_its_exit() {
        let wake: Wake = Arc::new(|| {});
        let cmd = RunConfig {
            name: "t".into(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "read x; echo out-$x; echo err >&2; exit 3".into(),
            ],
            cwd: std::env::temp_dir(),
            env: vec![],
            ..Default::default()
        };
        let mut p = Program::spawn(&cmd, wake).unwrap();
        p.send_line("hi");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut got = Vec::new();
        while !p.exited {
            assert!(std::time::Instant::now() < deadline);
            got.extend(p.poll());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(got.contains(&Chunk::Out(b"out-hi\n".to_vec())));
        assert!(got.contains(&Chunk::Err(b"err\n".to_vec())));
        assert_eq!(got.last(), Some(&Chunk::Exit(Some(3))));
    }
}
