//! The terminal (D-129): a shell in a pseudo-terminal, drawn by a kit
//! widget with OxIDE's renderer.
//!
//! [`Session`] owns the model: alacritty_terminal's VT parser, grid and
//! scrollback (`Term`), its pty (the user's shell, as a login shell) and
//! its I/O thread, which parses output into the grid and wakes the UI.
//! [`TerminalView`] draws the grid row by row in the editor's monospace font
//! on its pixel grid (D-102), repaints only the rows the terminal reports
//! damaged, and turns keys and actions into the bytes a terminal sends.
//!
//! Like the editor, the view never waits on the shell: input is queued to
//! the I/O thread, and output arrives as a wake (`TerminalView::poll`).

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::event::{Event as TermEvent, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermDamage, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb};
use oxide_render::{Color, Quad, Rect, ShapedLine, SpanStyle, TextStyle};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, actions};
use oxide_ui::theme;
use winit::event::Ime;
use winit::keyboard::{Key, NamedKey};

/// The editor's font first; then the Nerd Fonts prompts such as
/// powerlevel10k use for their icons (when installed), so their glyphs
/// fall back there rather than to boxes.
const FONT: &str =
    "JetBrains Mono, MesloLGS NF, Symbols Nerd Font Mono, Hack Nerd Font Mono, Menlo, monospace";

/// Padding around the grid, logical px.
const PAD: f32 = 6.0;
/// Lines of scrollback.
const HISTORY: usize = 10_000;

/// The grid's size, for alacritty_terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Forwards the terminal's events to the UI thread and wakes it.
#[derive(Clone)]
struct Listener {
    tx: Sender<TermEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        if self.tx.send(event).is_ok() {
            (self.wake)();
        }
    }
}

/// How a session talks to its process.
enum Io {
    /// A pseudo-terminal (shells, D-129).
    Pty(Notifier),
    /// Pipes (run configurations, D-176): standard output and error read
    /// apart, input edited a line at a time here.
    Pipes(Pipes),
}

struct Pipes {
    stdin: std::sync::Mutex<Option<std::process::ChildStdin>>,
    /// The process (and its process group's) id.
    #[cfg_attr(not(unix), allow(dead_code))]
    pid: u32,
    /// The line being typed (sent on Return).
    line: std::sync::Mutex<Vec<u8>>,
}

/// Standard error's colour in a piped session (IntelliJ's console red).
const STDERR_SGR: &[u8] = b"\x1b[31m";
/// What the user types into a piped session (IntelliJ's console green).
const INPUT_SGR: &str = "\x1b[32m";

/// Copy one of a piped program's streams into the terminal: lines ending
/// in `\n` get a carriage return too (no terminal does that for them),
/// standard error in red.
fn pump(
    mut from: impl std::io::Read,
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    sgr: Option<&'static [u8]>,
) {
    let mut parser: alacritty_terminal::vte::ansi::Processor =
        alacritty_terminal::vte::ansi::Processor::new();
    let mut buf = [0u8; 8192];
    let mut after_cr = false;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let mut out = Vec::with_capacity(n + 16);
        if let Some(c) = sgr {
            out.extend_from_slice(c);
        }
        for &b in &buf[..n] {
            if b == b'\n' && !after_cr {
                out.push(b'\r');
            }
            out.push(b);
            after_cr = b == b'\r';
        }
        if sgr.is_some() {
            out.extend_from_slice(b"\x1b[39m");
        }
        parser.advance(&mut *term.lock(), &out);
        listener.send_event(TermEvent::Wakeup);
    }
}

/// A shell in a pseudo-terminal, or a program on pipes, and the terminal
/// state its output builds.
pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    io: Io,
    events: Receiver<TermEvent>,
    size: Size,
    cell: (u16, u16),
    pub title: String,
    pub exited: bool,
    /// The process's exit code, once it has exited (`None` if killed by a
    /// signal, or not yet).
    pub exit_code: Option<i32>,
    /// The folder the shell started in (relative file links resolve here).
    pub cwd: std::path::PathBuf,
    /// The pty (a duplicate of its descriptor) and the shell's process id,
    /// to tell whether a command runs in the foreground.
    #[cfg(unix)]
    foreground: Option<(std::fs::File, i32)>,
}

impl Session {
    /// Start the user's shell (`$SHELL`, as a login shell, like IntelliJ)
    /// in `cwd`. `wake` is called on the I/O thread when there's output.
    pub fn spawn(cwd: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let shell = default_shell();
        let args = if cfg!(unix) {
            vec!["-l".to_string()]
        } else {
            Vec::new()
        };
        let title = Path::new(&shell)
            .file_name()
            .map_or_else(|| shell.clone(), |n| n.to_string_lossy().into_owned());
        Self::spawn_program(cwd, &shell, &args, &[], &title, None, wake)
    }

    /// Run `program` with `args` in `cwd` on a pseudo-terminal (a run
    /// configuration's command, D-142): its output in colour, as in a
    /// terminal. [`Session::exited`] and [`Session::exit_code`] tell when
    /// it's done.
    ///
    /// `banner` is written into the terminal before the program's first
    /// output (e.g. the command line), never after it.
    pub fn spawn_program(
        cwd: &Path,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        title: &str,
        banner: Option<&str>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let mut options = tty::Options {
            working_directory: Some(cwd.to_path_buf()),
            shell: Some(tty::Shell::new(program.to_string(), args.to_vec())),
            ..Default::default()
        };
        options.env.insert("TERM".into(), "xterm-256color".into());
        options.env.insert("COLORTERM".into(), "truecolor".into());
        options.env.insert("TERM_PROGRAM".into(), "OxIDE".into());
        for (k, v) in env {
            options.env.insert(k.clone(), v.clone());
        }
        let size = Size { cols: 80, rows: 24 };
        let cell = (8, 16);
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        #[cfg(unix)]
        let foreground = pty
            .file()
            .try_clone()
            .ok()
            .map(|f| (f, pty.child().id() as i32));
        let (tx, events) = channel();
        let listener = Listener { tx, wake };
        let config = Config {
            scrolling_history: HISTORY,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        if let Some(b) = banner {
            let mut parser: alacritty_terminal::vte::ansi::Processor =
                alacritty_terminal::vte::ansi::Processor::new();
            parser.advance(&mut *term.lock(), b.as_bytes());
        }
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        let title = title.to_string();
        Ok(Self {
            term,
            io: Io::Pty(notifier),
            events,
            size,
            cell,
            title,
            exited: false,
            exit_code: None,
            cwd: cwd.to_path_buf(),
            #[cfg(unix)]
            foreground,
        })
    }

    /// Run `program` on pipes, as IntelliJ's run console does (D-176): its
    /// standard output as it comes, its standard error in red, what's typed
    /// into the view sent a line at a time (⌃C interrupts, ⌃D ends the
    /// input). The program sees no terminal, so it prints plainly.
    /// `banner` comes first (e.g. the command line).
    pub fn spawn_piped(
        cwd: &Path,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        title: &str,
        banner: Option<&str>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .env("TERM_PROGRAM", "OxIDE")
            .envs(env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own process group, so Stop reaches what it starts too.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn()?;
        let size = Size { cols: 80, rows: 24 };
        let cell = (8, 16);
        let (tx, events) = channel();
        let listener = Listener { tx, wake };
        let config = Config {
            scrolling_history: HISTORY,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        // No caret: input is echoed where it's typed.
        let mut parser: alacritty_terminal::vte::ansi::Processor =
            alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut *term.lock(), b"\x1b[?25l");
        if let Some(b) = banner {
            parser.advance(&mut *term.lock(), b.as_bytes());
        }
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let readers = [
            {
                let (t, l) = (term.clone(), listener.clone());
                std::thread::Builder::new()
                    .name("run-stdout".into())
                    .spawn(move || pump(stdout, t, l, None))?
            },
            {
                let (t, l) = (term.clone(), listener.clone());
                std::thread::Builder::new()
                    .name("run-stderr".into())
                    .spawn(move || pump(stderr, t, l, Some(STDERR_SGR)))?
            },
        ];
        let pid = child.id();
        let stdin = child.stdin.take();
        // Exit is reported once all its output is in.
        std::thread::Builder::new()
            .name("run-wait".into())
            .spawn(move || {
                for r in readers {
                    let _ = r.join();
                }
                if let Ok(status) = child.wait() {
                    listener.send_event(TermEvent::ChildExit(status));
                }
            })?;
        Ok(Self {
            term,
            io: Io::Pipes(Pipes {
                stdin: std::sync::Mutex::new(stdin),
                pid,
                line: std::sync::Mutex::new(Vec::new()),
            }),
            events,
            size,
            cell,
            title: title.to_string(),
            exited: false,
            exit_code: None,
            cwd: cwd.to_path_buf(),
            #[cfg(unix)]
            foreground: None,
        })
    }

    /// End a piped program and what it started (SIGTERM to its process
    /// group), e.g. when the IDE quits: unlike a shell on a pty, nothing
    /// hangs up on it. A pty session is left to its hang-up.
    pub fn terminate(&self) {
        #[cfg(unix)]
        if let Io::Pipes(p) = &self.io
            && !self.exited
        {
            // SAFETY: as in `interrupt`.
            unsafe {
                libc::kill(-(p.pid as i32), libc::SIGTERM);
            }
        }
    }

    /// Whether it runs on pipes (a run configuration's console).
    pub fn is_piped(&self) -> bool {
        matches!(self.io, Io::Pipes(_))
    }

    /// Clear the screen and the scrollback (the console's Clear All).
    pub fn clear(&self) {
        self.print("\x1b[H\x1b[2J\x1b[3J");
    }

    /// Find `text` (plain, any case) in the output and select it, scrolled
    /// into view: the match before the selection (`older`), or after it;
    /// without one, the newest. Returns whether there was a match.
    pub fn find(&self, text: &str, older: bool) -> bool {
        use alacritty_terminal::index::Direction;
        use alacritty_terminal::term::search::RegexSearch;
        if text.is_empty() {
            self.term.lock().selection = None;
            return false;
        }
        let escaped: String = text
            .chars()
            .flat_map(|c| {
                let special = "\\.+*?()|[]{}^$#&-~".contains(c);
                special
                    .then_some('\\')
                    .into_iter()
                    .chain(std::iter::once(c))
            })
            .collect();
        let Ok(mut regex) = RegexSearch::new(&format!("(?i){escaped}")) else {
            return false;
        };
        let mut term = self.term.lock();
        let grid = term.grid();
        let (bottom, top) = (
            Point::new(grid.bottommost_line(), grid.last_column()),
            Point::new(grid.topmost_line(), Column(0)),
        );
        let range = term.selection.as_ref().and_then(|s| s.to_range(&term));
        let (origin, side, direction) = match (range, older) {
            (Some(r), true) => (r.start, Side::Left, Direction::Left),
            (Some(r), false) => (r.end, Side::Right, Direction::Right),
            (None, true) => (bottom, Side::Right, Direction::Left),
            (None, false) => (top, Side::Left, Direction::Right),
        };
        // Step off the current match so the next one is found.
        let origin = match (range.is_some(), direction) {
            (true, Direction::Left) => {
                origin.sub(&*term, alacritty_terminal::index::Boundary::None, 1)
            }
            (true, Direction::Right) => {
                origin.add(&*term, alacritty_terminal::index::Boundary::None, 1)
            }
            _ => origin,
        };
        let Some(m) = term.search_next(&mut regex, origin, direction, side, None) else {
            return false;
        };
        let mut sel = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
        sel.update(*m.end(), Side::Right);
        term.selection = Some(sel);
        term.scroll_to_point(*m.start());
        true
    }

    /// Show the latest output (the console's Scroll to the End).
    pub fn scroll_to_end(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    /// A command is running (the pty's foreground process group isn't the
    /// shell's): what a tab's spinner shows (D-131). Always false where
    /// this can't be told.
    pub fn busy(&self) -> bool {
        if self.is_piped() {
            return !self.exited;
        }
        #[cfg(unix)]
        if let Some((file, shell)) = &self.foreground {
            use std::os::fd::AsRawFd;
            // SAFETY: tcgetpgrp only reads the terminal's state through a
            // descriptor we own for as long as the session lives.
            let group = unsafe { libc::tcgetpgrp(file.as_raw_fd()) };
            return !self.exited && group > 0 && group != *shell;
        }
        false
    }

    /// Send bytes to the shell; on pipes, edit the line being typed and
    /// send it on Return.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return;
        }
        match &self.io {
            Io::Pty(n) => n.notify(bytes),
            Io::Pipes(p) => self.type_line(p, &bytes),
        }
    }

    /// Typing into a piped session: echoed in green, Backspace edits,
    /// Return sends the line, ⌃C interrupts, ⌃D ends the input; other
    /// control sequences (arrows…) are dropped.
    fn type_line(&self, p: &Pipes, bytes: &[u8]) {
        if bytes.first() == Some(&0x1b) {
            return;
        }
        let mut echo = String::new();
        let mut line = p.line.lock().expect("line");
        for &b in bytes {
            match b {
                0x03 => {
                    self.interrupt();
                    line.clear();
                }
                0x04 => {
                    p.stdin.lock().expect("stdin").take();
                }
                0x7f | 0x08 => {
                    // One character (its UTF-8 continuation bytes too).
                    while let Some(c) = line.pop() {
                        if c & 0xC0 != 0x80 {
                            echo.push_str("\x08 \x08");
                            break;
                        }
                    }
                }
                b'\r' | b'\n' => {
                    line.push(b'\n');
                    if let Some(w) = p.stdin.lock().expect("stdin").as_mut() {
                        use std::io::Write;
                        let _ = w.write_all(&line).and_then(|_| w.flush());
                    }
                    line.clear();
                    echo.push_str("\r\n");
                }
                b if b < 0x20 && b != b'\t' => {}
                b => {
                    line.push(b);
                    echo.push_str(INPUT_SGR);
                    echo.push_str(&String::from_utf8_lossy(&[b]));
                    echo.push_str("\x1b[39m");
                }
            }
        }
        drop(line);
        if !echo.is_empty() {
            self.print(&echo);
        }
    }

    /// Fit the grid (and the pty) to `cols` × `rows` cells of `cell` px.
    fn resize(&mut self, size: Size, cell: (u16, u16)) {
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.term.lock().resize(size);
        if let Io::Pty(n) = &mut self.io {
            n.on_resize(window_size(size, cell));
        }
    }

    /// Write `text` into the terminal as if the program had printed it
    /// (e.g. "Process finished with exit code 0", D-142).
    pub fn print(&self, text: &str) {
        let mut parser: alacritty_terminal::vte::ansi::Processor =
            alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut *self.term.lock(), text.as_bytes());
    }

    /// Ask the program to stop: ⌃C to its foreground process group (on
    /// pipes, SIGINT to its process group; Windows: not yet).
    pub fn interrupt(&self) {
        match &self.io {
            Io::Pty(n) => n.notify(b"\x03".to_vec()),
            #[cfg(unix)]
            Io::Pipes(p) => {
                // SAFETY: kill only sends a signal to the group we started.
                unsafe {
                    libc::kill(-(p.pid as i32), libc::SIGINT);
                }
            }
            #[cfg(not(unix))]
            Io::Pipes(_) => {}
        }
    }

    /// Handle what the terminal reported. Returns whether its content
    /// changed.
    fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(e) = self.events.try_recv() {
            match e {
                TermEvent::Wakeup => changed = true,
                TermEvent::Title(t) => self.title = t,
                TermEvent::ChildExit(status) => {
                    self.exited = true;
                    // Killed by a signal: 128 + its number, as shells and
                    // IntelliJ report it (⌃C: 130).
                    #[cfg(unix)]
                    let code = {
                        use std::os::unix::process::ExitStatusExt;
                        status.code().or(status.signal().map(|n| 128 + n))
                    };
                    #[cfg(not(unix))]
                    let code = status.code();
                    self.exit_code = code;
                    changed = true;
                }
                TermEvent::Exit => self.exited = true,
                // A terminal's answers to queries; a piped program asked none.
                TermEvent::PtyWrite(s) if !self.is_piped() => self.write(s.into_bytes()),
                _ => {}
            }
        }
        changed
    }
}

impl Drop for Session {
    /// Stop the I/O thread; dropping the pty hangs up on the shell. A piped
    /// program still running is terminated (with its process group).
    fn drop(&mut self) {
        match &self.io {
            Io::Pty(n) => {
                let _ = n.0.send(Msg::Shutdown);
            }
            #[cfg(unix)]
            Io::Pipes(p) if !self.exited => {
                // SAFETY: as in `interrupt`.
                unsafe {
                    libc::kill(-(p.pid as i32), libc::SIGTERM);
                }
            }
            Io::Pipes(_) => {}
        }
    }
}

fn window_size(size: Size, cell: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.rows as u16,
        num_cols: size.cols as u16,
        cell_width: cell.0,
        cell_height: cell.1,
    }
}

/// `$SHELL`, else the platform's usual shell.
fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell.exe".into()
            } else if cfg!(target_os = "macos") {
                "/bin/zsh".into()
            } else {
                "/bin/sh".into()
            }
        })
}

/// The 16 ANSI colours, approximating IntelliJ's New UI dark console.
const ANSI: [u32; 16] = [
    0x000000, 0xf0524f, 0x5c962c, 0xa68a0d, 0x3993d4, 0xa771bf, 0x00a3a3, 0x808080, //
    0x595959, 0xff4050, 0x4fc414, 0xe5bf00, 0x1fb0ff, 0xed7eed, 0x00e5e5, 0xffffff,
];
const FOREGROUND: Color = Color::hex(0xbcbec4);

fn rgb(c: Rgb) -> Color {
    Color::rgba(
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        1.0,
    )
}

/// The 256-colour palette: 16 ANSI, a 6×6×6 cube, 24 greys.
fn indexed(i: u8) -> Color {
    match i {
        0..=15 => Color::hex(ANSI[i as usize]),
        16..=231 => {
            let i = i - 16;
            let v = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            rgb(Rgb {
                r: v(i / 36),
                g: v((i / 6) % 6),
                b: v(i % 6),
            })
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            rgb(Rgb { r: g, g, b: g })
        }
    }
}

/// A cell colour as a colour to draw, honouring colours the program set
/// (OSC 4/10/11, in `overrides`). `None`: the default background.
fn resolve(c: AnsiColor, overrides: &alacritty_terminal::term::color::Colors) -> Option<Color> {
    match c {
        AnsiColor::Spec(c) => Some(rgb(c)),
        AnsiColor::Indexed(i) => Some(overrides[i as usize].map_or_else(|| indexed(i), rgb)),
        AnsiColor::Named(n) => {
            if let Some(c) = overrides[n] {
                return Some(rgb(c));
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => Some(FOREGROUND),
                NamedColor::DimForeground => Some(FOREGROUND.with_alpha(0.66)),
                NamedColor::Background => None,
                NamedColor::Cursor => Some(theme::CARET),
                n if (n as usize) < 16 => Some(Color::hex(ANSI[n as usize])),
                n => {
                    // Dim colours: the normal one, fainter.
                    let base = (n as usize).saturating_sub(NamedColor::DimBlack as usize) % 8;
                    Some(Color::hex(ANSI[base]).with_alpha(0.66))
                }
            }
        }
    }
}

/// What a key sends, for keys the keymap doesn't turn into actions:
/// control combinations and the keys without a binding.
fn key_bytes(
    key: &Key,
    ctrl: bool,
    alt: bool,
    text: Option<&str>,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    let csi = |s: &str| format!("\x1b[{s}").into_bytes();
    let ss3 = |c: char| {
        if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let bytes = match key {
        Key::Named(n) => match n {
            NamedKey::Enter => b"\r".to_vec(),
            NamedKey::Backspace => b"\x7f".to_vec(),
            NamedKey::Tab => b"\t".to_vec(),
            NamedKey::Escape => b"\x1b".to_vec(),
            NamedKey::ArrowUp => ss3('A'),
            NamedKey::ArrowDown => ss3('B'),
            NamedKey::ArrowRight => ss3('C'),
            NamedKey::ArrowLeft => ss3('D'),
            NamedKey::Home => ss3('H'),
            NamedKey::End => ss3('F'),
            NamedKey::Delete => csi("3~"),
            NamedKey::PageUp => csi("5~"),
            NamedKey::PageDown => csi("6~"),
            NamedKey::Insert => csi("2~"),
            NamedKey::Space if ctrl => vec![0],
            NamedKey::Space => b" ".to_vec(),
            NamedKey::F1 => b"\x1bOP".to_vec(),
            NamedKey::F2 => b"\x1bOQ".to_vec(),
            NamedKey::F3 => b"\x1bOR".to_vec(),
            NamedKey::F4 => b"\x1bOS".to_vec(),
            NamedKey::F5 => csi("15~"),
            NamedKey::F6 => csi("17~"),
            NamedKey::F7 => csi("18~"),
            NamedKey::F8 => csi("19~"),
            NamedKey::F9 => csi("20~"),
            NamedKey::F10 => csi("21~"),
            NamedKey::F11 => csi("23~"),
            NamedKey::F12 => csi("24~"),
            _ => return None,
        },
        Key::Character(s) if ctrl => {
            // ⌃A–⌃Z, ⌃[ ⌃\ ⌃] ⌃^ ⌃_ and ⌃@.
            let c = s.chars().next()?.to_ascii_lowercase();
            let b = match c {
                'a'..='z' => c as u8 - b'a' + 1,
                '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' => 0x1f,
                _ => return None,
            };
            vec![b]
        }
        Key::Character(_) => text?.as_bytes().to_vec(),
        _ => return None,
    };
    // ⌥ as Meta (Esc prefix), as IntelliJ's terminal does by default for
    // keys that don't type a character.
    Some(if alt && !matches!(key, Key::Character(_)) {
        let mut v = vec![0x1b];
        v.extend(bytes);
        v
    } else {
        bytes
    })
}

/// What a link in the terminal opens (D-135).
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    /// A web (or `file://`) address: opened by the system.
    Url(String),
    /// A file, relative to the shell's start folder or absolute, and where
    /// in it (1-based, as compilers print `src/main.rs:12:5`).
    File {
        path: String,
        line: Option<u32>,
        col: Option<u32>,
    },
}

/// Characters that end a link: space, quotes and brackets.
fn link_delimiter(c: char) -> bool {
    c.is_whitespace() || "\"'`<>()[]{}|".contains(c)
}

/// The link at column `col` of a row of text (one char per column): its
/// columns and what it opens. URLs need a scheme; anything else counts if
/// it looks like a path (with `/` or an extension) and `exists` agrees,
/// optionally followed by `:line` or `:line:col`.
pub fn find_link(
    row: &[char],
    col: usize,
    exists: &dyn Fn(&str) -> bool,
) -> Option<(std::ops::Range<usize>, LinkTarget)> {
    if col >= row.len() || link_delimiter(row[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && !link_delimiter(row[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < row.len() && !link_delimiter(row[end]) {
        end += 1;
    }
    // Sentence punctuation after a link isn't part of it.
    while end > start + 1 && ".,;:!?".contains(row[end - 1]) {
        end -= 1;
    }
    if col >= end {
        return None;
    }
    let token: String = row[start..end].iter().collect();
    for scheme in ["https://", "http://", "file://"] {
        if let Some(at) = token.find(scheme) {
            let at_col = start + token[..at].chars().count();
            if col < at_col {
                return None;
            }
            return Some((at_col..end, LinkTarget::Url(token[at..].to_string())));
        }
    }
    // path[:line[:col]]
    let mut parts: Vec<&str> = token.split(':').collect();
    let mut nums = Vec::new();
    while parts.len() > 1
        && nums.len() < 2
        && let Ok(n) = parts[parts.len() - 1].parse::<u32>()
    {
        nums.insert(0, n);
        parts.pop();
    }
    let path = parts.join(":");
    let looks_like_path = path.contains('/')
        || path
            .rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()));
    if !looks_like_path || !exists(&path) {
        return None;
    }
    Some((
        start..end,
        LinkTarget::File {
            path,
            line: nums.first().copied(),
            col: nums.get(1).copied(),
        },
    ))
}

/// A mouse report for programs that ask for the mouse (vim, htop):
/// `button` 0 left, 1 middle, 2 right, 64/65 wheel up/down, plus 32 while
/// dragging; `cell` 0-based. SGR form when the program asked for it, else
/// the legacy one (which can't say which button was released, and stops
/// at column and row 223).
pub fn mouse_report(sgr: bool, button: u8, cell: (usize, usize), pressed: bool) -> Vec<u8> {
    let (x, y) = (cell.0 + 1, cell.1 + 1);
    if sgr {
        let end = if pressed { 'M' } else { 'm' };
        return format!("\x1b[<{button};{x};{y}{end}").into_bytes();
    }
    let b = if pressed { button } else { 3 };
    let enc = |v: usize| (32 + v.min(223)) as u8;
    vec![0x1b, b'[', b'M', 32 + b, enc(x), enc(y)]
}

/// A cell to draw: its character, colours (`None`: the default
/// background) and flags.
type CellDraw = (char, Option<Color>, Option<Color>, Flags);

/// One row as drawn: its text and styles, kept while it doesn't change.
struct Row {
    key: u64,
    line: ShapedLine,
}

/// The terminal widget: draws a [`Session`]'s grid and sends it input.
pub struct TerminalView {
    pub session: Session,
    style: TextStyle,
    char_w: f32,
    line_h: f32,
    /// From a row's top to the baseline (logical px), the same for every
    /// row, whatever fallback fonts a row uses (D-135).
    baseline: f32,
    scale: f32,
    rows: Vec<Option<Row>>,
    bounds: Rect,
    clipboard: Option<arboard::Clipboard>,
    /// Fractional scroll lines (trackpads), carried between events.
    scroll_acc: f32,
    focused: bool,
    /// The link under the mouse while ⌘ is held: its row, columns and target.
    hover_link: Option<(usize, std::ops::Range<usize>, LinkTarget)>,
    /// Opens a file link (path, 1-based line and column).
    on_open_file: Option<OpenFile>,
    /// When the caret last moved or the user typed: blinking restarts.
    blink_epoch: std::time::Instant,
    /// The mouse button a program is being told about (mouse reporting).
    reporting: Option<u8>,
    /// The last mouse position (wheel reports need one).
    mouse: (f32, f32),
    /// A row height taller than the font's (a run console's, the editor's
    /// spacing), the extra split above and below; `None`: the font's own.
    row_h: Option<f32>,
}

/// Opens a file a link points at: its path and 1-based line and column.
pub type OpenFile = Box<dyn FnMut(std::path::PathBuf, Option<(u32, u32)>)>;

/// The caret is shown and hidden for this long each.
const BLINK: std::time::Duration = std::time::Duration::from_millis(530);

impl TerminalView {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            style: TextStyle {
                family: FONT.into(),
                size: 13.0,
                // The font's own height: box drawing and prompt
                // separators span the whole cell, as designed (D-135).
                line_height: 0.0,
                cell_grid: true,
                weight: 400.0,
            },
            char_w: 8.0,
            line_h: 16.0,
            baseline: 12.0,
            scale: 0.0,
            rows: Vec::new(),
            bounds: Rect::default(),
            clipboard: arboard::Clipboard::new().ok(),
            scroll_acc: 0.0,
            focused: false,
            hover_link: None,
            on_open_file: None,
            blink_epoch: std::time::Instant::now(),
            reporting: None,
            mouse: (0.0, 0.0),
            row_h: None,
        }
    }

    /// Rows this tall (logical px) when taller than the font's: a console
    /// spaced like the editor (D-177). Terminals keep the font's own, so
    /// box drawing joins up (D-135).
    pub fn row_height(mut self, px: f32) -> Self {
        self.row_h = Some(px);
        self
    }

    /// Where file links open (the editor).
    pub fn on_open_file(
        mut self,
        f: impl FnMut(std::path::PathBuf, Option<(u32, u32)>) + 'static,
    ) -> Self {
        self.on_open_file = Some(Box::new(f));
        self
    }

    /// A visible row's characters, one per column.
    fn row_chars(&self, row: usize) -> Vec<char> {
        let term = self.session.term.lock();
        let grid = term.grid();
        let line = Line(row as i32 - grid.display_offset() as i32);
        (0..grid.columns())
            .map(|c| {
                let cell = &grid[line][Column(c)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    ' '
                } else {
                    cell.c
                }
            })
            .collect()
    }

    /// The link at a visible row and column: a program's own hyperlink
    /// (OSC 8) first, else one found in the text.
    fn link_at(&self, row: usize, col: usize) -> Option<(std::ops::Range<usize>, LinkTarget)> {
        {
            let term = self.session.term.lock();
            let grid = term.grid();
            let line = Line(row as i32 - grid.display_offset() as i32);
            let cols = grid.columns();
            if col < cols
                && let Some(link) = grid[line][Column(col)].hyperlink()
            {
                let same = |c: usize| grid[line][Column(c)].hyperlink().as_ref() == Some(&link);
                let mut a = col;
                while a > 0 && same(a - 1) {
                    a -= 1;
                }
                let mut b = col + 1;
                while b < cols && same(b) {
                    b += 1;
                }
                return Some((a..b, LinkTarget::Url(link.uri().to_string())));
            }
        }
        let cwd = self.session.cwd.clone();
        let exists = move |p: &str| {
            let p = std::path::Path::new(p);
            if p.is_absolute() {
                p.exists()
            } else {
                cwd.join(p).exists()
            }
        };
        find_link(&self.row_chars(row), col, &exists)
    }

    /// The visible row and column under `pos`.
    fn cell_at(&self, pos: (f32, f32)) -> (usize, usize) {
        let col = ((pos.0 - self.bounds.x - PAD).max(0.0) / self.char_w) as usize;
        let row = ((pos.1 - self.bounds.y - PAD).max(0.0) / self.line_h) as usize;
        (
            col.min(self.session.size.cols.saturating_sub(1)),
            row.min(self.session.size.rows.saturating_sub(1)),
        )
    }

    fn row_rect(&self, row: usize) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y + PAD + row as f32 * self.line_h, b.w, self.line_h)
    }

    /// Open a link: the system for web addresses, the editor for files.
    fn open_link(&mut self, target: LinkTarget) {
        match target {
            LinkTarget::Url(u) => {
                oxide_ui::open_url(&u);
            }
            LinkTarget::File { path, line, col } => {
                let p = std::path::Path::new(&path);
                let full = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    self.session.cwd.join(p)
                };
                if let Some(f) = &mut self.on_open_file {
                    f(full, line.map(|l| (l, col.unwrap_or(1))));
                }
            }
        }
    }

    /// Does the program want the mouse (and the user isn't selecting)?
    fn wants_mouse(&self, shift: bool) -> bool {
        !shift
            && self.mode().intersects(
                TermMode::MOUSE_REPORT_CLICK | TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
            )
    }

    fn report(&self, button: u8, pos: (f32, f32), pressed: bool) {
        let sgr = self.mode().contains(TermMode::SGR_MOUSE);
        self.session
            .write(mouse_report(sgr, button, self.cell_at(pos), pressed));
    }

    /// After a wake: take the shell's output. Returns the rects to repaint
    /// (the rows that changed).
    pub fn poll(&mut self) -> Vec<Rect> {
        if !self.session.drain() {
            return Vec::new();
        }
        // Output: the caret shows again and blinking restarts.
        self.blink_epoch = std::time::Instant::now();
        self.damage()
    }

    /// The rows the terminal says changed, as rects, and reset its damage.
    fn damage(&mut self) -> Vec<Rect> {
        let mut term = self.session.term.lock();
        let rects = match term.damage() {
            TermDamage::Full => vec![self.bounds],
            TermDamage::Partial(lines) => {
                let b = self.bounds;
                lines
                    .map(|d| {
                        Rect::new(
                            b.x,
                            b.y + PAD + d.line as f32 * self.line_h,
                            b.w,
                            self.line_h,
                        )
                    })
                    .collect()
            }
        };
        term.reset_damage();
        rects
    }

    fn mode(&self) -> TermMode {
        *self.session.term.lock().mode()
    }

    /// Type: back to the bottom of the scrollback, then send.
    fn send(&mut self, bytes: Vec<u8>) {
        self.blink_epoch = std::time::Instant::now();
        self.session.term.lock().scroll_display(Scroll::Bottom);
        self.session.write(bytes);
    }

    /// The bytes for an editing action, as a terminal sends for its keys.
    fn action_bytes(&self, a: &Action) -> Option<Vec<u8>> {
        let app = self.mode().contains(TermMode::APP_CURSOR);
        let arrow = |c: char| {
            if app {
                format!("\x1bO{c}").into_bytes()
            } else {
                format!("\x1b[{c}").into_bytes()
            }
        };
        Some(if *a == actions::INSERT_NEWLINE {
            b"\r".to_vec()
        } else if *a == actions::INSERT_TAB {
            b"\t".to_vec()
        } else if *a == actions::INSERT_BACKTAB {
            b"\x1b[Z".to_vec()
        } else if *a == actions::DELETE_BACKWARD {
            b"\x7f".to_vec()
        } else if *a == actions::DELETE_FORWARD {
            b"\x1b[3~".to_vec()
        } else if *a == actions::DELETE_WORD_BACKWARD {
            b"\x1b\x7f".to_vec()
        } else if *a == actions::DELETE_LINE {
            // ⌘⌫: delete to the line's start, as in macOS terminals.
            b"\x15".to_vec()
        } else if *a == actions::CANCEL {
            b"\x1b".to_vec()
        } else if *a == actions::MOVE_UP {
            arrow('A')
        } else if *a == actions::MOVE_DOWN {
            arrow('B')
        } else if *a == actions::MOVE_RIGHT {
            arrow('C')
        } else if *a == actions::MOVE_LEFT {
            arrow('D')
        } else if *a == actions::MOVE_WORD_LEFT {
            b"\x1bb".to_vec()
        } else if *a == actions::MOVE_WORD_RIGHT {
            b"\x1bf".to_vec()
        } else if *a == actions::MOVE_TO_BEGINNING_OF_LINE {
            b"\x01".to_vec()
        } else if *a == actions::MOVE_TO_END_OF_LINE {
            b"\x05".to_vec()
        } else if *a == actions::PAGE_UP {
            b"\x1b[5~".to_vec()
        } else if *a == actions::PAGE_DOWN {
            b"\x1b[6~".to_vec()
        } else {
            return None;
        })
    }

    /// The grid cell under `pos` and the side of it.
    fn point_at(&self, pos: (f32, f32)) -> (Point, Side) {
        let term = self.session.term.lock();
        let x = (pos.0 - self.bounds.x - PAD).max(0.0) / self.char_w;
        let row = ((pos.1 - self.bounds.y - PAD).max(0.0) / self.line_h) as usize;
        let row = row.min(self.session.size.rows.saturating_sub(1));
        let col = (x as usize).min(self.session.size.cols.saturating_sub(1));
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        let offset = term.grid().display_offset() as i32;
        (Point::new(Line(row as i32 - offset), Column(col)), side)
    }

    /// Fit the grid to the widget.
    fn fit(&mut self) {
        let cols = ((self.bounds.w - 2.0 * PAD) / self.char_w).floor().max(2.0) as usize;
        let rows = ((self.bounds.h - 2.0 * PAD) / self.line_h).floor().max(1.0) as usize;
        let cell = (self.char_w.round() as u16, self.line_h.round() as u16);
        self.session.resize(Size { cols, rows }, cell);
    }

    fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = if self.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text
        };
        self.send(bytes.into_bytes());
    }
}

impl Widget for TerminalView {
    fn style(&self) -> oxide_ui::kit::taffy::Style {
        oxide_ui::kit::taffy::Style {
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.scale != s {
            self.scale = s;
            self.rows.clear();
            let m = cx
                .text
                .shape_line("0000000000", &[], FOREGROUND, &self.style, s);
            self.char_w = m.width / s / 10.0;
            self.line_h = m.height.round() / s;
            self.baseline = m.baseline / s;
            if let Some(h) = self.row_h.map(|h| (h * s).round() / s)
                && h > self.line_h
            {
                // Half the extra above, on a device pixel.
                self.baseline += ((h - self.line_h) / 2.0 * s).round() / s;
                self.line_h = h;
            }
        }
        if self.bounds != b {
            self.bounds = b;
            self.fit();
        }
        cx.scene.quad(Quad::fill(b, theme::BG));
        let focused = cx.is_focused() && cx.is_window_focused();
        self.focused = focused;
        let term = self.session.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let (cols, rows) = (self.session.size.cols, self.session.size.rows);
        let selection = content.selection;
        let cursor = content.cursor;
        let colors = content.colors;
        // Rows of (char, fg, bg, flags), from the display iterator.
        let mut grid: Vec<Vec<CellDraw>> = vec![Vec::with_capacity(cols); rows];
        for cell in content.display_iter {
            let row = (cell.point.line.0 + offset) as usize;
            if row >= rows {
                continue;
            }
            let mut fg = resolve(cell.fg, colors);
            let mut bg = resolve(cell.bg, colors);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                fg = fg.or(Some(theme::BG));
                bg = bg.or(Some(FOREGROUND));
            }
            if selection.is_some_and(|r| r.contains(cell.point)) {
                bg = Some(theme::SELECTION);
            }
            let c = if cell.flags.contains(Flags::HIDDEN) {
                ' '
            } else {
                cell.c
            };
            grid[row].push((c, fg, bg, cell.flags));
        }
        drop(term);
        self.rows.resize_with(rows, || None);
        let x0 = ((b.x + PAD) * s).round() / s;
        for (r, cells) in grid.iter().enumerate() {
            let y = b.y + PAD + r as f32 * self.line_h;
            // Backgrounds, merged into runs of one colour.
            let mut run: Option<(usize, Color)> = None;
            for (i, cell) in cells
                .iter()
                .chain([&(' ', None, None, Flags::empty())])
                .enumerate()
            {
                let bg = cell.2;
                match (run, bg) {
                    (Some((_, c)), Some(n)) if c == n => {}
                    _ => {
                        if let Some((start, c)) = run.take() {
                            let r = Rect::new(
                                x0 + start as f32 * self.char_w,
                                y,
                                (i - start) as f32 * self.char_w,
                                self.line_h,
                            );
                            cx.scene.quad(Quad::fill(r, c));
                        }
                        run = bg.map(|c| (i, c));
                    }
                }
            }
            // Text: the row as one line, styled in byte ranges.
            let mut text = String::with_capacity(cells.len());
            let mut spans: Vec<(std::ops::Range<usize>, SpanStyle)> = Vec::new();
            for &(c, fg, _, flags) in cells {
                if flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let start = text.len();
                text.push(if c == '\0' { ' ' } else { c });
                let style = SpanStyle {
                    color: fg.unwrap_or(FOREGROUND),
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    strikethrough: flags.contains(Flags::STRIKEOUT),
                    family: None,
                };
                match spans.last_mut() {
                    Some((range, last)) if *last == style && range.end == start => {
                        range.end = text.len();
                    }
                    _ => spans.push((start..text.len(), style)),
                }
            }
            let trimmed = text.trim_end().len();
            text.truncate(trimmed);
            spans.retain_mut(|(range, _)| {
                range.end = range.end.min(trimmed);
                range.start < range.end
            });
            if text.is_empty() {
                continue;
            }
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::hash::DefaultHasher::new();
                text.hash(&mut h);
                for (range, st) in &spans {
                    (range.start, range.end, st.bold, st.italic, st.underline).hash(&mut h);
                    format!("{:?}", st.color).hash(&mut h);
                }
                h.finish()
            };
            if self.rows[r].as_ref().is_none_or(|row| row.key != key) {
                let line = cx
                    .text
                    .shape_line_styled(&text, &spans, FOREGROUND, &self.style, s);
                self.rows[r] = Some(Row { key, line });
            }
            if let Some(row) = &self.rows[r] {
                // Every row's baseline at the same place in its cell, even a
                // row whose fallback glyphs (prompt icons) make it taller.
                let top = y + self.baseline - row.line.baseline / s;
                // Clipped to the row: fallback glyphs taller than the cell
                // (a prompt's separators) don't spill into the next.
                cx.scene.push_clip(Rect::new(b.x, y, b.w, self.line_h));
                cx.text.paint_line(cx.scene, &row.line, (x0, top));
                cx.scene.pop_clip();
            }
        }
        // The ⌘-hovered link, underlined.
        if let Some((row, cols, _)) = &self.hover_link
            && *row < rows
        {
            let y = b.y + PAD + *row as f32 * self.line_h + self.baseline + 2.0;
            let r = Rect::new(
                x0 + cols.start as f32 * self.char_w,
                (y * s).round() / s,
                (cols.end - cols.start) as f32 * self.char_w,
                1.0,
            );
            cx.scene.quad(Quad::fill(r, Color::hex(0x589df6)));
        }
        // The cursor, unless scrolled away or hidden; blinking while focused
        // (timed redraws of its cell only).
        let row = cursor.point.line.0 + offset;
        let visible = if focused {
            let elapsed = self.blink_epoch.elapsed();
            let phase = elapsed.as_millis() / BLINK.as_millis();
            if row >= 0 && (row as usize) < rows {
                let next = self.blink_epoch + BLINK * (phase as u32 + 1);
                let x = x0 + cursor.point.column.0 as f32 * self.char_w;
                let y = b.y + PAD + row as f32 * self.line_h;
                cx.set_needs_display_in_at(Rect::new(x, y, self.char_w, self.line_h), next);
            }
            phase.is_multiple_of(2)
        } else {
            true
        };
        if visible && cursor.shape != CursorShape::Hidden && row >= 0 && (row as usize) < rows {
            let x = x0 + cursor.point.column.0 as f32 * self.char_w;
            let y = b.y + PAD + row as f32 * self.line_h;
            let r = Rect::new(x, y, self.char_w, self.line_h);
            let caret = theme::CARET;
            match (cursor.shape, focused) {
                (CursorShape::Beam, _) => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(x, y, 2.0 / s.max(1.0) * 1.0, self.line_h),
                        caret,
                    ));
                }
                (CursorShape::Underline, _) => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(x, y + self.line_h - 2.0, self.char_w, 2.0),
                        caret,
                    ));
                }
                (_, true) => {
                    cx.scene.quad(Quad::fill(r, caret.with_alpha(0.75)));
                }
                (_, false) => {
                    cx.scene
                        .quad(Quad::fill(r, Color::rgba(0.0, 0.0, 0.0, 0.0)).border(1.0, caret));
                }
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::Ime(Ime::Commit(text)) => {
                self.send(text.as_bytes().to_vec());
                true
            }
            Event::Ime(_) => true,
            Event::KeyDown(key) => {
                let m = cx.modifiers();
                if m.super_key() {
                    return false;
                }
                let app = self.mode().contains(TermMode::APP_CURSOR);
                match key_bytes(
                    &key.logical_key,
                    m.control_key(),
                    m.alt_key(),
                    key.text.as_deref(),
                    app,
                ) {
                    Some(b) => {
                        self.send(b);
                        true
                    }
                    None => false,
                }
            }
            Event::MouseMoved { pos } => {
                self.mouse = *pos;
                // ⌘ over a link: underline it (⌘-click opens it).
                let link = if cx.modifiers().super_key() {
                    let (col, row) = self.cell_at(*pos);
                    self.link_at(row, col).map(|(cols, t)| (row, cols, t))
                } else {
                    None
                };
                if link != self.hover_link {
                    for (row, ..) in [&self.hover_link, &link].into_iter().flatten() {
                        cx.set_needs_display_in(self.row_rect(*row));
                    }
                    // A pointing hand over a ⌘-hovered link, else the text
                    // cursor.
                    if let Some(w) = cx.window() {
                        w.set_cursor(if link.is_some() {
                            winit::window::CursorIcon::Pointer
                        } else {
                            winit::window::CursorIcon::Text
                        });
                    }
                    self.hover_link = link;
                }
                if self.reporting.is_none() && self.mode().contains(TermMode::MOUSE_MOTION) {
                    self.report(35, *pos, true);
                }
                true
            }
            Event::MouseEntered => {
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Text);
                }
                true
            }
            Event::MouseExited => {
                if let Some((row, ..)) = self.hover_link.take() {
                    cx.set_needs_display_in(self.row_rect(row));
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                true
            }
            Event::Scroll { dy, .. } if self.wants_mouse(cx.modifiers().shift_key()) => {
                // Programs that want the mouse get the wheel too.
                self.scroll_acc += dy / self.line_h;
                let lines = self.scroll_acc.trunc() as i32;
                self.scroll_acc -= lines as f32;
                let button = if lines > 0 { 65 } else { 64 };
                for _ in 0..lines.unsigned_abs() {
                    self.report(button, self.mouse, true);
                }
                true
            }
            Event::Scroll { dy, .. } => {
                let mode = self.mode();
                self.scroll_acc += dy / self.line_h;
                let lines = self.scroll_acc.trunc() as i32;
                self.scroll_acc -= lines as f32;
                if lines == 0 {
                    return true;
                }
                if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL)
                {
                    // Full-screen programs (less, vim): arrows.
                    let key = if lines > 0 { "B" } else { "A" };
                    let seq = if mode.contains(TermMode::APP_CURSOR) {
                        format!("\x1bO{key}")
                    } else {
                        format!("\x1b[{key}")
                    };
                    self.session
                        .write(seq.repeat(lines.unsigned_abs() as usize).into_bytes());
                } else {
                    self.session
                        .term
                        .lock()
                        .scroll_display(Scroll::Delta(-lines));
                    for r in self.damage() {
                        cx.set_needs_display_in(r);
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown {
                pos,
                click_count,
                button,
            } => {
                cx.request_focus();
                self.mouse = *pos;
                // ⌘-click on a link opens it.
                if cx.modifiers().super_key() {
                    let (col, row) = self.cell_at(*pos);
                    if let Some((_, target)) = self.link_at(row, col) {
                        self.open_link(target);
                        return true;
                    }
                }
                if self.wants_mouse(cx.modifiers().shift_key()) {
                    let b = match button {
                        winit::event::MouseButton::Left => 0,
                        winit::event::MouseButton::Middle => 1,
                        winit::event::MouseButton::Right => 2,
                        _ => return true,
                    };
                    self.reporting = Some(b);
                    self.report(b, *pos, true);
                    return true;
                }
                let (point, side) = self.point_at(*pos);
                let kind = match click_count {
                    2 => SelectionType::Semantic,
                    3.. => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                self.session.term.lock().selection = Some(Selection::new(kind, point, side));
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } if self.reporting.is_some() => {
                self.mouse = *pos;
                if self
                    .mode()
                    .intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
                    && let Some(b) = self.reporting
                {
                    self.report(b + 32, *pos, true);
                }
                true
            }
            Event::MouseUp { pos, .. } if self.reporting.is_some() => {
                if let Some(b) = self.reporting.take() {
                    self.report(b, *pos, false);
                }
                true
            }
            Event::MouseDragged { pos } => {
                let (point, side) = self.point_at(*pos);
                if let Some(sel) = self.session.term.lock().selection.as_mut() {
                    sel.update(point, side);
                }
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } => {
                // A click without a drag selects nothing.
                let mut term = self.session.term.lock();
                if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                    term.selection = None;
                }
                drop(term);
                cx.set_needs_display();
                true
            }
            Event::FocusGained | Event::FocusLost => {
                self.blink_epoch = std::time::Instant::now();
                cx.set_needs_display();
                true
            }
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::COPY {
            let text = self.session.term.lock().selection_to_string();
            if let (Some(t), Some(cb)) = (text, &mut self.clipboard) {
                let _ = cb.set_text(t);
            }
            return true;
        }
        if *action == actions::PASTE {
            if let Some(t) = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok()) {
                self.paste(&t);
            }
            return true;
        }
        if *action == actions::SELECT_ALL {
            let mut term = self.session.term.lock();
            let top = Point::new(term.grid().topmost_line(), Column(0));
            let bottom = Point::new(term.grid().bottommost_line(), term.grid().last_column());
            let mut sel = Selection::new(SelectionType::Simple, top, Side::Left);
            sel.update(bottom, Side::Right);
            term.selection = Some(sel);
            drop(term);
            cx.set_needs_display();
            return true;
        }
        if *action == actions::MOVE_TO_BEGINNING_OF_DOCUMENT
            || *action == actions::MOVE_TO_END_OF_DOCUMENT
        {
            let to = if *action == actions::MOVE_TO_BEGINNING_OF_DOCUMENT {
                Scroll::Top
            } else {
                Scroll::Bottom
            };
            self.session.term.lock().scroll_display(to);
            cx.set_needs_display();
            return true;
        }
        match self.action_bytes(action) {
            Some(b) => {
                self.send(b);
                true
            }
            None => false,
        }
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::COPY,
            actions::PASTE,
            actions::SELECT_ALL,
            actions::MOVE_TO_BEGINNING_OF_DOCUMENT,
            actions::MOVE_TO_END_OF_DOCUMENT,
        ]
        .contains(action)
            || self.action_bytes(action).is_some()
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        let term = self.session.term.lock();
        let c = term.grid().cursor.point;
        Some(Rect::new(
            self.bounds.x + PAD + c.column.0 as f32 * self.char_w,
            self.bounds.y + PAD + c.line.0 as f32 * self.line_h,
            self.char_w,
            self.line_h,
        ))
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Terminal);
        cx.node.set_label(self.session.title.as_str());
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_terminal_bytes() {
        let ch = |s: &str| Key::Character(s.into());
        assert_eq!(
            key_bytes(&ch("c"), true, false, Some("c"), false),
            Some(vec![3])
        );
        assert_eq!(
            key_bytes(&ch("x"), false, false, Some("x"), false),
            Some(b"x".to_vec())
        );
        assert_eq!(
            key_bytes(&Key::Named(NamedKey::ArrowUp), false, false, None, true),
            Some(b"\x1bOA".to_vec()),
            "application cursor mode"
        );
        assert_eq!(
            key_bytes(&Key::Named(NamedKey::F5), false, false, None, false),
            Some(b"\x1b[15~".to_vec())
        );
        assert_eq!(
            key_bytes(&Key::Named(NamedKey::Backspace), false, true, None, false),
            Some(b"\x1b\x7f".to_vec()),
            "⌥ as Meta"
        );
    }

    #[test]
    fn links_are_urls_or_existing_paths_with_positions() {
        let row = |s: &str| s.chars().collect::<Vec<char>>();
        let exists = |p: &str| p == "src/main.rs" || p == "Cargo.toml";
        let text = row("see https://example.com/a?b=1. and (src/main.rs:12:5) or Cargo.toml.");
        let url = find_link(&text, 6, &exists).unwrap();
        assert_eq!(url.1, LinkTarget::Url("https://example.com/a?b=1".into()));
        assert_eq!(url.0, 4..29, "the full stop isn't part of it");
        let file = find_link(&text, 40, &exists).unwrap();
        assert_eq!(
            file.1,
            LinkTarget::File {
                path: "src/main.rs".into(),
                line: Some(12),
                col: Some(5)
            }
        );
        let toml = find_link(&text, text.len() - 3, &exists).unwrap();
        assert_eq!(
            toml.1,
            LinkTarget::File {
                path: "Cargo.toml".into(),
                line: None,
                col: None
            }
        );
        assert_eq!(
            find_link(&text, 0, &exists),
            None,
            "plain words aren't links"
        );
        assert_eq!(find_link(&row("nope/missing.rs"), 2, &exists), None);
    }

    #[test]
    fn mouse_reports_in_both_encodings() {
        assert_eq!(
            mouse_report(true, 0, (4, 2), true),
            b"\x1b[<0;5;3M".to_vec()
        );
        assert_eq!(
            mouse_report(true, 0, (4, 2), false),
            b"\x1b[<0;5;3m".to_vec()
        );
        assert_eq!(
            mouse_report(true, 65, (0, 0), true),
            b"\x1b[<65;1;1M".to_vec()
        );
        assert_eq!(
            mouse_report(false, 0, (4, 2), true),
            vec![0x1b, b'[', b'M', 32, 37, 35]
        );
        assert_eq!(
            mouse_report(false, 0, (4, 2), false)[3],
            32 + 3,
            "legacy release"
        );
    }

    #[test]
    fn the_256_colour_palette() {
        assert_eq!(indexed(1), Color::hex(ANSI[1]));
        assert_eq!(indexed(16), Color::hex(0x000000));
        assert_eq!(indexed(231), Color::hex(0xffffff));
        assert_eq!(indexed(232), Color::hex(0x080808));
    }

    /// A command in the foreground makes the session busy; done, it isn't.
    #[cfg(unix)]
    #[test]
    fn busy_while_a_command_runs() {
        let mut s = Session::spawn(&std::env::temp_dir(), Arc::new(|| {})).expect("spawn");
        let wait_for = |s: &mut Session, want: bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                s.drain();
                if s.busy() == want {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        // Let the login shell settle at its prompt first.
        assert!(wait_for(&mut s, false));
        s.write(b"sleep 1\r".to_vec());
        assert!(wait_for(&mut s, true), "busy while sleep runs");
        assert!(wait_for(&mut s, false), "idle again after");
    }

    /// With a real shell: printed paths and URLs are links (the path one
    /// opens through the callback, 1-based), and a program can turn on
    /// mouse reporting.
    #[cfg(unix)]
    #[test]
    fn printed_links_open_and_programs_can_ask_for_the_mouse() {
        let dir = std::env::temp_dir().join(format!("oxide-term-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "a\nb\nc\n").unwrap();
        let s = Session::spawn(&dir, Arc::new(|| {})).expect("spawn");
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let o = opened.clone();
        let mut v = TerminalView::new(s).on_open_file(move |p, at| o.borrow_mut().push((p, at)));
        v.session
            .write(b"echo LINK notes.txt:3:2 https://example.com/x\r".to_vec());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut found = None;
        while found.is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            v.session.drain();
            found = (0..v.session.size.rows).find_map(|r| {
                let text: String = v.row_chars(r).into_iter().collect();
                (text.starts_with("LINK")).then_some((r, text))
            });
        }
        let (row, text) = found.expect("the echo's output");
        let at = |needle: &str| text.find(needle).unwrap() + 1;
        let (_, file) = v.link_at(row, at("notes.txt")).expect("a file link");
        assert_eq!(
            file,
            LinkTarget::File {
                path: "notes.txt".into(),
                line: Some(3),
                col: Some(2)
            }
        );
        let (_, url) = v.link_at(row, at("https")).expect("a url");
        assert_eq!(url, LinkTarget::Url("https://example.com/x".into()));
        v.open_link(file);
        assert_eq!(*opened.borrow(), [(dir.join("notes.txt"), Some((3, 2)))]);
        // A program asks for the mouse (click reports, SGR encoding).
        assert!(!v.wants_mouse(false));
        v.session
            .write(b"printf '\\033[?1000h\\033[?1006h'\r".to_vec());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !v.wants_mouse(false) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            v.session.drain();
        }
        assert!(v.wants_mouse(false), "mouse reporting on");
        assert!(!v.wants_mouse(true), "⇧ still selects");
        assert!(v.mode().contains(TermMode::SGR_MOUSE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A run configuration's command (D-142): it runs, exits with its code,
    /// and a notice can be printed after it.
    #[cfg(unix)]
    #[test]
    fn a_piped_program_shows_errors_in_red_and_takes_typed_lines() {
        let mut s = Session::spawn_piped(
            &std::env::temp_dir(),
            "/bin/sh",
            &[
                "-c".into(),
                "echo out; echo err >&2; read x; echo got-$x; exit 2".into(),
            ],
            &[],
            "test",
            Some("BANNER\r\n"),
            Arc::new(|| {}),
        )
        .expect("spawn");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let text = |s: &Session| {
            let term = s.term.lock();
            let grid = term.grid();
            (0..grid.screen_lines())
                .map(|r| {
                    let row = &grid[Line(r as i32)];
                    (0..grid.columns())
                        .map(|c| row[Column(c)].c)
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        };
        let red = |s: &Session, row: i32| {
            let term = s.term.lock();
            term.grid()[Line(row)][Column(0)].fg
        };
        while !text(&s).iter().any(|l| l.starts_with("err")) {
            assert!(std::time::Instant::now() < deadline, "{:?}", text(&s));
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.drain();
        }
        let lines = text(&s);
        let row = |p: &str| lines.iter().position(|l| l.starts_with(p)).unwrap() as i32;
        assert_eq!(row("BANNER"), 0);
        assert_eq!(
            red(&s, row("err")),
            AnsiColor::Named(NamedColor::Red),
            "stderr is red"
        );
        assert_ne!(red(&s, row("out")), AnsiColor::Named(NamedColor::Red));
        // A typed line, edited, goes to its input on Return.
        s.write(b"hix".to_vec());
        s.write(b"\x7f".to_vec());
        s.write(b"\r".to_vec());
        while !s.exited {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.drain();
        }
        assert_eq!(s.exit_code, Some(2));
        assert!(
            text(&s).iter().any(|l| l.starts_with("got-hi ")),
            "{:?}",
            text(&s)
        );
    }

    #[test]
    fn find_selects_the_newest_match_then_older_ones() {
        let mut s = Session::spawn_piped(
            &std::env::temp_dir(),
            "/bin/sh",
            &[
                "-c".into(),
                "echo Alpha one; echo beta; echo alpha (two)".into(),
            ],
            &[],
            "test",
            None,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.exited {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.drain();
        }
        let selected = |s: &Session| s.term.lock().selection_to_string();
        assert!(
            s.find("ALPHA (", true),
            "any case, special characters plain"
        );
        assert_eq!(selected(&s).as_deref(), Some("alpha ("));
        // A new search (an empty one clears the selection) starts newest.
        assert!(!s.find("", true));
        assert!(s.find("alpha", true));
        assert_eq!(selected(&s).as_deref(), Some("alpha"), "the newest first");
        // Then the one above it (the first line's, capitalised).
        assert!(s.find("alpha", true));
        assert_eq!(selected(&s).as_deref(), Some("Alpha"), "then the older one");
        // And forward again.
        assert!(s.find("alpha", false));
        assert_eq!(selected(&s).as_deref(), Some("alpha"));
        assert!(!s.find("gamma", true));
    }

    #[test]
    fn a_program_runs_and_reports_its_exit_code() {
        let mut s = Session::spawn_program(
            &std::env::temp_dir(),
            "/bin/sh",
            &["-c".into(), "echo run-$OXIDE_TEST_VAR; exit 3".into()],
            &[("OXIDE_TEST_VAR".into(), "output".into())],
            "test",
            Some("BANNER-LINE\r\n"),
            Arc::new(|| {}),
        )
        .expect("spawn");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !s.exited && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            s.drain();
        }
        assert!(s.exited);
        assert_eq!(s.exit_code, Some(3));
        s.print("\r\nProcess finished with exit code 3\r\n");
        let term = s.term.lock();
        let grid = term.grid();
        let text: String = (0..grid.screen_lines())
            .map(|l| {
                let row = &grid[Line(l as i32)];
                (0..grid.columns())
                    .map(|c| row[Column(c)].c)
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(text.contains("run-output"), "{text}");
        let (b, o) = (
            text.find("BANNER-LINE").unwrap(),
            text.find("run-output").unwrap(),
        );
        assert!(b < o, "the banner comes before the program's output");
        assert!(text.contains("Process finished with exit code 3"), "{text}");
    }

    /// A real shell: what it prints reaches the grid.
    #[cfg(unix)]
    #[test]
    fn a_shell_runs_and_its_output_reaches_the_grid() {
        let (tx, rx) = channel::<()>();
        let tx = std::sync::Mutex::new(tx);
        let mut s = Session::spawn(
            &std::env::temp_dir(),
            Arc::new(move || {
                let _ = tx.lock().unwrap().send(());
            }),
        )
        .expect("spawn a shell");
        s.write(b"echo oxide-$((40+2))\r".to_vec());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut found = false;
        while std::time::Instant::now() < deadline && !found {
            let _ = rx.recv_timeout(std::time::Duration::from_millis(100));
            s.drain();
            let term = s.term.lock();
            let grid = term.grid();
            found = (0..grid.screen_lines()).any(|l| {
                let row = &grid[Line(l as i32)];
                let text: String = (0..grid.columns()).map(|c| row[Column(c)].c).collect();
                text.contains("oxide-42")
            });
        }
        assert!(found, "the shell's output reached the grid");
    }
}
