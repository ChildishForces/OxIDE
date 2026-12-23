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

mod tab_history;

pub use tab_history::{TabHistory, keeps_tab_history};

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
use oxide_ui::anim::{Momentum, SubpixelRest};
use oxide_ui::kit::widgets::scrollbars::{BAR, Geometry, Scrollbars};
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

/// The cursor's shape when the program doesn't ask for one (D-453).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorStyle {
    #[default]
    Block,
    Underline,
    /// A vertical bar.
    Bar,
}

/// How a terminal looks and behaves (D-453): Settings ▸ Tools ▸ Terminal.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalOptions {
    /// Font family, tried before the usual ones (empty: just those).
    pub font: String,
    pub font_size: f32,
    /// Line height, as a multiple of the font's.
    pub line_height: f32,
    pub cursor: CursorStyle,
    /// Text kept at least this contrast ratio against its background
    /// (WCAG's; 4.5 is its AA for text), lightened or darkened as needed.
    pub min_contrast: Option<f32>,
    /// Programs may ask for the mouse (selecting with ⇧ still selects).
    pub mouse_reporting: bool,
    /// A selection made with the mouse is copied.
    pub copy_on_select: bool,
    /// A middle click pastes.
    pub paste_on_middle_click: bool,
    /// Links (web addresses, files) are found under ⌘ and open on ⌘-click.
    pub links: bool,
    /// ⌥ with a character sends Esc and the character (Meta), not what ⌥
    /// types (`∂`, `#` on some layouts).
    pub option_as_meta: bool,
    /// Escape asks to leave for the editor ([`TerminalView::take_leave`])
    /// instead of reaching the program.
    pub escape_to_editor: bool,
    /// Tried after the font and before the usual ones (S21; empty: none).
    pub fallback_font: String,
    /// Each column this many times the font's width (S21).
    pub column_width: f32,
    /// A line between commands, red after one that failed (S21).
    pub separators: bool,
    /// Keys without ⌘ that the IDE maps to actions go to the program
    /// instead, but for those actions in `ide_actions` (S21, IntelliJ's
    /// Override IDE shortcuts); one ending `*` keeps every action whose
    /// id starts with what's before it.
    pub override_shortcuts: bool,
    pub ide_actions: Vec<Action>,
    /// A command line the IDE can run is underlined as it's typed
    /// ([`TerminalView::set_ide_commands`]; S21, Run Commands using IDE).
    pub run_with_ide: bool,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 13.0,
            line_height: 1.0,
            cursor: CursorStyle::Block,
            min_contrast: Some(4.5),
            mouse_reporting: true,
            copy_on_select: false,
            paste_on_middle_click: true,
            links: true,
            option_as_meta: false,
            escape_to_editor: false,
            fallback_font: String::new(),
            column_width: 1.0,
            separators: true,
            override_shortcuts: true,
            ide_actions: Vec::new(),
            run_with_ide: true,
        }
    }
}

/// `fg` with at least `ratio` contrast against `bg` (WCAG's relative
/// luminance; D-453): moved towards white on a dark background, black on
/// a light one, as little as it takes.
pub fn with_contrast(fg: Color, bg: Color, ratio: f32) -> Color {
    fn lin(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(c: Color) -> f32 {
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }
    let contrast = |a: Color, b: Color| {
        let (x, y) = (lum(a) + 0.05, lum(b) + 0.05);
        x.max(y) / x.min(y)
    };
    if contrast(fg, bg) >= ratio {
        return fg;
    }
    // Away from the background on the text's own side (black text on a
    // mid yellow darkens, never passing through the yellow), unless only
    // the other side gets there or gets closer.
    let white = Color::rgba(1.0, 1.0, 1.0, fg.a);
    let black = Color::rgba(0.0, 0.0, 0.0, fg.a);
    let (own, other) = if lum(fg) >= lum(bg) {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let best = |to: f32| contrast(if to == 1.0 { white } else { black }, bg);
    let to = if best(own) >= ratio || best(own) >= best(other) {
        own
    } else {
        other
    };
    let mix = |t: f32| {
        Color::rgba(
            fg.r + (to - fg.r) * t,
            fg.g + (to - fg.g) * t,
            fg.b + (to - fg.b) * t,
            fg.a,
        )
    };
    // The least mix that reaches it (or all the way).
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if contrast(mix(mid), bg) >= ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(hi)
}
/// Glyphs drawn to meet their neighbours' backgrounds, whose colour is
/// left as the program set it whatever the contrast: box drawing, block
/// elements, Symbols for Legacy Computing and Powerline's separators
/// (a prompt's arrow is its segment's colour on the next one's; Ghostty
/// leaves the same ones alone).
fn keeps_its_colour(c: char) -> bool {
    matches!(c as u32,
        0x2500..=0x259F | 0x1FB00..=0x1FBFF | 0xE0A0..=0xE0A3 | 0xE0B0..=0xE0D7)
}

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

/// A shell in a pseudo-terminal, and the terminal state its output builds.
pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    events: Receiver<TermEvent>,
    size: Size,
    cell: (u16, u16),
    pub title: String,
    /// The program rang the bell (BEL) since [`Session::take_bell`].
    bell: bool,
    pub exited: bool,
    /// The process's exit code, once it has exited (`None` if killed by a
    /// signal, or not yet).
    pub exit_code: Option<i32>,
    /// The folder the shell started in (relative file links resolve here).
    pub cwd: std::path::PathBuf,
    /// Bumped whenever what the terminal holds changes (output, a notice
    /// printed, a clear): a search runs again (S12).
    pub version: u64,
    /// The program's process id: its working folder (sessions restored,
    /// completion's paths; S12).
    pid: Option<i32>,
    /// The pty (a duplicate of its descriptor) and the shell's process id,
    /// to tell whether a command runs in the foreground.
    #[cfg(unix)]
    foreground: Option<(std::fs::File, i32)>,
    /// Stable line ids (D-855): the lines that have left the screen's top
    /// since the start (the scrollback's evicted ones too), and which row
    /// was at the screen's top when last counted (its cells' address: a
    /// row's cells stay put while the grid rotates them up). A line's id
    /// is the count plus its grid line.
    lines: std::cell::Cell<(i64, usize)>,
    /// Where each command's block starts (S21: the shell integration's
    /// marks): its prompt's first line, by id, and the exit code of the
    /// command before it.
    pub marks: Vec<CommandMark>,
}

/// A command block's start (S21): its prompt's first line (an id,
/// D-855) and the previous command's exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandMark {
    pub id: i64,
    pub exit: Option<i32>,
}

/// The title OxIDE's shell integration sends before each prompt:
/// `OXIDE_CMD;<exit code>;<the prompt's lines>` (S21). It isn't shown.
pub const MARK_TITLE: &str = "OXIDE_CMD;";

/// How far ids jump when the grid's rows can't be followed (a resize
/// reflowing them, or more output than the scrollback holds at once): past
/// every id given before, so none is taken for another line.
const ID_JUMP: i64 = 4 * HISTORY as i64;

/// Which row is at grid line `line`: the address of its cells (D-855).
fn row_key(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line: i32,
) -> usize {
    std::ptr::from_ref(&grid[Line(line)][Column(0)]) as usize
}

impl Session {
    /// Start the user's shell (`$SHELL`, as a login shell, like IntelliJ)
    /// in `cwd`. `wake` is called on the I/O thread when there's output.
    pub fn spawn(cwd: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        Self::spawn_shell(cwd, None, &[], wake)
    }

    /// Whether the program rang the bell since the last call (D-453).
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }

    /// Start `shell` (a path; `None`: the user's, as [`Session::spawn`])
    /// as a login shell in `cwd` (the Terminal's shell menu, D-444).
    pub fn spawn_shell(
        cwd: &Path,
        shell: Option<&str>,
        env: &[(String, String)],
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        Self::spawn_shell_keeping(cwd, shell, env, None, wake)
    }

    /// [`Session::spawn_shell`], the shell keeping its command history in
    /// `history` too (a terminal tab's own, D-861) when it's one that can
    /// ([`keeps_tab_history`]).
    pub fn spawn_shell_keeping(
        cwd: &Path,
        shell: Option<&str>,
        env: &[(String, String)],
        history: Option<&TabHistory>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let shell = shell
            .filter(|s| !s.is_empty())
            .map_or_else(default_shell, str::to_string);
        let args = if cfg!(unix) {
            vec!["-l".to_string()]
        } else {
            Vec::new()
        };
        let title = Path::new(&shell)
            .file_name()
            .map_or_else(|| shell.clone(), |n| n.to_string_lossy().into_owned());
        if let Some((args, env)) = history.and_then(|h| tab_history::launch(&shell, &args, env, h))
        {
            return Self::spawn_program(cwd, &shell, &args, &env, &title, None, wake);
        }
        Self::spawn_program(cwd, &shell, &args, env, &title, None, wake)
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
        // One at a time: macOS sometimes fails to open a pty (error -6)
        // while another is being opened.
        static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let pty = {
            let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
            tty::new(&options, window_size(size, cell), 0)?
        };
        #[cfg(unix)]
        let pid = Some(pty.child().id() as i32);
        #[cfg(not(unix))]
        let pid = None;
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
            notifier,
            events,
            size,
            cell,
            title,
            bell: false,
            exited: false,
            exit_code: None,
            cwd: cwd.to_path_buf(),
            version: 0,
            pid,
            #[cfg(unix)]
            foreground,
            lines: std::cell::Cell::new((0, 0)),
            marks: Vec::new(),
        })
    }

    /// The id of grid line 0 now (D-855): add a grid line to it for that
    /// line's id, stable while output scrolls it up and the scrollback
    /// drops lines off its top, where a line counted from the scrollback's
    /// top isn't once the scrollback is full. Counted by following the row
    /// that was at the screen's top to where it has scrolled.
    fn line_base(
        &self,
        grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    ) -> i64 {
        let (mut base, mark) = self.lines.get();
        let top_now = row_key(grid, 0);
        if mark != top_now {
            let (top, bottom) = (grid.topmost_line().0, grid.bottommost_line().0);
            // Scrolled up: it's above line 0 now (most often a little way).
            match (top..0).rev().find(|&l| row_key(grid, l) == mark) {
                Some(l) => base -= l as i64,
                // Moved down the screen (a reverse scroll): the scrollback
                // didn't move. Gone: ids start again past all given.
                None if mark != 0 && !(1..=bottom).any(|l| row_key(grid, l) == mark) => {
                    base += ID_JUMP;
                }
                None => {}
            }
            self.lines.set((base, top_now));
        }
        base
    }

    /// The grid line holding the line `id` ([`GridPos::line`]), if it's
    /// still in the terminal.
    fn grid_line(
        &self,
        grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
        id: i64,
    ) -> Option<i32> {
        let line = id - self.line_base(grid);
        (grid.topmost_line().0 as i64..=grid.bottommost_line().0 as i64)
            .contains(&line)
            .then_some(line as i32)
    }

    /// A command block's mark (S21), from the shell's title: at its
    /// prompt's first line, where the cursor is (the prompt not drawn yet:
    /// an empty line) or that many lines above it.
    fn mark(&mut self, title: &str) {
        let mut parts = title[MARK_TITLE.len()..].split(';');
        let exit = parts.next().and_then(|e| e.trim().parse::<i32>().ok());
        let lines = parts
            .next()
            .and_then(|n| n.trim().parse::<i64>().ok())
            .unwrap_or(1)
            .max(1);
        let id = {
            let term = self.term.lock();
            let grid = term.grid();
            let cursor = grid.cursor.point;
            let row = &grid[cursor.line];
            let empty = (0..grid.columns()).all(|c| row[Column(c)].c == ' ');
            let line = cursor.line.0 as i64 - if empty { 0 } else { lines - 1 };
            self.line_base(grid) + line
        };
        self.marks.retain(|m| m.id < id);
        self.marks.push(CommandMark { id, exit });
        // Marks long gone from the scrollback go too.
        let term = self.term.lock();
        let grid = term.grid();
        let first = self.line_base(grid) + grid.topmost_line().0 as i64;
        drop(term);
        self.marks.retain(|m| m.id >= first);
    }

    /// The command marks on screen (S21): each one's screen row and the
    /// exit code of the command before it.
    pub fn mark_rows(&self) -> Vec<(usize, Option<i32>)> {
        self.mark_rows_in(0..self.size.rows as i32)
            .into_iter()
            .map(|(r, exit)| (r as usize, exit))
            .collect()
    }

    /// Command blocks' marks on the view's rows in `rows` (0 is the
    /// view's top row; -1 the one above it, part shown while scrolled a
    /// part of a line, D-1797339683).
    pub fn mark_rows_in(&self, rows: std::ops::Range<i32>) -> Vec<(i32, Option<i32>)> {
        let term = self.term.lock();
        let grid = term.grid();
        let offset = grid.display_offset() as i32;
        self.marks
            .iter()
            .filter_map(|m| {
                let r = self.grid_line(grid, m.id)? + offset;
                rows.contains(&r).then_some((r, m.exit))
            })
            .collect()
    }

    /// Scroll to the previous or next command's prompt (S21), at the top
    /// of the view. Whether there was one.
    pub fn jump_command(&mut self, next: bool) -> bool {
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let history = term.grid().history_size() as i32;
        let lines: Vec<i32> = {
            let grid = term.grid();
            self.marks
                .iter()
                .filter_map(|m| self.grid_line(grid, m.id))
                .collect()
        };
        // The line at the view's top now.
        let top = -offset;
        let target = if next {
            lines.iter().copied().find(|&l| l > top)
        } else {
            lines.iter().rev().copied().find(|&l| l < top)
        };
        let Some(l) = target else { return false };
        let want = (-l).clamp(0, history);
        if want == offset {
            return false;
        }
        term.scroll_display(Scroll::Delta(want - offset));
        true
    }

    /// Whether the line `id` is still in the terminal (not dropped off the
    /// scrollback's top, cleared, or lost to a resize; D-855).
    pub fn has_line(&self, id: i64) -> bool {
        let term = self.term.lock();
        self.grid_line(term.grid(), id).is_some()
    }

    /// A command is running (the pty's foreground process group isn't the
    /// shell's): what a tab's spinner shows (D-131). Always false where
    /// this can't be told.
    pub fn busy(&self) -> bool {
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

    /// Send bytes to the shell.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            self.notifier.notify(bytes);
        }
    }

    /// Fit the grid (and the pty) to `cols` × `rows` cells of `cell` px.
    /// With `keep_top`, rows added go under the text, the screen's top line
    /// staying its top: alacritty fills them from the scrollback.
    fn resize(&mut self, size: Size, cell: (u16, u16), keep_top: bool) {
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        let mut term = self.term.lock();
        let base = self.line_base(term.grid());
        let pulled = if keep_top && !term.mode().contains(TermMode::ALT_SCREEN) {
            let grid = term.grid();
            (size.rows.saturating_sub(grid.screen_lines())).min(grid.history_size())
        } else {
            0
        };
        term.resize(size);
        if pulled > 0 {
            // Back into the scrollback, the selection and cursors along.
            let screen = Line(0)..Line(size.rows as i32);
            let selection = term.selection.take();
            term.selection = selection.and_then(|s| s.rotate(&*term, &screen, pulled as i32));
            let grid = term.grid_mut();
            grid.scroll_up(&screen, pulled);
            for c in [&mut grid.cursor, &mut grid.saved_cursor] {
                c.point.line = Line((c.point.line.0 - pulled as i32).max(0));
            }
        }
        // Lines reflowed: ids start again past those given (D-855), and a
        // search runs again.
        self.lines.set((base + ID_JUMP, row_key(term.grid(), 0)));
        drop(term);
        self.version += 1;
        self.notifier.on_resize(window_size(size, cell));
    }

    /// Write `text` into the terminal as if the program had printed it
    /// (e.g. "Process finished with exit code 0", D-142).
    pub fn print(&mut self, text: &str) {
        let mut parser: alacritty_terminal::vte::ansi::Processor =
            alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut *self.term.lock(), text.as_bytes());
        self.version += 1;
    }

    /// The folder the program works in now (`cd` moves it): where a
    /// restored session starts again, and what completion's paths are
    /// relative to (S12). `None` where it can't be told.
    pub fn current_dir(&self) -> Option<std::path::PathBuf> {
        let pid = self.pid?;
        if self.exited {
            return None;
        }
        process_dir(pid)
    }

    /// Clear the terminal (⌘K, S12), as IntelliJ's Clear Buffer: the
    /// scrollback and the screen go, the line the cursor is on (the
    /// prompt; all its rows when it wraps, D-855) moves to the top and
    /// stays. Nothing on the alternate screen
    /// (a full-screen program's). Returns whether it cleared.
    pub fn clear(&mut self) -> bool {
        use alacritty_terminal::vte::ansi::{ClearMode, Handler};
        let mut term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        term.scroll_display(Scroll::Bottom);
        let base = self.line_base(term.grid());
        let cursor = term.grid().cursor.point;
        // The whole line the cursor is on, a long one wrapped over rows
        // too (D-855: a command typed past the screen's width).
        let mut first = cursor.line.0;
        let last_col = term.grid().last_column();
        while first > 0
            && term.grid()[Line(first - 1)][last_col]
                .flags
                .contains(Flags::WRAPLINE)
        {
            first -= 1;
        }
        if first > 0 {
            term.scroll_up(first as usize);
            term.goto(cursor.line.0 - first, cursor.column.0);
        }
        term.clear_screen(ClearMode::Saved);
        term.selection = None;
        // Its lines keep their ids at the top (D-855): what's typed at the
        // prompt is still known.
        self.lines
            .set((base + first as i64, row_key(term.grid(), 0)));
        drop(term);
        self.version += 1;
        true
    }

    /// Every match of `matcher` in what the terminal holds, scrollback
    /// first (S12): `matcher` gets each line as shown (rows a long line
    /// wrapped onto joined; trailing blanks left out) and gives char
    /// ranges in it. Matches come in order, top to bottom.
    pub fn find(&self, matcher: &dyn Fn(&str) -> Vec<std::ops::Range<usize>>) -> Vec<Found> {
        let term = self.term.lock();
        let grid = term.grid();
        let base = self.line_base(grid);
        let cols = grid.columns();
        let (top, bottom) = (grid.topmost_line().0, grid.bottommost_line().0);
        let mut out = Vec::new();
        let mut text = String::new();
        let mut cells: Vec<GridPos> = Vec::new();
        let mut line = top;
        while line <= bottom {
            text.clear();
            cells.clear();
            loop {
                let row = &grid[Line(line)];
                for c in 0..cols {
                    let cell = &row[Column(c)];
                    if cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        continue;
                    }
                    text.push(if cell.c == '\t' || cell.c == '\0' {
                        ' '
                    } else {
                        cell.c
                    });
                    cells.push(GridPos {
                        line: base + line as i64,
                        col: c,
                    });
                }
                let wraps = cols > 0 && row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
                line += 1;
                if !wraps || line > bottom {
                    break;
                }
            }
            let trimmed = text.trim_end();
            if trimmed.is_empty() {
                continue;
            }
            let n = trimmed.chars().count();
            for r in matcher(trimmed) {
                if r.start < r.end && r.end <= n {
                    out.push(Found {
                        start: cells[r.start],
                        end: cells[r.end - 1],
                    });
                }
            }
        }
        out
    }

    /// Lines in the scrollback, above the screen.
    pub fn history_size(&self) -> usize {
        self.term.lock().grid().history_size()
    }

    /// Everything the terminal holds, scrollback first, as plain text
    /// (wrapped lines joined, trailing blank lines dropped): what an
    /// agent's command printed (S11, D-692).
    pub fn text(&self) -> String {
        let term = self.term.lock();
        let grid = term.grid();
        let top = Point::new(grid.topmost_line(), Column(0));
        let bottom = Point::new(grid.bottommost_line(), grid.last_column());
        let text = term.bounds_to_string(top, bottom);
        drop(term);
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let end = lines
            .iter()
            .rposition(|l| !l.is_empty())
            .map_or(0, |i| i + 1);
        lines[..end].join("\n")
    }

    /// Ask the program to stop: ⌃C to its foreground process group.
    pub fn interrupt(&self) {
        self.write(b"\x03".to_vec());
    }

    /// End it at once (S19: a second Stop, IntelliJ's Terminate): SIGKILL
    /// to the foreground process group and the program's own.
    pub fn kill(&self) {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            if let Some((file, _)) = &self.foreground {
                // SAFETY: a signal to the pty's foreground group, ours.
                let group = unsafe { libc::tcgetpgrp(file.as_raw_fd()) };
                if group > 0 {
                    unsafe {
                        libc::kill(-group, libc::SIGKILL);
                    }
                }
            }
            if let Some(pid) = self.pid {
                // SAFETY: the program we started, and its group.
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }

    /// Handle what the terminal reported. Returns whether its content
    /// changed.
    fn drain(&mut self) -> bool {
        // Lines scrolled since: counted while they can still be followed.
        let _ = self.line_base(self.term.lock().grid());
        let mut changed = false;
        while let Ok(e) = self.events.try_recv() {
            match e {
                TermEvent::Wakeup => {
                    changed = true;
                    self.version += 1;
                }
                // The shell integration's mark (S21), not a title.
                TermEvent::Title(t) if t.starts_with(MARK_TITLE) => self.mark(&t),
                TermEvent::Title(t) => self.title = t,
                TermEvent::ResetTitle => self.title.clear(),
                TermEvent::Bell => self.bell = true,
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
                TermEvent::PtyWrite(s) => self.write(s.into_bytes()),
                _ => {}
            }
        }
        changed
    }
}

impl Drop for Session {
    /// Stop the I/O thread; dropping the pty hangs up on the shell.
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

/// A process's working folder (macOS: `proc_pidinfo`; Linux: `/proc`).
#[cfg(target_os = "macos")]
fn process_dir(pid: i32) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a plain C struct, filled by the kernel; zeroes are valid.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: `info` is as large as `size` says, and lives across the call.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    if n != size {
        return None;
    }
    let bytes: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .map(|&c| c as u8)
        .take_while(|&b| b != 0)
        .collect();
    let path = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(&bytes));
    path.is_dir().then_some(path)
}

#[cfg(target_os = "linux")]
fn process_dir(pid: i32) -> Option<std::path::PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_dir(_pid: i32) -> Option<std::path::PathBuf> {
    None
}

/// A cell of the terminal: its line's id and its column. A line's id
/// stays its own while output scrolls it up and the scrollback drops
/// lines off its top (D-855), so a search's matches and the command
/// line's start move with the text; ids grow downwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridPos {
    pub line: i64,
    pub col: usize,
}

/// A search's match (S12): its first and last cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: GridPos,
    pub end: GridPos,
}

/// What the user last sent to the program (completion follows typing; S12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Characters typed.
    Text,
    /// Backspace.
    Delete,
    /// Anything else (Enter, arrows, control keys, a paste).
    Other,
}

/// What a paste of `text` sends (D-850): new lines as Enter (`\r`), and
/// no other control character, as xterm pastes (its `allowPasteControls`
/// off): ⌃C or ⌃U in pasted text would act on the line before the shell
/// sees it (the terminal's driver takes them, bracketed or not), and an
/// Escape could end a bracketed paste early. Tabs stay. Wrapped in the
/// bracketed paste marks when the program asks for them.
pub fn paste_bytes(text: &str, bracketed: bool) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let text: String = text
        .chars()
        .filter(|&c| !(((c as u32) < 0x20 && c != '\t' && c != '\r') || c == '\x7f'))
        .collect();
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text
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

/// Interactive shells offered in the Terminal's menu (D-444), by file
/// name: what IntelliJ's shell detection offers, less the system's old
/// ones (`sh`, `csh`, `dash`, `ksh`, `tcsh`).
const INTERACTIVE: &[&str] = &["bash", "zsh", "fish", "nu", "pwsh", "xonsh", "elvish"];

/// The shells installed (D-444): `/etc/shells`' interactive ones, then
/// any in Homebrew's folders, and the user's own (`$SHELL`) if it's none
/// of those; one per name, the first found, in that order. Windows:
/// PowerShell and the command prompt.
pub fn shells() -> Vec<String> {
    if cfg!(windows) {
        return vec!["powershell.exe".into(), "cmd.exe".into()];
    }
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let brew = ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .flat_map(|d| INTERACTIVE.iter().map(move |n| format!("{d}/{n}")));
    let candidates = listed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .chain(brew)
        .chain(std::env::var("SHELL").ok());
    let user = std::env::var("SHELL").ok();
    pick_shells(candidates, user.as_deref(), |p| Path::new(p).is_file())
}

/// `candidates` that exist, one per file name, interactive ones (and the
/// user's own, last, whatever it is).
fn pick_shells(
    candidates: impl Iterator<Item = String>,
    user: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in candidates {
        let name = shell_name(&c);
        let wanted = INTERACTIVE.contains(&name.as_str()) || user == Some(c.as_str());
        if wanted && exists(&c) && out.iter().all(|o| shell_name(o) != name) {
            out.push(c);
        }
    }
    out
}

/// A shell's name: its file name (`/bin/zsh` → `zsh`).
pub fn shell_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `$SHELL`, else the platform's usual shell.
pub fn default_shell() -> String {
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

/// The 16 ANSI colours, the theme's (`[terminal]`, D-339).
const ANSI: [theme::Token; 16] = theme::ANSI;
const FOREGROUND: theme::Token = theme::TERMINAL_FOREGROUND;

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
        0..=15 => ANSI[i as usize].get(),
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
                NamedColor::Foreground | NamedColor::BrightForeground => Some(FOREGROUND.get()),
                NamedColor::DimForeground => Some(FOREGROUND.with_alpha(0.66)),
                NamedColor::Background => None,
                NamedColor::Cursor => Some(theme::CARET.get()),
                n if (n as usize) < 16 => Some(ANSI[n as usize].get()),
                n => {
                    // Dim colours: the normal one, fainter.
                    let base = (n as usize).saturating_sub(NamedColor::DimBlack as usize) % 8;
                    Some(ANSI[base].with_alpha(0.66))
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

/// The text `key` types without its modifiers (⌥b: `b`), for ⌥ as Meta.
fn without_modifiers(key: &winit::event::KeyEvent) -> Option<String> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let k = {
        use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
        key.key_without_modifiers()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let k = key.logical_key.clone();
    match k {
        Key::Character(s) => Some(s.to_string()),
        _ => None,
    }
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
    /// The font's own column width and what the setting adds (physical
    /// px; S21).
    cell_w: f32,
    extra_w: f32,
    line_h: f32,
    /// From a row's top to the baseline (logical px), the same for every
    /// row, whatever fallback fonts a row uses (D-135).
    baseline: f32,
    scale: f32,
    rows: Vec<Option<Row>>,
    bounds: Rect,
    clipboard: Option<arboard::Clipboard>,
    /// Fractional scroll lines (trackpads), carried between events, for
    /// what the wheel sends a program as lines (mouse reporting, the
    /// alternate screen's arrows).
    scroll_acc: f32,
    /// How far the view is scrolled up past alacritty's whole-line
    /// display offset (logical px, whole device pixels, under a line):
    /// that much of the line above the top row shows (D-1797339683). The
    /// view's place in the scrollback is `(history - offset) × line - sub`
    /// (`pos`), less `lead` when that shows scrollback.
    sub: f32,
    /// The view's top edge moves when it's resized (a tool window at the
    /// bottom): its rows sit on its bottom edge (D-1797855126).
    bottom: bool,
    /// The room above the top row then: what's left of the height after
    /// whole rows (logical px, whole device pixels, under a line). The
    /// scrollback's end shows in it.
    lead: f32,
    /// The screen was cleared, or has room under its text, so it keeps to
    /// the view's top though there's scrollback: the scrollback's size
    /// then. Until a line scrolls off the screen.
    top: Option<usize>,
    /// A mouse wheel's glide (as `ScrollView`'s, D-140), and what
    /// snapping to device pixels kept back from its steps.
    momentum: Momentum,
    wheel_rest: SubpixelRest,
    /// Something changed what every row shows without alacritty knowing
    /// (the part-line offset): the next event, action or wake repaints it all.
    repaint: bool,
    focused: bool,
    /// The link under the mouse while ⌘ is held: its view row (-1: the
    /// row part shown above the top one), columns and target.
    hover_link: Option<(i32, std::ops::Range<usize>, LinkTarget)>,
    /// Opens a file link (path, 1-based line and column).
    on_open_file: Option<OpenFile>,
    /// When the caret last moved or the user typed: blinking restarts.
    blink_epoch: std::time::Instant,
    /// The mouse button a program is being told about (mouse reporting).
    reporting: Option<u8>,
    /// The last mouse position (wheel reports need one).
    mouse: (f32, f32),
    /// The scrollback's scrollbar (D-187), and the history size and
    /// display offset it was last drawn for.
    pub bars: Scrollbars,
    bar_drawn: (usize, usize),
    /// How it looks and behaves (D-453).
    options: TerminalOptions,
    /// Escape asked to leave for the editor (`escape_to_editor`).
    leave: bool,
    /// A search's matches (S12), top to bottom, highlighted; the current
    /// one is also the selection.
    search: Vec<Found>,
    search_current: Option<usize>,
    /// A right-click asked for the context menu, there (window px).
    menu: Option<(f32, f32)>,
    /// What the user last sent, since [`TerminalView::take_input`].
    input: Option<Input>,
    /// Where the command line being typed starts (S12): the cursor when
    /// the first key went to the shell at its prompt, as its line's id
    /// (D-855) and a column. Cleared when a line is sent.
    command_start: Option<(i64, usize)>,
    /// Which command lines the IDE can run (S21).
    ide_commands: Option<IdeCommands>,
}

/// Whether a key the keymap maps to `actions` goes to the program instead
/// (Override IDE shortcuts, S21): one without ⌘, none of its actions kept
/// for the IDE.
fn claims(options: &TerminalOptions, ks: &oxide_ui::kit::Keystroke, actions: &[Action]) -> bool {
    options.override_shortcuts
        && !ks.cmd
        && !actions.iter().any(|a| {
            options
                .ide_actions
                .iter()
                .any(|k| match k.as_str().strip_suffix('*') {
                    Some(prefix) => a.as_str().starts_with(prefix),
                    None => k == a,
                })
        })
}

type TermGrid = alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>;

/// Whether screen line `line` holds nothing.
fn blank(grid: &TermGrid, line: i32) -> bool {
    (0..grid.columns()).all(|c| {
        use alacritty_terminal::grid::GridCell;
        grid[Line(line)][Column(c)].is_empty()
    })
}

/// Whether the screen's last line is in use.
fn foot_used(grid: &TermGrid) -> bool {
    let last = grid.bottommost_line().0;
    grid.cursor.point.line.0 == last || !blank(grid, last)
}

/// Whether the screen was just cleared (⌃L): the cursor at its top, in a
/// prompt of up to three lines, and nothing under it.
fn cleared(grid: &TermGrid) -> bool {
    let (at, last) = (grid.cursor.point.line.0, grid.bottommost_line().0);
    at <= 2 && at < last && (at + 1..=last).all(|l| blank(grid, l))
}

/// Which command lines the IDE can run (S21).
type IdeCommands = Box<dyn Fn(&str) -> bool>;

/// Opens a file a link points at: its path and 1-based line and column.
pub type OpenFile = Box<dyn FnMut(std::path::PathBuf, Option<(u32, u32)>)>;

/// The caret is shown and hidden for this long each.
const BLINK: std::time::Duration = oxide_ui::theme::motion::TERMINAL_BLINK;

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
                ligatures: true,
            },
            char_w: 8.0,
            cell_w: 8.0,
            extra_w: 0.0,
            line_h: 16.0,
            baseline: 12.0,
            scale: 0.0,
            rows: Vec::new(),
            bounds: Rect::default(),
            clipboard: arboard::Clipboard::new().ok(),
            scroll_acc: 0.0,
            sub: 0.0,
            bottom: false,
            lead: 0.0,
            top: None,
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: SubpixelRest::default(),
            repaint: false,
            focused: false,
            hover_link: None,
            on_open_file: None,
            blink_epoch: std::time::Instant::now(),
            reporting: None,
            mouse: (0.0, 0.0),
            bars: Scrollbars::new(false, true),
            bar_drawn: (0, 0),
            options: TerminalOptions::default(),
            leave: false,
            search: Vec::new(),
            search_current: None,
            menu: None,
            input: None,
            command_start: None,
            ide_commands: None,
        }
    }

    /// A search's matches (S12; top to bottom) and the current one, which
    /// is selected (⌘C copies it). Returns what to repaint.
    pub fn set_search(&mut self, found: Vec<Found>, current: Option<usize>) -> Vec<Rect> {
        if found == self.search && current == self.search_current {
            return Vec::new();
        }
        let current = current.filter(|&i| i < found.len());
        let mut term = self.session.term.lock();
        let had = self.search_current.is_some();
        let lines = current.map(|i| found[i]).and_then(|f| {
            let grid = term.grid();
            Some((
                f,
                self.session.grid_line(grid, f.start.line)?,
                self.session.grid_line(grid, f.end.line)?,
            ))
        });
        if let Some((f, start, end)) = lines {
            let mut sel = Selection::new(
                SelectionType::Simple,
                Point::new(Line(start), Column(f.start.col)),
                Side::Left,
            );
            sel.update(Point::new(Line(end), Column(f.end.col)), Side::Right);
            term.selection = Some(sel);
        } else if had {
            term.selection = None;
        }
        drop(term);
        self.search = found;
        self.search_current = current;
        vec![self.bounds]
    }

    /// The search's matches, top to bottom.
    pub fn search(&self) -> &[Found] {
        &self.search
    }

    /// Scroll so `f` shows (in the middle, if it didn't). Returns whether
    /// it scrolled.
    pub fn reveal(&mut self, f: Found) -> bool {
        let mut term = self.session.term.lock();
        let (Some(start), Some(end)) = (
            self.session.grid_line(term.grid(), f.start.line),
            self.session.grid_line(term.grid(), f.end.line),
        ) else {
            return false;
        };
        let rows = self.session.size.rows as i32;
        let offset = term.grid().display_offset() as i32;
        let history = term.grid().history_size() as i32;
        let first = -offset;
        if start >= first && end < first + rows {
            return false;
        }
        let want = (rows / 2 - start).clamp(0, history);
        if want == offset {
            return false;
        }
        term.scroll_display(Scroll::Delta(want - offset));
        drop(term);
        self.jumped();
        true
    }

    /// Scrolled to a whole line from elsewhere (a match, a prompt, an
    /// end): no part line above, and a wheel's glide stops.
    fn jumped(&mut self) {
        if self.sub != 0.0 {
            self.sub = 0.0;
            self.repaint = true;
        }
        self.momentum.velocity = 0.0;
        self.wheel_rest = SubpixelRest::default();
        self.stop_at_top();
    }

    /// Keep the view's rows on its bottom edge (D-1797855126): for a view whose
    /// top edge is the one that moves, so its text stays put while it's
    /// resized. Returns what to repaint.
    pub fn set_bottom_aligned(&mut self, on: bool) -> Vec<Rect> {
        if self.bottom == on {
            return Vec::new();
        }
        self.bottom = on;
        self.align();
        if std::mem::take(&mut self.repaint) {
            vec![self.bounds]
        } else {
            Vec::new()
        }
    }

    /// Whether the rows sit on the view's bottom edge.
    pub fn bottom_aligned(&self) -> bool {
        self.bottom
    }

    /// Work out `lead` again: after output, a resize, or a move to or from
    /// the bottom. Text that doesn't reach the screen's foot (a new
    /// terminal's, a cleared one's) hangs from the view's top instead: rows
    /// come and go under it, so that's where it's still.
    fn align(&mut self) {
        let lead = if self.bottom {
            let term = self.session.term.lock();
            let grid = term.grid();
            let history = grid.history_size();
            let hangs = if term.mode().contains(TermMode::ALT_SCREEN) {
                false
            } else {
                if self
                    .top
                    .is_some_and(|at| history > at || (history >= HISTORY && foot_used(grid)))
                {
                    self.top = None;
                }
                if history > 0 && self.top.is_none() && cleared(grid) {
                    self.top = Some(history);
                }
                self.top = self.top.map(|at| at.min(history));
                history == 0 || self.top.is_some()
            };
            if hangs {
                0.0
            } else {
                let s = self.device_scale();
                let rows = self.session.size.rows as f32 * self.line_h;
                (((self.bounds.h - 2.0 * PAD - rows) * s).round() / s).max(0.0)
            }
        } else {
            self.top = None;
            0.0
        };
        if lead != self.lead {
            self.lead = lead;
            self.repaint = true;
        }
        self.stop_at_top();
    }

    /// Never scrolled past the scrollback's first line: at the very top it
    /// is at the view's top edge, with no gap where `lead` is.
    fn stop_at_top(&mut self) {
        if self.pos() < -1e-3 {
            self.set_pos(0.0);
            self.repaint = true;
        }
    }

    /// Clear the terminal (⌘K, S12; [`Session::clear`]). Returns what to
    /// repaint.
    pub fn clear(&mut self) -> Vec<Rect> {
        if !self.session.clear() {
            return Vec::new();
        }
        // The line being typed stays known (D-855): its line kept its id.
        self.jumped();
        self.align();
        self.rows.clear();
        let _ = self.damage();
        vec![self.bounds]
    }

    /// ⌘↑ / ⌘↓ (S21): the view scrolled to the previous or next
    /// command's prompt; the area to repaint (none: no command there).
    pub fn jump_command(&mut self, next: bool) -> Vec<Rect> {
        if !self.session.jump_command(next) {
            return Vec::new();
        }
        self.jumped();
        self.rows.clear();
        let _ = self.damage();
        vec![self.bounds]
    }

    /// A right-click asked for the context menu since the last call, there
    /// (window px).
    pub fn take_menu(&mut self) -> Option<(f32, f32)> {
        self.menu.take()
    }

    /// What the user sent to the program since the last call (S12).
    pub fn take_input(&mut self) -> Option<Input> {
        self.input.take()
    }

    /// Type `text` into the program as if typed (completion's choice).
    pub fn type_text(&mut self, text: &str) {
        self.send(text.as_bytes().to_vec());
        self.input = Some(Input::Other);
    }

    /// Paste `text` (a dropped file's path, S12): bracketed when the
    /// program asks.
    pub fn paste_text(&mut self, text: &str) {
        self.paste(text);
    }

    /// The selection's text, if any (Find starts with it).
    pub fn selected_text(&self) -> Option<String> {
        self.session.term.lock().selection_to_string()
    }

    /// Whether the selection holds anything (Copy in the menu).
    pub fn has_selection(&self) -> bool {
        self.session
            .term
            .lock()
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }

    /// Whether a full-screen program has the alternate screen (Clear does
    /// nothing then).
    pub fn on_alternate_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    /// The command line typed at the shell's prompt so far, up to the
    /// cursor, and the cursor's cell (window px): completion's (S12).
    /// `None` while a command runs, on the alternate screen, or when where
    /// the line starts isn't known (nothing typed at this prompt yet).
    pub fn command_line(&self) -> Option<(String, Rect)> {
        let (abs, col) = self.command_start?;
        if self.session.busy() || self.session.exited {
            return None;
        }
        let term = self.session.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let grid = term.grid();
        let line = abs - self.session.line_base(grid);
        let cursor = grid.cursor.point;
        if line < grid.topmost_line().0 as i64
            || (line, col) > (cursor.line.0 as i64, cursor.column.0)
        {
            return None;
        }
        let start = Point::new(Line(line as i32), Column(col));
        let text = if (line, col) == (cursor.line.0 as i64, cursor.column.0) {
            String::new()
        } else {
            let end = if cursor.column.0 == 0 {
                Point::new(cursor.line - 1, grid.last_column())
            } else {
                Point::new(cursor.line, cursor.column - 1)
            };
            term.bounds_to_string(start, end)
        };
        let offset = grid.display_offset() as i32;
        let row = cursor.line.0 + offset;
        drop(term);
        // A wrapped line's text has no line breaks of its own.
        let text = text.replace('\n', "");
        let x = ((self.bounds.x + PAD) * self.scale.max(1.0)).round() / self.scale.max(1.0);
        let rect = Rect::new(
            x + cursor.column.0 as f32 * self.char_w,
            self.row_y(row),
            self.char_w,
            self.line_h,
        );
        Some((text, rect))
    }

    /// Which command lines the IDE can run (S21): one that it can is
    /// underlined as it's typed, with `run_with_ide` on.
    pub fn set_ide_commands(&mut self, f: impl Fn(&str) -> bool + 'static) {
        self.ide_commands = Some(Box::new(f));
    }

    /// The command line typed, when the IDE can run it (S21): its text,
    /// and its first cell's view row and column.
    fn ide_command(&self) -> Option<(String, i32, usize)> {
        let f = self
            .ide_commands
            .as_ref()
            .filter(|_| self.options.run_with_ide)?;
        let (text, _) = self.command_line()?;
        if text.trim().is_empty() || !f(text.trim()) {
            return None;
        }
        let (abs, col) = self.command_start?;
        let term = self.session.term.lock();
        let grid = term.grid();
        let row = self.session.grid_line(grid, abs)? + grid.display_offset() as i32;
        Some((text, row, col))
    }

    /// The width of a cell (logical px): completion's popup lines up with
    /// the word.
    pub fn cell_width(&self) -> f32 {
        self.char_w
    }

    /// How it looks and behaves (D-453); whether that changed (then it
    /// repaints and fits its grid again on its next frame).
    pub fn set_options(&mut self, options: &TerminalOptions) -> bool {
        if *options == self.options {
            return false;
        }
        self.options = options.clone();
        let fonts: Vec<&str> = [options.font.trim(), options.fallback_font.trim()]
            .into_iter()
            .filter(|f| !f.is_empty())
            .chain([FONT])
            .collect();
        self.style.family = fonts.join(", ").into();
        self.style.size = options.font_size.clamp(6.0, 72.0);
        // Measured and fitted again on the next frame.
        self.scale = 0.0;
        self.bounds = Rect::default();
        self.rows.clear();
        let shape = match options.cursor {
            CursorStyle::Block => CursorShape::Block,
            CursorStyle::Underline => CursorShape::Underline,
            CursorStyle::Bar => CursorShape::Beam,
        };
        self.session.term.lock().set_options(Config {
            scrolling_history: HISTORY,
            default_cursor_style: alacritty_terminal::vte::ansi::CursorStyle {
                shape,
                blinking: false,
            },
            ..Default::default()
        });
        true
    }

    /// Escape asked to leave for the editor since the last call (with
    /// `escape_to_editor` on; D-453).
    pub fn take_leave(&mut self) -> bool {
        std::mem::take(&mut self.leave)
    }

    /// Where file links open (the editor).
    pub fn on_open_file(
        mut self,
        f: impl FnMut(std::path::PathBuf, Option<(u32, u32)>) + 'static,
    ) -> Self {
        self.on_open_file = Some(Box::new(f));
        self
    }

    /// A view row's characters, one per column.
    fn row_chars(&self, row: i32) -> Vec<char> {
        let term = self.session.term.lock();
        let grid = term.grid();
        let line = Line(row - grid.display_offset() as i32);
        (0..grid.columns())
            .map(|c| {
                let cell = &grid[line][Column(c)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) || cell.c == '\t' {
                    ' '
                } else {
                    cell.c
                }
            })
            .collect()
    }

    /// The link at a visible row and column: a program's own hyperlink
    /// (OSC 8) first, else one found in the text.
    fn link_at(&self, row: i32, col: usize) -> Option<(std::ops::Range<usize>, LinkTarget)> {
        // Off in the settings (D-453).
        if !self.options.links {
            return None;
        }
        {
            let term = self.session.term.lock();
            let grid = term.grid();
            let line = Line(row - grid.display_offset() as i32);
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

    /// The column and view row under `pos` (the row -1 when it's the
    /// one part shown above the top row), kept to the lines there are.
    fn cell_at(&self, pos: (f32, f32)) -> (usize, i32) {
        let col = ((pos.0 - self.bounds.x - PAD).max(0.0) / self.char_w) as usize;
        let (offset, history) = {
            let term = self.session.term.lock();
            let grid = term.grid();
            (grid.display_offset() as i32, grid.history_size() as i32)
        };
        let rows = self.session.size.rows as i32;
        let row = self
            .row_at(pos.1)
            .clamp(offset - history, (rows - 1 + offset).max(offset - history));
        (col.min(self.session.size.cols.saturating_sub(1)), row)
    }

    /// The screen's row and column under `pos`, for a program told about
    /// the mouse (it knows only its screen).
    fn screen_cell_at(&self, pos: (f32, f32)) -> (usize, usize) {
        let (col, row) = self.cell_at(pos);
        let last = self.session.size.rows.saturating_sub(1);
        (col, (row.max(0) as usize).min(last))
    }

    /// Device pixels per logical one, for snapping (below 1 too, D-1052).
    fn device_scale(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    /// The rows' area: below the top margin, which stays put; a row
    /// scrolled part out of view slides under it.
    fn rows_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y + PAD, b.w, (b.h - PAD).max(0.0))
    }

    /// The top of view row `row`: 0 is the top row at alacritty's display
    /// offset, -1 the one above it, part shown while `sub` or `lead` isn't
    /// 0 (and -2, with both).
    fn row_y(&self, row: i32) -> f32 {
        self.bounds.y + PAD + self.lead + self.sub + row as f32 * self.line_h
    }

    /// The view row at `y` (unclamped).
    fn row_at(&self, y: f32) -> i32 {
        ((y - self.bounds.y - PAD - self.lead - self.sub) / self.line_h).floor() as i32
    }

    /// The view's place in the scrollback (D-1797339683): px from the
    /// scrollback's top to the view's.
    fn pos(&self) -> f32 {
        let term = self.session.term.lock();
        let grid = term.grid();
        let lines = grid.history_size() - grid.display_offset();
        // `lead` shows the scrollback's end, when there is any.
        let lead = if grid.history_size() > 0 {
            self.lead
        } else {
            0.0
        };
        lines as f32 * self.line_h - self.sub - lead
    }

    /// Put the view's top `y` px into the scrollback (clamped, whole
    /// device pixels): the whole lines go to alacritty's display offset,
    /// the rest to `sub`. Returns how far it moved.
    fn set_pos(&mut self, y: f32) -> f32 {
        let before = self.pos();
        let s = self.device_scale();
        // In device pixels, where a line is a whole number of them.
        let line = (self.line_h * s).round().max(1.0) as i64;
        let mut term = self.session.term.lock();
        let history = term.grid().history_size() as i64;
        let lead = if history > 0 {
            (self.lead * s).round() as i64
        } else {
            0
        };
        // Where the top row goes: `lead` under the view's top.
        let y = ((y.max(0.0) * s).round() as i64 + lead).min(history * line);
        // The lines above the top row, and how much of the one above it
        // shows.
        let above = (y + line - 1) / line;
        let sub = above * line - y;
        let want = (history - above) as i32;
        let now = term.grid().display_offset() as i32;
        if want != now {
            term.scroll_display(Scroll::Delta(want - now));
        }
        drop(term);
        self.sub = sub as f32 / s;
        self.pos() - before
    }

    /// Scroll by `d` px (down the scrollback: positive), as a scroll view
    /// does (D-1797339683): what's drawn moves (`scroll_rect`) and only
    /// the exposed strip and the bar's column repaint. Returns how far it
    /// moved.
    fn scroll_by(&mut self, cx: &mut EventCx, d: f32) -> f32 {
        // What's waiting to repaint does so where it is, then moves with
        // the pixels; the ⌘-hovered link's row would move from under the
        // mouse. Clear of the bar's column, which repaints whole below: a
        // row meeting it would merge into one rect over everything.
        let column = self.bar_column();
        let beside = |r: Rect| Rect::new(r.x, r.y, (column.x - r.x).max(0.0), r.h);
        for r in self.damage() {
            cx.set_needs_display_in(beside(r));
        }
        if let Some((row, ..)) = self.hover_link.take() {
            cx.set_needs_display_in(beside(self.row_rect(row)));
        }
        let moved = self.set_pos(self.pos() + d);
        if moved == 0.0 {
            return 0.0;
        }
        // alacritty counts a new display offset as everything changed: the
        // blit carries what's drawn instead.
        let mut term = self.session.term.lock();
        term.reset_damage();
        let grid = term.grid();
        self.bar_drawn = (grid.history_size(), grid.display_offset());
        drop(term);
        let area = self.rows_rect();
        // Clear of the bar's column too, which repaints on its own.
        let blit = Rect::new(area.x, area.y, (column.x - area.x).max(0.0), area.h);
        cx.scroll_rect(blit, 0.0, -moved);
        self.bars.wake_v();
        cx.set_needs_display_in(column);
        moved
    }

    /// The scrollbar's column, at the right edge.
    fn bar_column(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x + (b.w - BAR).max(0.0), b.y, BAR.min(b.w), b.h)
    }

    /// The view onto the scrollback, for the scrollbar: the history above
    /// the screen, the view's top `pos` px into it.
    fn geometry(&self) -> Geometry {
        let history = (self.session.history_size() as f32 * self.line_h - self.lead).max(0.0);
        Geometry {
            view: self.bounds,
            content: (self.bounds.w, self.bounds.h + history),
            offset: (0.0, self.pos()),
        }
    }

    fn row_rect(&self, row: i32) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, self.row_y(row), b.w, self.line_h)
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
            && self.options.mouse_reporting
            && self.mode().intersects(
                TermMode::MOUSE_REPORT_CLICK | TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
            )
    }

    fn report(&self, button: u8, pos: (f32, f32), pressed: bool) {
        let sgr = self.mode().contains(TermMode::SGR_MOUSE);
        self.session
            .write(mouse_report(sgr, button, self.screen_cell_at(pos), pressed));
    }

    /// After a wake: take the shell's output. Returns the rects to repaint
    /// (the rows that changed).
    pub fn poll(&mut self) -> Vec<Rect> {
        if !self.session.drain() {
            return Vec::new();
        }
        // Output: the caret shows again and blinking restarts.
        self.blink_epoch = std::time::Instant::now();
        self.align();
        self.damage()
    }

    /// The rows the terminal says changed, as rects, and reset its damage.
    fn damage(&mut self) -> Vec<Rect> {
        let full = std::mem::take(&mut self.repaint);
        let mut term = self.session.term.lock();
        let rows = self.session.size.rows as i32;
        let rects = match term.damage() {
            _ if full => vec![self.bounds],
            TermDamage::Full => vec![self.bounds],
            TermDamage::Partial(lines) => {
                let b = self.bounds;
                let top = b.y + PAD + self.lead + self.sub;
                let mut rects: Vec<Rect> = lines
                    .map(|d| Rect::new(b.x, top + d.line as f32 * self.line_h, b.w, self.line_h))
                    .collect();
                // alacritty tells only of the rows at its display offset:
                // scrolled up, the screen's lines below them (part shown
                // under the last row) may have changed too.
                if !rects.is_empty() && term.grid().display_offset() > 0 {
                    let y = top + rows as f32 * self.line_h;
                    rects.push(Rect::new(b.x, y, b.w, (b.y + b.h - y).max(0.0)));
                }
                rects
            }
        };
        // Output scrolled into the history (no rows change while scrolled
        // up): the thumb moved or shrank.
        let grid = term.grid();
        let bar = (grid.history_size(), grid.display_offset());
        term.reset_damage();
        drop(term);
        let mut rects = rects;
        if bar != self.bar_drawn {
            // Scrolled through the history: the bar shows a while (D-240);
            // output arriving alone doesn't show it.
            if bar.1 != self.bar_drawn.1 {
                self.bars.wake_v();
            }
            self.bar_drawn = bar;
            let b = self.bounds;
            rects.push(Rect::new(
                b.x + (b.w - BAR).max(0.0),
                b.y,
                BAR.min(b.w),
                b.h,
            ));
        }
        rects
    }

    fn mode(&self) -> TermMode {
        *self.session.term.lock().mode()
    }

    /// Type: back to the bottom of the scrollback, then send.
    fn send(&mut self, bytes: Vec<u8>) {
        self.blink_epoch = std::time::Instant::now();
        self.note_input(&bytes);
        self.session.term.lock().scroll_display(Scroll::Bottom);
        self.jumped();
        self.session.write(bytes);
    }

    /// What `bytes` sent are, for completion (S12): typed characters, a
    /// backspace, or something else; and the command line's start, the
    /// cursor when the first key goes to the shell at its prompt.
    fn note_input(&mut self, bytes: &[u8]) {
        let kind = if bytes == b"\x7f" || bytes == b"\x08" {
            Input::Delete
        } else if !bytes.is_empty() && bytes.iter().all(|&b| b >= 0x20 && b != 0x7f) {
            Input::Text
        } else {
            Input::Other
        };
        self.input = Some(kind);
        if self.command_start.is_none() && !self.session.busy() {
            let term = self.session.term.lock();
            if !term.mode().contains(TermMode::ALT_SCREEN) {
                let grid = term.grid();
                let c = grid.cursor.point;
                self.command_start =
                    Some((self.session.line_base(grid) + c.line.0 as i64, c.column.0));
            }
        }
        // A line sent, interrupted or the screen redrawn: the next prompt
        // starts afresh.
        if bytes
            .iter()
            .any(|&b| matches!(b, b'\r' | b'\n' | 0x03 | 0x04 | 0x0c | 0x15))
        {
            self.command_start = None;
        }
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
        let col = (x as usize).min(self.session.size.cols.saturating_sub(1));
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        // Any line drawn, the one part shown above the top row too.
        let grid = term.grid();
        let offset = grid.display_offset() as i32;
        let line =
            (self.row_at(pos.1) - offset).clamp(grid.topmost_line().0, grid.bottommost_line().0);
        (Point::new(Line(line), Column(col)), side)
    }

    /// Fit the grid to the widget, and its rows in it.
    fn fit(&mut self) {
        self.fit_grid();
        self.align();
    }

    fn fit_grid(&mut self) {
        let cols = ((self.bounds.w - 2.0 * PAD) / self.char_w).floor().max(2.0) as usize;
        let rows = ((self.bounds.h - 2.0 * PAD) / self.line_h).floor().max(1.0) as usize;
        let cell = (self.char_w.round() as u16, self.line_h.round() as u16);
        let size = Size { cols, rows };
        if size == self.session.size && cell == self.session.cell {
            return;
        }
        // The command line's start, as cells back from the cursor: what's
        // typed wraps on as one line when the grid reflows (D-855).
        let back = self.command_start.and_then(|(id, col)| {
            let term = self.session.term.lock();
            let grid = term.grid();
            let line = self.session.grid_line(grid, id)? as i64;
            let c = grid.cursor.point;
            let cols = grid.columns() as i64;
            Some((c.line.0 as i64 - line) * cols + c.column.0 as i64 - col as i64)
                .filter(|&b| b >= 0)
        });
        // Sitting on the bottom edge (D-1797855126): the lines at the view's
        // foot stay there, scrolled up too, and text with room under it
        // stays at the top.
        let was = self.session.size;
        let (offset, pushed, alt) = {
            let term = self.session.term.lock();
            let grid = term.grid();
            (
                grid.display_offset() as i32,
                grid.cursor.point.line.0 >= size.rows as i32,
                term.mode().contains(TermMode::ALT_SCREEN),
            )
        };
        self.session
            .resize(size, cell, self.bottom && self.top.is_some());
        if self.bottom && !alt {
            let mut term = self.session.term.lock();
            let history = term.grid().history_size();
            if size.cols == was.cols {
                let now = term.grid().display_offset() as i32;
                term.scroll_display(Scroll::Delta(offset - now));
                if size.rows < was.rows {
                    self.top = (!pushed).then_some(history);
                }
            }
            self.top = self.top.map(|_| history);
        }
        self.command_start = back.and_then(|back| {
            let term = self.session.term.lock();
            let grid = term.grid();
            let c = grid.cursor.point;
            let cols = grid.columns() as i64;
            let at = c.line.0 as i64 * cols + c.column.0 as i64 - back;
            let line = at.div_euclid(cols);
            (line >= grid.topmost_line().0 as i64).then(|| {
                (
                    self.session.line_base(grid) + line,
                    at.rem_euclid(cols) as usize,
                )
            })
        });
    }

    fn paste(&mut self, text: &str) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.send(paste_bytes(text, bracketed).into_bytes());
    }
}

/// What a ⌘-hovered link's tooltip says (S19): where it goes.
pub fn link_tip(target: &LinkTarget, cwd: &std::path::Path) -> String {
    match target {
        LinkTarget::Url(u) => format!("Open {u} (⌘-click)"),
        LinkTarget::File { path, line, .. } => {
            let p = std::path::Path::new(path);
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            if full.is_dir() {
                format!("Show the folder {path} (⌘-click)")
            } else if let Some(l) = line {
                format!("Open {path} at line {l} (⌘-click)")
            } else {
                format!("Open {path} (⌘-click)")
            }
        }
    }
}

impl Widget for TerminalView {
    /// A ⌘-hovered link says where it goes (S19).
    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.hover_link
            .as_ref()
            .map(|(_, _, t)| link_tip(t, &self.session.cwd))
    }

    /// Rows shaped in the old theme's default colour (D-339).
    fn theme_changed(&mut self) {
        self.rows.iter_mut().for_each(|r| *r = None);
    }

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
                .shape_line("0000000000", &[], FOREGROUND.get(), &self.style, s);
            // Wider columns by the setting (S21), a whole device pixel
            // more each so the grid stays on pixels.
            let natural_w = m.width / 10.0;
            self.extra_w = (natural_w * (self.options.column_width.clamp(0.5, 3.0) - 1.0)).round();
            self.cell_w = natural_w;
            self.char_w = (natural_w + self.extra_w) / s;
            // Taller lines by the setting (D-453), the text centred in
            // them on a whole device pixel.
            let natural = m.height.round();
            let tall = (m.height * self.options.line_height.clamp(0.8, 3.0)).round();
            self.line_h = tall.max(1.0) / s;
            self.baseline = (m.baseline + ((tall - natural) / 2.0).round()) / s;
        }
        if self.bounds != b {
            self.bounds = b;
            // (All of it is being drawn already.)
            let repaint = self.repaint;
            self.fit();
            self.repaint = repaint;
        }
        cx.scene.quad(Quad::fill(b, theme::BG.get()));
        let focused = cx.is_focused() && cx.is_window_focused();
        self.focused = focused;
        // A command the IDE can run (S21), underlined.
        let ide_command = if focused { self.ide_command() } else { None };
        // Where the rows go (D-1797339683): alacritty's display offset in
        // whole lines, and `sub` px more of the line above the top row.
        let term = self.session.term.lock();
        let content = term.renderable_content();
        let grid = term.grid();
        let offset = content.display_offset as i32;
        let history = grid.history_size() as i32;
        if offset >= history || self.sub >= self.line_h {
            self.sub = 0.0;
        }
        let lh = self.line_h;
        let top = b.y + PAD + self.lead + self.sub;
        let area = Rect::new(b.x, b.y + PAD, b.w, (b.h - PAD).max(0.0));
        let (cols, rows) = (grid.columns(), self.session.size.rows);
        // The view rows drawn: from those part shown above the top row,
        // to the last line there is or the bottom edge, whichever's first.
        let above = ((self.lead + self.sub) / lh - 1e-3).ceil().max(0.0) as i32;
        let first = -above.min((history - offset).max(0));
        let below = ((b.y + b.h - top) / lh).ceil() as i32;
        let last = (below - 1).min(rows as i32 - 1 + offset);
        let count = (last - first + 1).max(0) as usize;
        let selection = content.selection;
        let cursor = content.cursor;
        let colors = content.colors;
        // The search's matches on screen (S12), as each row's column
        // ranges.
        // Matches are kept by their lines' ids (D-855), so they move with
        // the text as output scrolls it, until the next search.
        let mut found: Vec<Vec<(usize, usize)>> = vec![Vec::new(); count];
        if !self.search.is_empty() && count > 0 {
            let base = self.session.line_base(grid);
            let first_id = base - offset as i64 + first as i64;
            let last_id = first_id + count as i64 - 1;
            let from = self.search.partition_point(|f| f.end.line < first_id);
            for f in self.search[from..]
                .iter()
                .take_while(|f| f.start.line <= last_id)
            {
                for line in f.start.line.max(first_id)..=f.end.line.min(last_id) {
                    let a = if line == f.start.line { f.start.col } else { 0 };
                    let b = if line == f.end.line {
                        f.end.col
                    } else {
                        cols.saturating_sub(1)
                    };
                    found[(line - first_id) as usize].push((a, b));
                }
            }
        }
        // Rows of (char, fg, bg, flags), for the rows this frame repaints
        // (the rest are left as drawn).
        let mut cells_of: Vec<Vec<CellDraw>> = vec![Vec::new(); count];
        for (i, cells) in cells_of.iter_mut().enumerate() {
            let r = first + i as i32;
            if !cx.scene.shows(Rect::new(b.x, top + r as f32 * lh, b.w, lh)) {
                continue;
            }
            let line = Line(r - offset);
            let row = &grid[line];
            cells.reserve(cols);
            for col in 0..cols {
                let cell = &row[Column(col)];
                let point = Point::new(line, Column(col));
                let mut fg = resolve(cell.fg, colors);
                let mut bg = resolve(cell.bg, colors);
                if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                    fg = fg.or(Some(theme::BG.get()));
                    bg = bg.or(Some(FOREGROUND.get()));
                }
                if found[i].iter().any(|&(a, b)| a <= col && col <= b) {
                    bg = Some(theme::SEARCH_MATCH.get());
                }
                if selection.is_some_and(|r| r.contains(point)) {
                    bg = Some(theme::SELECTION.get());
                }
                // A tab's first cell holds `\t` (so copying keeps the tab,
                // alacritty's way): it draws as space, not a missing glyph.
                let c = if cell.flags.contains(Flags::HIDDEN) || cell.c == '\t' {
                    ' '
                } else {
                    cell.c
                };
                cells.push((c, fg, bg, cell.flags));
            }
        }
        drop(term);
        // Command blocks' marks on the rows drawn (S21).
        let marks = if self.options.separators {
            self.session.mark_rows_in(first..last + 1)
        } else {
            Vec::new()
        };
        self.rows.resize_with(count, || None);
        self.rows.truncate(count);
        let x0 = ((b.x + PAD) * s).round() / s;
        // Nothing drawn over the top margin: a row part scrolled out of
        // view slides under it.
        cx.scene.push_clip(area);
        for (i, cells) in cells_of.iter().enumerate() {
            let r = first + i as i32;
            let y = top + r as f32 * lh;
            // Backgrounds, merged into runs of one colour.
            let mut run: Option<(usize, Color)> = None;
            for (k, cell) in cells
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
                                (k - start) as f32 * self.char_w,
                                self.line_h,
                            );
                            cx.scene.quad(Quad::fill(r, c));
                        }
                        run = bg.map(|c| (k, c));
                    }
                }
            }
            // Text: the row as one line, styled in byte ranges.
            let mut text = String::with_capacity(cells.len());
            let mut spans: Vec<(std::ops::Range<usize>, SpanStyle)> = Vec::new();
            let min_contrast = self.options.min_contrast;
            for &(c, fg, bg, flags) in cells {
                if flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let start = text.len();
                text.push(if c == '\0' { ' ' } else { c });
                let mut color = fg.unwrap_or(FOREGROUND.get());
                // Readable on its background (D-453).
                if let Some(ratio) = min_contrast.filter(|_| !keeps_its_colour(c)) {
                    color = with_contrast(color, bg.unwrap_or(theme::BG.get()), ratio);
                }
                let style = SpanStyle {
                    color,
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
            // Shaped already, here or on another row (a scroll moved it):
            // taken from there, what was here kept for that row's text.
            if self.rows[i].as_ref().is_none_or(|row| row.key != key) {
                match self
                    .rows
                    .iter()
                    .position(|row| row.as_ref().is_some_and(|row| row.key == key))
                {
                    Some(j) => self.rows.swap(i, j),
                    None => {
                        let mut line = cx.text.shape_line_styled(
                            &text,
                            &spans,
                            FOREGROUND.get(),
                            &self.style,
                            s,
                        );
                        line.widen_cells(self.cell_w, self.extra_w);
                        self.rows[i] = Some(Row { key, line });
                    }
                }
            }
            if let Some(row) = &self.rows[i] {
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
        if let Some((text, row, col)) = ide_command.filter(|c| (first..=last).contains(&c.1)) {
            let room = self.session.size.cols.saturating_sub(col);
            let cols = text.trim_end().chars().count().min(room);
            let y = ((top + (row + 1) as f32 * lh) * s).round() / s - 1.0 / s;
            let x = ((b.x + PAD) * s).round() / s + col as f32 * self.char_w;
            cx.scene.quad(Quad::fill(
                Rect::new(x, y, cols as f32 * self.char_w, (1.0 / s).max(1.0)),
                theme::LINK.get(),
            ));
        }
        // Separators between commands (S21): a hairline over each
        // prompt but the first, red over one after a failed command.
        for (r, exit) in marks {
            // The first prompt (no command before it): no line.
            let Some(exit) = exit else { continue };
            let y = ((top + r as f32 * lh) * s).round() / s;
            let color = match exit {
                code if code != 0 => theme::ERROR.get().with_alpha(0.7),
                _ => theme::SEPARATOR.get(),
            };
            cx.scene.quad(Quad::fill(
                Rect::new(b.x, y, b.w, (1.0 / s).max(1.0)),
                color,
            ));
        }
        // The ⌘-hovered link, underlined.
        if let Some((row, cols, _)) = &self.hover_link
            && (first..=last).contains(row)
        {
            let y = top + *row as f32 * lh + self.baseline + 2.0;
            let r = Rect::new(
                x0 + cols.start as f32 * self.char_w,
                (y * s).round() / s,
                (cols.end - cols.start) as f32 * self.char_w,
                1.0,
            );
            cx.scene.quad(Quad::fill(r, theme::TERMINAL_LINK.get()));
        }
        // The cursor, unless scrolled away or hidden; blinking while focused
        // (timed redraws of its cell only).
        let row = cursor.point.line.0 + offset;
        let shown = (first..=last).contains(&row);
        let visible = if focused {
            let elapsed = self.blink_epoch.elapsed();
            let phase = elapsed.as_millis() / BLINK.as_millis();
            if shown {
                let next = self.blink_epoch + BLINK * (phase as u32 + 1);
                let x = x0 + cursor.point.column.0 as f32 * self.char_w;
                let y = top + row as f32 * lh;
                cx.set_needs_display_in_at(Rect::new(x, y, self.char_w, self.line_h), next);
            }
            phase.is_multiple_of(2)
        } else {
            true
        };
        if visible && cursor.shape != CursorShape::Hidden && shown {
            let x = x0 + cursor.point.column.0 as f32 * self.char_w;
            let y = top + row as f32 * lh;
            let r = Rect::new(x, y, self.char_w, self.line_h);
            let caret = theme::CARET;
            match (cursor.shape, focused) {
                (CursorShape::Beam, _) => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(x, y, 2.0 / s.max(1.0) * 1.0, self.line_h),
                        caret.get(),
                    ));
                }
                (CursorShape::Underline, _) => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(x, y + self.line_h - 2.0, self.char_w, 2.0),
                        caret.get(),
                    ));
                }
                (_, true) => {
                    cx.scene.quad(Quad::fill(r, caret.with_alpha(0.75)));
                }
                (_, false) => {
                    cx.scene.quad(
                        Quad::fill(r, Color::rgba(0.0, 0.0, 0.0, 0.0)).border(1.0, caret.get()),
                    );
                }
            }
        }
        cx.scene.pop_clip();
        let g = self.geometry();
        self.bars.draw(cx.scene, &g);
        // Its column repaints when the bar hides (D-240).
        if let Some(at) = self.bars.v_hides_at(&g) {
            cx.set_needs_display_in_at(self.bar_column(), at);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let handled = self.handle_event(cx, event);
        self.repaint_if_asked(cx);
        handled
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let handled = self.handle_action(cx, action);
        self.repaint_if_asked(cx);
        handled
    }

    /// A wheel's glide (D-140), a frame's step at a time.
    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let d = self
            .wheel_rest
            .take(self.momentum.step_at(dt, oxide_ui::anim::WHEEL_RATE));
        if d != 0.0 {
            let moved = self.scroll_by(cx, d);
            self.wheel_rest.keep(d, moved);
        }
        self.momentum.velocity != 0.0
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

    fn claims(&self, pos: (f32, f32)) -> bool {
        self.bars.hit(&self.geometry(), pos)
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn claims_keystroke(&self, keystroke: &oxide_ui::kit::Keystroke, actions: &[Action]) -> bool {
        claims(&self.options, keystroke, actions)
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        let term = self.session.term.lock();
        let c = term.grid().cursor.point;
        let row = c.line.0 + term.grid().display_offset() as i32;
        drop(term);
        Some(Rect::new(
            self.bounds.x + PAD + c.column.0 as f32 * self.char_w,
            self.row_y(row),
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

impl TerminalView {
    /// What changed every row without alacritty knowing (the part-line
    /// offset gone back to a whole line) repaints it all.
    fn repaint_if_asked(&mut self, cx: &mut EventCx) {
        if std::mem::take(&mut self.repaint) {
            cx.set_needs_display();
        }
    }

    fn handle_event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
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
                // Escape to the editor (D-453).
                if self.options.escape_to_editor
                    && key.logical_key == Key::Named(NamedKey::Escape)
                    && !m.control_key()
                    && !m.alt_key()
                    && !m.shift_key()
                {
                    self.leave = true;
                    return true;
                }
                // ⌥ as Meta for characters too (D-453): Esc and the key
                // as typed without ⌥.
                if self.options.option_as_meta
                    && m.alt_key()
                    && !m.control_key()
                    && let Some(base) = without_modifiers(key)
                {
                    let mut bytes = vec![0x1b];
                    bytes.extend(base.into_bytes());
                    self.send(bytes);
                    return true;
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
                // Near the right edge: the bar shows (D-240).
                let b = self.bounds;
                if pos.0 >= b.x + b.w - 2.0 * BAR {
                    let shown = self.bars.v_track(&self.geometry()).is_some();
                    self.bars.wake_v();
                    if !shown {
                        cx.set_needs_display_in(Rect::new(b.x + b.w - BAR, b.y, BAR, b.h));
                    }
                }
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
            Event::Magnify { .. }
            | Event::FilesOver { .. }
            | Event::FilesLeft
            | Event::FilesDropped { .. }
            | Event::DragTaken => false,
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
            Event::Scroll { dy, precise, .. } => {
                let mode = self.mode();
                if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL)
                {
                    self.scroll_acc += dy / self.line_h;
                    let lines = self.scroll_acc.trunc() as i32;
                    self.scroll_acc -= lines as f32;
                    if lines == 0 {
                        return true;
                    }
                    // Full-screen programs (less, vim): arrows.
                    let key = if lines > 0 { "B" } else { "A" };
                    let seq = if mode.contains(TermMode::APP_CURSOR) {
                        format!("\x1bO{key}")
                    } else {
                        format!("\x1b[{key}")
                    };
                    self.session
                        .write(seq.repeat(lines.unsigned_abs() as usize).into_bytes());
                } else if *precise {
                    // A trackpad: by the pixel, as a scroll view
                    // (D-1797339683).
                    self.momentum.velocity = 0.0;
                    self.scroll_by(cx, *dy);
                } else {
                    // A wheel's notch glides (D-140), as a scroll view's.
                    self.momentum.wheel(*dy);
                    cx.request_animation();
                }
                true
            }
            // The scrollbar: grab its thumb, or page (D-187).
            Event::MouseDown { pos, .. } if self.bars.hit(&self.geometry(), *pos) => {
                let g = self.geometry();
                self.momentum.velocity = 0.0;
                if let Some((_, y)) = self.bars.press(&g, *pos) {
                    self.scroll_by(cx, y - self.pos());
                }
                cx.set_needs_display_in(self.bar_column());
                true
            }
            Event::MouseDragged { pos } if self.bars.dragging() => {
                if let Some((_, y)) = self.bars.drag(&self.geometry(), *pos) {
                    self.scroll_by(cx, y - self.pos());
                }
                true
            }
            Event::MouseUp { .. } if self.bars.release() => {
                cx.set_needs_display_in(self.bar_column());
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
                // A middle click pastes (D-453), unless the program wants it.
                if *button == winit::event::MouseButton::Middle
                    && self.options.paste_on_middle_click
                    && !self.wants_mouse(cx.modifiers().shift_key())
                {
                    if let Some(t) = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok()) {
                        self.paste(&t);
                    }
                    return true;
                }
                // A right-click: the terminal's menu (S12), unless the
                // program wants it.
                if *button == winit::event::MouseButton::Right
                    && !self.wants_mouse(cx.modifiers().shift_key())
                {
                    self.menu = Some(*pos);
                    return true;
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
                // Copied as it's made (D-453).
                let copied = self
                    .options
                    .copy_on_select
                    .then(|| term.selection_to_string())
                    .flatten();
                drop(term);
                if let (Some(t), Some(cb)) = (copied, &mut self.clipboard) {
                    let _ = cb.set_text(t);
                }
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

    fn handle_action(&mut self, cx: &mut EventCx, action: &Action) -> bool {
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
            self.jumped();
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
}

#[cfg(test)]
mod tests {
    /// Override IDE shortcuts (S21).
    #[test]
    fn the_shell_gets_the_ides_keys_but_those_kept() {
        use super::{Action, TerminalOptions, claims};
        let ks = |cmd: bool, key: &str| oxide_ui::kit::Keystroke {
            cmd,
            ctrl: !cmd,
            alt: false,
            shift: false,
            key: key.into(),
        };
        let mut o = TerminalOptions {
            ide_actions: vec![Action::new("terminal.clear"), Action::new("toolwindow.*")],
            ..Default::default()
        };
        let a = |id: &'static str| [Action::new(id)];
        assert!(claims(&o, &ks(false, "r"), &a("ide.recentFiles")));
        assert!(
            !claims(&o, &ks(true, "r"), &a("ide.recentFiles")),
            "⌘ keys stay the IDE's"
        );
        assert!(!claims(&o, &ks(false, "k"), &a("terminal.clear")));
        assert!(!claims(&o, &ks(false, "1"), &a("toolwindow.project")));
        o.override_shortcuts = false;
        assert!(!claims(&o, &ks(false, "r"), &a("ide.recentFiles")));
    }

    /// Contrast (D-453): grey on the dark background lightened just
    /// enough for 4.5, white left alone, and a light background darkens.
    #[test]
    fn text_is_kept_readable_on_its_background() {
        let dark = Color::rgba(0.12, 0.12, 0.13, 1.0);
        let dim = Color::rgba(0.25, 0.25, 0.27, 1.0);
        let fixed = super::with_contrast(dim, dark, 4.5);
        assert!(fixed.r > dim.r, "lightened");
        assert!(fixed.r < 0.9, "not all the way to white");
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        assert_eq!(super::with_contrast(white, dark, 4.5), white);
        let light = Color::rgba(0.95, 0.95, 0.95, 1.0);
        let pale = Color::rgba(0.8, 0.8, 0.8, 1.0);
        assert!(
            super::with_contrast(pale, light, 4.5).r < pale.r,
            "darkened"
        );
        // Black text on a mid yellow darkens (towards black), it isn't
        // washed out towards white through the yellow (a prompt's segment).
        let yellow = Color::rgba(0.65, 0.54, 0.05, 1.0);
        let near_black = Color::rgba(0.3, 0.3, 0.3, 1.0);
        assert!(super::with_contrast(near_black, yellow, 4.5).r < near_black.r);
        // Powerline's arrows and box drawing keep the program's colour.
        assert!(super::keeps_its_colour('\u{e0b0}'));
        assert!(super::keeps_its_colour('\u{e0b6}'));
        assert!(super::keeps_its_colour('╭'));
        assert!(super::keeps_its_colour('█'));
        assert!(!super::keeps_its_colour('a'));
        assert!(!super::keeps_its_colour('\u{f113}'), "icons are text");
    }

    #[test]
    fn the_shell_menu_offers_installed_interactive_shells_once_each() {
        let listed = [
            "/bin/bash",
            "/bin/csh",
            "/bin/sh",
            "/bin/zsh",
            "/opt/homebrew/bin/zsh",
            "/opt/homebrew/bin/fish",
            "/usr/local/bin/nu",
            "/opt/odd/myshell",
        ];
        let exists = |p: &str| p != "/usr/local/bin/nu";
        let picked = super::pick_shells(listed.iter().map(|s| s.to_string()), None, exists);
        // The old ones left out, zsh once (the first), nu not installed.
        assert_eq!(picked, ["/bin/bash", "/bin/zsh", "/opt/homebrew/bin/fish"]);
        // The user's own is offered whatever it is.
        let picked = super::pick_shells(
            listed.iter().map(|s| s.to_string()),
            Some("/opt/odd/myshell"),
            exists,
        );
        assert_eq!(picked.last().map(String::as_str), Some("/opt/odd/myshell"));
        assert_eq!(super::shell_name("/opt/homebrew/bin/fish"), "fish");
    }

    use super::*;

    /// Folders are links too (S19), and links say where they go.
    #[test]
    fn folder_links_and_their_tips() {
        let dir = std::env::temp_dir().join(format!("oxide-term-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src/net")).unwrap();
        let exists = |p: &str| dir.join(p).exists();
        let row: Vec<char> = "see src/net/ now".chars().collect();
        let (cols, t) = find_link(&row, 6, &exists).unwrap();
        assert_eq!(cols, 4..12);
        assert_eq!(
            link_tip(&t, &dir),
            "Show the folder src/net/ (\u{2318}-click)"
        );
        let f = LinkTarget::File {
            path: "a.rs".into(),
            line: Some(3),
            col: None,
        };
        assert_eq!(link_tip(&f, &dir), "Open a.rs at line 3 (\u{2318}-click)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-850: pastes keep text, tabs and new lines (as Enter), never
    /// another control character: ⌃C, ⌃U, Escape and DEL go.
    #[test]
    fn pastes_drop_control_characters() {
        assert_eq!(paste_bytes("a\tb\r\nc\nd", false), "a\tb\rc\rd");
        assert_eq!(
            paste_bytes("x\x03\ntouch PWNED\n", false),
            "x\rtouch PWNED\r"
        );
        assert_eq!(paste_bytes("a\x15\x1b[201~b\x7f\x04", false), "a[201~b");
        assert_eq!(
            paste_bytes("a\x1b[201~\x03b", true),
            "\x1b[200~a[201~b\x1b[201~"
        );
    }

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
        assert_eq!(indexed(1), ANSI[1].get());
        assert_eq!(indexed(16), Color::hex(0x000000));
        assert_eq!(indexed(231), Color::hex(0xffffff));
        assert_eq!(indexed(232), Color::hex(0x080808));
    }

    /// A command in the foreground makes the session busy; done, it isn't.
    #[cfg(unix)]
    #[test]
    fn busy_while_a_command_runs() {
        let mut s = scratch_shell(&std::env::temp_dir(), Arc::new(|| {})).expect("spawn");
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
        let s = scratch_shell(&dir, Arc::new(|| {})).expect("spawn");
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
            found = (0..v.session.size.rows as i32).find_map(|r| {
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
    /// `git status` indents with tabs: alacritty keeps a `\t` in the tab's
    /// first cell, which once drew as a missing glyph (D-186).
    #[test]
    fn a_tab_reads_and_draws_as_spaces() {
        let mut s = Session::spawn_program(
            &std::env::temp_dir(),
            "/bin/sh",
            &["-c".into(), "printf 'a\\tb\\n'".into()],
            &[],
            "test",
            None,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !s.exited && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            s.drain();
        }
        let raw: String = {
            let term = s.term.lock();
            let row = &term.grid()[Line(0)];
            (0..9).map(|c| row[Column(c)].c).collect()
        };
        assert_eq!(raw, "a\t      b", "the grid keeps the tab for copying");
        let view = TerminalView::new(s);
        let row: String = view.row_chars(0).into_iter().take(9).collect();
        assert_eq!(row, "a       b", "what's drawn and linked: spaces");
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

    /// The command line typed at a prompt (S12): from where the first key
    /// went to the idle shell to the cursor, forgotten when it's sent.
    #[cfg(unix)]
    #[test]
    fn the_command_line_is_what_was_typed_at_the_prompt() {
        let home = std::env::temp_dir().join(format!("oxide-term-line-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let env = [
            ("HOME".to_string(), home.to_string_lossy().into_owned()),
            ("PS1".to_string(), "PROMPT$ ".to_string()),
            ("ENV".to_string(), String::new()),
            (
                "HISTFILE".to_string(),
                home.join("h").to_string_lossy().into_owned(),
            ),
        ];
        let s = Session::spawn_program(
            &home,
            "/bin/sh",
            &["-i".into()],
            &env,
            "sh",
            None,
            Arc::new(|| {}),
        )
        .expect("spawn");
        let mut v = TerminalView::new(s);
        let wait = |v: &mut TerminalView, f: &dyn Fn(&TerminalView) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                v.session.drain();
                if f(v) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        assert!(wait(&mut v, &|v| v.session.text().contains("PROMPT$")));
        assert_eq!(v.command_line(), None, "nothing typed yet");
        let here = v.session.current_dir().expect("its folder");
        assert_eq!(here.canonicalize().unwrap(), home.canonicalize().unwrap());
        v.send(b"git sw".to_vec());
        assert_eq!(v.take_input(), Some(Input::Text));
        assert!(wait(&mut v, &|v| v
            .command_line()
            .is_some_and(|(t, _)| t == "git sw")));
        v.send(b"\x7f".to_vec());
        assert_eq!(v.take_input(), Some(Input::Delete));
        assert!(wait(&mut v, &|v| v
            .command_line()
            .is_some_and(|(t, _)| t == "git s")));
        // Sent (⌃C here): forgotten until the next key.
        v.send(b"\x03".to_vec());
        assert_eq!(v.take_input(), Some(Input::Other));
        assert_eq!(v.command_line(), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A session running a quiet program, its output written as if it
    /// had printed it (no shell).
    fn quiet_session() -> Session {
        Session::spawn_program(
            &std::env::temp_dir(),
            "/bin/sh",
            &["-c".into(), "sleep 30".into()],
            &[],
            "test",
            None,
            Arc::new(|| {}),
        )
        .expect("spawn")
    }

    /// D-1797339683: the view's place is whole lines (alacritty's display
    /// offset) and a part of one (`sub`, whole device pixels), and the
    /// mouse finds the line part shown above the top row.
    #[test]
    fn the_view_scrolls_by_the_pixel() {
        let mut v = TerminalView::new(quiet_session());
        v.bounds = Rect::new(0.0, 0.0, 400.0, 10.0 * v.line_h + 2.0 * PAD);
        v.fit();
        for i in 0..100 {
            v.session.print(&format!("line {i}\r\n"));
        }
        let history = v.session.history_size() as f32;
        assert!(history > 50.0);
        let lh = v.line_h;
        let offset = |v: &TerminalView| v.session.term.lock().grid().display_offset();
        let bottom = history * lh;
        assert_eq!(v.pos(), bottom);
        // 5 px up: the line above the screen shows 5 px of itself.
        assert_eq!(v.set_pos(bottom - 5.0), -5.0);
        assert_eq!((offset(&v), v.sub), (0, 5.0));
        assert_eq!(v.row_y(-1), PAD + 5.0 - lh);
        let (point, _) = v.point_at((20.0, PAD + 2.0));
        assert_eq!(point.line, Line(-1), "the part row's line");
        let (point, _) = v.point_at((20.0, PAD + 6.0));
        assert_eq!(point.line, Line(0));
        // A whole line up: alacritty's offset, nothing part shown.
        v.set_pos(bottom - lh);
        assert_eq!((offset(&v), v.sub), (1, 0.0));
        v.set_pos(bottom - 2.5 * lh);
        assert_eq!((offset(&v), v.sub), (2, lh / 2.0));
        assert_eq!(v.pos(), bottom - 2.5 * lh);
        // Clamped at both ends, nothing part shown above the top.
        v.set_pos(-100.0);
        assert_eq!((offset(&v) as f32, v.sub, v.pos()), (history, 0.0, 0.0));
        v.set_pos(1e9);
        assert_eq!((offset(&v), v.sub, v.pos()), (0, 0.0, bottom));
        // Snapped to device pixels: at 2×, half a logical pixel.
        v.scale = 2.0;
        v.set_pos(bottom - 0.3);
        assert_eq!(v.sub, 0.5);
        // Typing goes back to the bottom, the part line gone (and all
        // of it repainted).
        v.send(Vec::new());
        assert_eq!((offset(&v), v.sub), (0, 0.0));
        assert!(v.damage().contains(&v.bounds));
    }

    /// A view on the window's bottom edge, `h` high (its top edge moves).
    fn dock(v: &mut TerminalView, h: f32) {
        v.bounds = Rect::new(0.0, 1000.0 - h, 400.0, h);
        v.fit();
    }

    /// The y of the line reading `text` in the view.
    fn y_of(v: &TerminalView, text: &str) -> f32 {
        let line = {
            let term = v.session.term.lock();
            let grid = term.grid();
            (grid.topmost_line().0..=grid.bottommost_line().0)
                .find(|&l| {
                    let row: String = (0..grid.columns())
                        .map(|c| grid[Line(l)][Column(c)].c)
                        .collect();
                    row.trim_end() == text
                })
                .map(|l| l + grid.display_offset() as i32)
        };
        v.row_y(line.unwrap_or_else(|| panic!("{text} is gone")))
    }

    /// Drag the view's top edge to each height in `to`, half a pixel at a
    /// time, checking `still` each time.
    fn drag(v: &mut TerminalView, to: &[f32], still: impl Fn(&TerminalView)) {
        for &to in to {
            while v.bounds.h != to {
                let h = v.bounds.h;
                dock(v, h + (to - h).clamp(-0.5, 0.5));
                still(v);
            }
        }
    }

    fn docked(lines: usize) -> TerminalView {
        let mut v = TerminalView::new(quiet_session());
        v.scale = 2.0;
        v.set_bottom_aligned(true);
        dock(&mut v, 200.0);
        for i in 0..lines {
            v.session.print(&format!("line {i}\r\n"));
        }
        v.session.print("$");
        v.align();
        v
    }

    /// D-1797855126: at the window's bottom, the text stays where it is as the
    /// view's top edge is dragged, at the end of the scrollback and
    /// scrolled up; what's above shows in the room over the top row.
    #[test]
    fn text_stays_put_as_a_bottom_view_is_resized() {
        let mut v = docked(100);
        let at = 1000.0 - PAD - v.line_h;
        assert_eq!(y_of(&v, "$"), at, "on the bottom edge");
        drag(&mut v, &[331.5, 90.0, 200.0], |v| {
            assert_eq!(y_of(v, "$"), at, "{} high", v.bounds.h);
            assert!(v.lead >= 0.0 && v.lead < v.line_h);
        });
        // The mouse finds the lines where they're drawn.
        dock(&mut v, 205.0);
        assert!(v.lead > 0.0);
        let (point, _) = v.point_at((20.0, v.bounds.y + PAD + 0.5));
        assert_eq!(point.line, Line(-1), "the scrollback's, over the top row");
        assert_eq!(v.row_at(y_of(&v, "line 95") + 1.0), v.row_at(at) - 5);
        // Scrolled up, by a part of a line.
        v.set_pos(v.pos() - 303.5);
        let at = y_of(&v, "line 80");
        drag(&mut v, &[331.5, 90.0, 200.0], |v| {
            assert_eq!(y_of(v, "line 80"), at, "{} high", v.bounds.h);
        });
    }

    /// D-1797855126: scrolled to the very top, the first line is at the view's
    /// top edge, whatever room there is; and the bottom is the bottom.
    #[test]
    fn a_bottom_view_scrolls_from_end_to_end() {
        let mut v = docked(100);
        dock(&mut v, 205.0);
        assert!(v.lead > 0.0);
        let end = v.pos();
        let g = v.geometry();
        assert_eq!(end, g.content.1 - g.view.h, "the bar at its foot");
        v.set_pos(-50.0);
        assert_eq!(v.pos(), 0.0);
        assert_eq!(y_of(&v, "line 0"), v.bounds.y + PAD);
        drag(&mut v, &[260.0], |v| {
            assert_eq!(y_of(v, "line 0"), v.bounds.y + PAD);
        });
        v.session.term.lock().scroll_display(Scroll::Bottom);
        v.jumped();
        v.session.term.lock().scroll_display(Scroll::Top);
        v.jumped();
        assert_eq!(y_of(&v, "line 0"), v.bounds.y + PAD, "a jump there");
        v.set_pos(1e9);
        assert_eq!(y_of(&v, "$"), 1000.0 - PAD - v.line_h);
    }

    /// D-1797855126: text that doesn't reach the foot (a new terminal's, a
    /// cleared one's) stays at the view's top, and goes to the bottom
    /// edge once it fills the screen.
    #[test]
    fn short_text_stays_at_a_bottom_views_top() {
        let top = |v: &TerminalView, text: &str| y_of(v, text) - v.bounds.y - PAD;
        let mut v = docked(2);
        drag(&mut v, &[331.5, 90.0, 205.0], |v| {
            assert_eq!(top(v, "line 0"), 0.0, "{} high", v.bounds.h);
        });
        // Down to where it doesn't fit, its end stays on the bottom edge.
        drag(&mut v, &[2.0 * PAD + 1.5 * 16.0], |_| {});
        assert_eq!(y_of(&v, "$"), 1000.0 - PAD - v.line_h);
        // Cleared by the program (⌃L), the scrollback kept.
        let mut v = docked(100);
        dock(&mut v, 205.0);
        v.session.print("\x1b[H\x1b[2J% ls");
        v.align();
        assert!(v.session.history_size() > 90);
        assert_eq!(top(&v, "% ls"), 0.0);
        drag(&mut v, &[331.5, 90.0, 205.0], |v| {
            assert_eq!(top(v, "% ls"), 0.0, "{} high", v.bounds.h);
            assert_eq!(v.session.term.lock().grid().cursor.point.line, Line(0));
        });
        // Output that doesn't fill the screen leaves it; a line scrolling
        // off puts the rows on the bottom edge.
        v.session.print("\r\na\r\nb\r\nc");
        v.align();
        assert_eq!(top(&v, "% ls"), 0.0);
        v.session.print(&"\r\nmore".repeat(20));
        v.session.print("\r\n%");
        v.align();
        assert_eq!(y_of(&v, "%"), 1000.0 - PAD - v.line_h);
        // Not at the bottom: from the top, as ever.
        v.set_bottom_aligned(false);
        assert_eq!((v.lead, v.row_y(0)), (0.0, v.bounds.y + PAD));
    }

    /// D-1797339683: a trackpad's scroll moves what's drawn (a blit) and
    /// repaints only the strip it exposes and the bar's column, not the
    /// view; a wheel's notch glides over frames.
    #[test]
    fn a_scroll_blits_and_repaints_only_the_exposed_strip() {
        use oxide_ui::kit::widgets::Panel;
        use oxide_ui::kit::{WidgetTree, taffy};
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::percent(1.0),
                height: taffy::Dimension::percent(1.0),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TerminalView::new(quiet_session()));
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((600.0, 400.0), 2.0, &mut text);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut text)
        };
        frame(&mut tree);
        let v = tree.get_mut_quiet::<TerminalView>(id).unwrap();
        for i in 0..200 {
            v.session.print(&format!("line {i}\r\n"));
        }
        let _ = v.damage();
        tree.invalidate_all();
        frame(&mut tree);
        let _ = tree.take_blits();
        assert!(tree.scroll((100.0, 100.0), 0.0, -3.0, true));
        let damage = frame(&mut tree).expect("a partial frame");
        let blits = tree.take_blits();
        assert_eq!(blits.len(), 1);
        assert_eq!(blits[0].dy, 3.0);
        let area: f32 = damage.iter().map(|r| r.w * r.h).sum();
        assert!(
            area < 600.0 * 400.0 * 0.1,
            "repainted {area} px² of {damage:?}"
        );
        let v = tree.get_mut_quiet::<TerminalView>(id).unwrap();
        assert_eq!(v.sub, 3.0);
        // A wheel's notch: nothing at once, then it glides.
        let before = v.pos();
        assert!(tree.scroll((100.0, 100.0), 0.0, -40.0, false));
        let mut frames = 0;
        while tree.update(1.0 / 120.0) {
            frames += 1;
        }
        let v = tree.get_mut_quiet::<TerminalView>(id).unwrap();
        assert!(frames > 5, "glided over {frames} frames");
        assert!(v.pos() < before - 40.0, "went up {}", before - v.pos());
    }

    /// D-855: the command line's start is kept by its line's id: it holds
    /// when what's typed wraps and scrolls with the scrollback full (a
    /// line counted from the scrollback's top then points too low), after
    /// ⌘K, and after a resize reflows the line.
    #[test]
    fn the_command_lines_start_holds_through_scrolling_clear_and_resize() {
        let mut v = TerminalView::new(quiet_session());
        for i in 0..HISTORY + 100 {
            v.session.print(&format!("output {i}\r\n"));
            if i % 500 == 0 {
                v.session.drain();
            }
        }
        assert_eq!(v.session.history_size(), HISTORY, "the scrollback is full");
        v.session.print("$ ");
        v.session.drain();
        // The first key at the prompt notes where the line starts; the
        // shell's echo, then more typing wrapping past the screen's foot.
        // (Noted without writing it: the pty would echo it at random.)
        v.note_input(b"g");
        v.session.print("git ch");
        let long = "x".repeat(200);
        v.session.print(&long);
        v.session.drain();
        let typed = format!("git ch{long}");
        assert_eq!(v.command_line().map(|(t, _)| t), Some(typed.clone()));
        // ⌘K keeps it.
        let _ = v.clear();
        assert_eq!(
            v.command_line().map(|(t, _)| t),
            Some(typed.clone()),
            "after a clear"
        );
        // Narrower: the line reflows, its start follows.
        v.bounds = Rect::new(0.0, 0.0, 40.0 * v.char_w + 2.0 * PAD, 10.0 * v.line_h);
        v.fit();
        assert_eq!(v.session.size.cols, 40);
        assert_eq!(
            v.command_line().map(|(t, _)| t),
            Some(typed),
            "after a resize"
        );
    }

    /// D-855: a search's matches are kept by their lines' ids: with the
    /// scrollback full, output scrolling them up leaves each id on its
    /// text, until the line drops off the scrollback's top.
    #[test]
    fn matches_move_with_their_text_as_output_scrolls() {
        let s = quiet_session();
        let mut s = s;
        for i in 0..HISTORY + 100 {
            let needle = if i == HISTORY { " NEEDLE" } else { "" };
            s.print(&format!("output {i}{needle}\r\n"));
            if i % 500 == 0 {
                s.drain();
            }
        }
        let find = |s: &Session| {
            s.find(&|t: &str| {
                t.find("NEEDLE")
                    .map(|b| t[..b].chars().count())
                    .into_iter()
                    .map(|a| a..a + 6)
                    .collect()
            })
        };
        let found = find(&s);
        assert_eq!(found.len(), 1);
        let f = found[0];
        let text_at = |s: &Session, f: Found| {
            let term = s.term.lock();
            let line = s.grid_line(term.grid(), f.start.line)?;
            let row = &term.grid()[Line(line)];
            Some(
                (f.start.col..=f.end.col)
                    .map(|c| row[Column(c)].c)
                    .collect::<String>(),
            )
        };
        assert_eq!(text_at(&s, f).as_deref(), Some("NEEDLE"));
        // More output: the scrollback full, its top lines dropped.
        for i in 0..50 {
            s.print(&format!("more {i}\r\n"));
            s.drain();
        }
        assert_eq!(
            text_at(&s, f).as_deref(),
            Some("NEEDLE"),
            "it moved with its text"
        );
        assert_eq!(find(&s), found, "a search again finds it by the same id");
        // Enough to push it off the scrollback's top: gone.
        for i in 0..HISTORY + 100 {
            s.print(&format!("flood {i}\r\n"));
            if i % 500 == 0 {
                s.drain();
            }
        }
        s.drain();
        assert!(!s.has_line(f.start.line));
        assert!(find(&s).is_empty());
    }

    /// ⌘K (S12): the scrollback and screen cleared, the cursor's line kept
    /// at the top.
    #[test]
    fn clear_keeps_the_cursor_line_at_the_top() {
        let mut s = Session::spawn_program(
            &std::env::temp_dir(),
            "/bin/sh",
            &["-c".into(), "sleep 5".into()],
            &[],
            "test",
            None,
            Arc::new(|| {}),
        )
        .expect("spawn");
        for i in 0..60 {
            s.print(&format!("row {i}\r\n"));
        }
        s.print("prompt> typed");
        assert!(s.history_size() > 0);
        assert!(s.clear());
        assert_eq!(s.history_size(), 0);
        assert_eq!(s.text(), "prompt> typed");
        let term = s.term.lock();
        assert_eq!(term.grid().cursor.point.line, Line(0));
        assert_eq!(term.grid().cursor.point.column, Column(13));
    }

    /// A real shell: what it prints reaches the grid.
    #[cfg(unix)]
    /// The user's shell, as the Terminal starts it, but with a scratch
    /// `HOME` and history: a test's commands never reach the real
    /// history file (they did: `~/.zsh_history`).
    fn scratch_shell(cwd: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Session> {
        let home = std::env::temp_dir().join(format!("oxide-term-home-{}", std::process::id()));
        std::fs::create_dir_all(&home)?;
        let env = [
            ("HOME".to_string(), home.to_string_lossy().into_owned()),
            ("ZDOTDIR".to_string(), home.to_string_lossy().into_owned()),
            (
                "HISTFILE".to_string(),
                home.join("history").to_string_lossy().into_owned(),
            ),
        ];
        Session::spawn_shell(cwd, None, &env, wake)
    }

    #[test]
    fn a_shell_runs_and_its_output_reaches_the_grid() {
        let (tx, rx) = channel::<()>();
        let tx = std::sync::Mutex::new(tx);
        let mut s = scratch_shell(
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
