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

/// A shell in a pseudo-terminal, and the terminal state its output builds.
pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    events: Receiver<TermEvent>,
    size: Size,
    cell: (u16, u16),
    pub title: String,
    pub exited: bool,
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
        let mut options = tty::Options {
            working_directory: Some(cwd.to_path_buf()),
            ..Default::default()
        };
        #[cfg(unix)]
        {
            options.shell = Some(tty::Shell::new(shell.clone(), vec!["-l".into()]));
        }
        #[cfg(not(unix))]
        {
            options.shell = Some(tty::Shell::new(shell.clone(), Vec::new()));
        }
        options.env.insert("TERM".into(), "xterm-256color".into());
        options.env.insert("COLORTERM".into(), "truecolor".into());
        options.env.insert("TERM_PROGRAM".into(), "OxIDE".into());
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
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        let title = Path::new(&shell)
            .file_name()
            .map_or_else(|| shell.clone(), |n| n.to_string_lossy().into_owned());
        Ok(Self {
            term,
            notifier,
            events,
            size,
            cell,
            title,
            exited: false,
            #[cfg(unix)]
            foreground,
        })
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
    fn resize(&mut self, size: Size, cell: (u16, u16)) {
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.term.lock().resize(size);
        self.notifier.on_resize(window_size(size, cell));
    }

    /// Handle what the terminal reported. Returns whether its content
    /// changed.
    fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(e) = self.events.try_recv() {
            match e {
                TermEvent::Wakeup => changed = true,
                TermEvent::Title(t) => self.title = t,
                TermEvent::ChildExit(_) | TermEvent::Exit => self.exited = true,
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
    scale: f32,
    rows: Vec<Option<Row>>,
    bounds: Rect,
    clipboard: Option<arboard::Clipboard>,
    /// Fractional scroll lines (trackpads), carried between events.
    scroll_acc: f32,
    focused: bool,
}

impl TerminalView {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            style: TextStyle {
                family: FONT.into(),
                size: 13.0,
                line_height: 1.25,
                cell_grid: true,
                weight: 400.0,
            },
            char_w: 8.0,
            line_h: 16.0,
            scale: 0.0,
            rows: Vec::new(),
            bounds: Rect::default(),
            clipboard: arboard::Clipboard::new().ok(),
            scroll_acc: 0.0,
            focused: false,
        }
    }

    /// After a wake: take the shell's output. Returns the rects to repaint
    /// (the rows that changed).
    pub fn poll(&mut self) -> Vec<Rect> {
        if !self.session.drain() {
            return Vec::new();
        }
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
            self.line_h = (m.height / s * s).round() / s;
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
                cx.text.paint_line(cx.scene, &row.line, (x0, y));
            }
        }
        // The cursor, unless scrolled away or hidden.
        let row = cursor.point.line.0 + offset;
        if cursor.shape != CursorShape::Hidden && row >= 0 && (row as usize) < rows {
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
                pos, click_count, ..
            } => {
                cx.request_focus();
                let (point, side) = self.point_at(*pos);
                let kind = match click_count {
                    2 => SelectionType::Semantic,
                    3.. => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                let mut term = self.session.term.lock();
                term.selection = (*click_count > 1 || term.selection.is_some())
                    .then(|| Selection::new(kind, point, side));
                if *click_count <= 1 {
                    term.selection = Some(Selection::new(kind, point, side));
                }
                drop(term);
                cx.set_needs_display();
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
                cx.set_needs_display();
                true
            }
            _ => false,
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
