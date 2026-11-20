//! The code editor component (Phase 0 prototype).
//!
//! Paints a [`Buffer`] with a gutter, syntax colors, selection, caret,
//! inline IME preedit, diagnostics (wavy underlines, error stripe, hover
//! tooltip) and handles keyboard/mouse input with JetBrains-style
//! shortcuts. Analysis results arrive from outside via
//! [`EditorView::set_diagnostics`]; the view never runs analysis itself
//! (DECISIONS.md D-033).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect, ShapedLine, TextStyle};
use oxide_text::{Buffer, Motion};
use oxide_ui::anim::Momentum;
use oxide_ui::text_input::Preedit;
use oxide_ui::{Cx, PaintCx, theme};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub mod highlight;

pub const LINE_HEIGHT: f32 = 20.0;
const FONT_SIZE: f32 = 13.0;
const ERROR: Color = Color::hex(0xbc3f3c);
const ERROR_STRIPE: Color = Color::hex(0x9e2927);
const SCROLLBAR: Color = Color::rgba(1.0, 1.0, 1.0, 0.12);
/// IntelliJ's default caret blink period.
const BLINK: Duration = Duration::from_millis(500);

/// A problem to underline. Positions are byte offsets within the line.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorDiagnostic {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub message: String,
}

pub type Highlighter = Box<dyn Fn(&str) -> Vec<(Range<usize>, Color)>>;

pub struct EditorView {
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    /// Buffer version last saved (or loaded).
    saved_version: u64,
    diagnostics: Vec<EditorDiagnostic>,
    highlight: Highlighter,
    style: TextStyle,
    pub scroll_y: f32,
    pub scroll_x: f32,
    momentum: Momentum,
    /// Shaped lines by content hash, at `cache_scale`.
    lines: HashMap<u64, ShapedLine>,
    numbers: HashMap<usize, ShapedLine>,
    cache_scale: f32,
    /// Width of one monospace cell, logical px.
    char_w: f32,
    preedit: Option<Preedit>,
    bounds: Rect,
    modifiers: ModifiersState,
    dragging: bool,
    last_click: Option<(Instant, usize, u8)>,
    clipboard: Option<arboard::Clipboard>,
    /// Caret rectangle from the last paint (logical px), for IME placement.
    pub caret_rect: Rect,
    pub status: Option<String>,
    /// Caret blink phase starts here; reset by input so the caret is solid
    /// while typing.
    blink_epoch: Instant,
    window_focused: bool,
}

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

impl EditorView {
    pub fn new(text: &str, path: Option<PathBuf>, highlight: Highlighter) -> Self {
        Self {
            buffer: Buffer::new(text),
            path,
            saved_version: 0,
            diagnostics: Vec::new(),
            highlight,
            style: TextStyle {
                family: theme::MONO_FONT.into(),
                size: FONT_SIZE,
                line_height: LINE_HEIGHT / FONT_SIZE,
            },
            scroll_y: 0.0,
            scroll_x: 0.0,
            momentum: Momentum { velocity: 0.0 },
            lines: HashMap::new(),
            numbers: HashMap::new(),
            cache_scale: 0.0,
            char_w: 7.8,
            preedit: None,
            bounds: Rect::default(),
            modifiers: ModifiersState::empty(),
            dragging: false,
            last_click: None,
            clipboard: arboard::Clipboard::new().ok(),
            caret_rect: Rect::default(),
            status: None,
            blink_epoch: Instant::now(),
            window_focused: true,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.version != self.saved_version
    }

    pub fn diagnostics(&self) -> &[EditorDiagnostic] {
        &self.diagnostics
    }

    pub fn set_diagnostics(&mut self, diagnostics: Vec<EditorDiagnostic>) {
        self.diagnostics = diagnostics;
    }

    fn gutter_width(&self) -> f32 {
        let digits = self.buffer.line_count().to_string().len().max(3) as f32;
        digits * self.char_w + 28.0
    }

    fn text_x(&self) -> f32 {
        self.bounds.x + self.gutter_width() + 8.0 - self.scroll_x
    }

    fn max_scroll_y(&self) -> f32 {
        // Allow scrolling the last line up to the middle of the view.
        (self.buffer.line_count() as f32 * LINE_HEIGHT - self.bounds.h / 2.0).max(0.0)
    }

    /// Width available to text, logical px (excludes gutter and scrollbar).
    fn text_viewport_width(&self) -> f32 {
        (self.bounds.w - self.gutter_width() - 8.0 - 16.0).max(0.0)
    }

    /// Horizontal scrolling only exists when the longest line overflows the
    /// viewport, and stops a little past its end.
    fn max_scroll_x(&self) -> f32 {
        let widest = self.buffer.longest_line_chars() as f32 * self.char_w;
        (widest + 2.0 * self.char_w - self.text_viewport_width()).max(0.0)
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_y = (self.scroll_y + dy).clamp(0.0, self.max_scroll_y());
        if dx != 0.0 || self.scroll_x != 0.0 {
            self.scroll_x = (self.scroll_x + dx).clamp(0.0, self.max_scroll_x());
        }
    }

    /// Advance momentum scrolling; true while moving.
    pub fn update(&mut self, dt: f32) -> bool {
        let d = self.momentum.step(dt);
        self.scroll_by(0.0, d);
        self.momentum.velocity != 0.0
    }

    fn shaped(&mut self, cx: &mut PaintCx, line: usize) -> ShapedLine {
        let text = self.buffer.line(line);
        let key = hash(&text);
        if let Some(s) = self.lines.get(&key) {
            return s.clone();
        }
        let spans = (self.highlight)(&text);
        let shaped = cx
            .text
            .shape_line(&text, &spans, theme::TEXT, &self.style, cx.scale);
        self.lines.insert(key, shaped.clone());
        shaped
    }

    /// Byte offset → x (logical px, relative to the text origin) on `line`.
    fn x_at(&mut self, cx: &mut PaintCx, line: usize, byte: usize) -> f32 {
        self.shaped(cx, line).x_for_byte(byte) / cx.scale
    }

    /// Ensure the caret is inside the viewport.
    fn reveal_caret(&mut self) {
        let (line, col) = self.buffer.char_to_line_col(self.buffer.caret());
        let top = line as f32 * LINE_HEIGHT;
        let margin = LINE_HEIGHT * 2.0;
        if top < self.scroll_y + margin {
            self.scroll_y = (top - margin).max(0.0);
        } else if top + LINE_HEIGHT > self.scroll_y + self.bounds.h - margin {
            self.scroll_y = top + LINE_HEIGHT - self.bounds.h + margin;
        }
        // Monospace approximation is fine for horizontal reveal.
        let x = col as f32 * self.char_w;
        let visible = self.text_viewport_width();
        if x < self.scroll_x {
            self.scroll_x = x - 40.0;
        } else if x > self.scroll_x + visible - self.char_w {
            self.scroll_x = x - visible + 40.0;
        }
        self.scroll_x = self.scroll_x.clamp(0.0, self.max_scroll_x());
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
    }

    fn page_lines(&self) -> usize {
        ((self.bounds.h / LINE_HEIGHT) as usize)
            .saturating_sub(2)
            .max(1)
    }

    /// Char index under a point (logical px), using cached shaping.
    fn hit(&self, x: f32, y: f32, scale: f32) -> usize {
        let line = ((y - self.bounds.y + self.scroll_y) / LINE_HEIGHT).max(0.0) as usize;
        let line = line.min(self.buffer.line_count() - 1);
        let text = self.buffer.line(line);
        let byte = match self.lines.get(&hash(&text)) {
            Some(shaped) => shaped.byte_for_x((x - self.text_x()) * scale),
            None => {
                let col = ((x - self.text_x()) / self.char_w).round().max(0.0) as usize;
                self.buffer.line_col_to_byte(line, col)
            }
        };
        let col = self.buffer.line_byte_to_col(line, byte);
        self.buffer.line_col_to_char(line, col)
    }

    fn copy(&mut self) {
        let text = if self.buffer.sel.is_empty() {
            // JetBrains: copy with no selection copies the line.
            let (line, _) = self.buffer.char_to_line_col(self.buffer.caret());
            format!("{}\n", self.buffer.line(line))
        } else {
            self.buffer.selected_text()
        };
        if let Some(cb) = &mut self.clipboard {
            let _ = cb.set_text(text);
        }
    }

    fn save(&mut self) {
        let Some(path) = &self.path else {
            self.status = Some("No file to save to (start with a path to edit a file)".into());
            return;
        };
        match std::fs::write(path, self.buffer.text()) {
            Ok(()) => {
                self.saved_version = self.buffer.version;
                self.status = Some(format!("Saved {}", path.display()));
            }
            Err(e) => self.status = Some(format!("Save failed: {e}")),
        }
    }

    /// Handle input. Returns true if anything visible changed.
    pub fn event(&mut self, cx: &mut Cx, event: &WindowEvent) -> bool {
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::MouseInput { .. }
        ) {
            self.blink_epoch = Instant::now();
        }
        match event {
            WindowEvent::Focused(focused) => {
                self.window_focused = *focused;
                self.blink_epoch = Instant::now();
                true
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                false
            }
            WindowEvent::Ime(ime) => {
                match ime {
                    Ime::Preedit(text, cursor) => {
                        if !text.is_empty() && !self.buffer.sel.is_empty() {
                            self.buffer.insert("");
                        }
                        self.preedit = (!text.is_empty()).then(|| Preedit {
                            text: text.clone(),
                            cursor: *cursor,
                        });
                    }
                    Ime::Commit(text) => {
                        self.preedit = None;
                        self.buffer.insert(text);
                        self.reveal_caret();
                    }
                    Ime::Disabled => self.preedit = None,
                    Ime::Enabled => {}
                }
                true
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                if self.preedit.is_some() {
                    return false; // the input method owns the keyboard
                }
                self.key(key)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                match delta {
                    MouseScrollDelta::PixelDelta(p) => {
                        self.scroll_by(-(p.x as f32) / cx.scale, -(p.y as f32) / cx.scale)
                    }
                    MouseScrollDelta::LineDelta(x, y) => {
                        self.scroll_by(-x * self.char_w * 3.0, 0.0);
                        self.momentum.velocity -= y * LINE_HEIGHT * 20.0;
                    }
                }
                true
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if *state == ElementState::Released {
                    self.dragging = false;
                    return false;
                }
                let Some((x, y)) = cx.cursor else {
                    return false;
                };
                if x < self.bounds.x || y < self.bounds.y || y > self.bounds.y + self.bounds.h {
                    return false;
                }
                let at = self.hit(x, y, cx.scale);
                let now = Instant::now();
                let count = match self.last_click {
                    Some((t, pos, n)) if now.duration_since(t).as_millis() < 400 && pos == at => {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                self.last_click = Some((now, at, count));
                match count {
                    2 => self.buffer.select_word(at),
                    3 => {
                        let (line, _) = self.buffer.char_to_line_col(at);
                        self.buffer.select_line(line);
                    }
                    _ => self.buffer.set_caret(at, self.modifiers.shift_key()),
                }
                self.dragging = count == 1;
                true
            }
            WindowEvent::CursorMoved { .. } => {
                if self.dragging
                    && let Some((x, y)) = cx.cursor
                {
                    let at = self.hit(x, y, cx.scale);
                    self.buffer.set_caret(at, true);
                }
                // Repaint for drag selection and diagnostic hover tooltips.
                true
            }
            _ => false,
        }
    }

    fn key(&mut self, key: &winit::event::KeyEvent) -> bool {
        let m = self.modifiers;
        let shift = m.shift_key();
        let cmd = m.super_key();
        let alt = m.alt_key();
        let page = self.page_lines();
        let b = &mut self.buffer;
        match &key.logical_key {
            Key::Character(c) if cmd => match c.to_lowercase().as_str() {
                "z" if shift => {
                    b.redo();
                }
                "z" => {
                    b.undo();
                }
                "a" => b.select_all(),
                "c" => self.copy(),
                "x" => {
                    self.copy();
                    if self.buffer.sel.is_empty() {
                        self.buffer.delete_lines();
                    } else {
                        self.buffer.insert("");
                    }
                }
                "v" => {
                    let text = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok());
                    if let Some(t) = text {
                        self.buffer.paste(&t);
                    }
                }
                "d" => b.duplicate(),
                "s" => self.save(),
                _ => return false,
            },
            Key::Named(named) => {
                let motion = match named {
                    NamedKey::ArrowLeft if cmd => Some(Motion::LineStart),
                    NamedKey::ArrowRight if cmd => Some(Motion::LineEnd),
                    NamedKey::ArrowUp if cmd => Some(Motion::DocStart),
                    NamedKey::ArrowDown if cmd => Some(Motion::DocEnd),
                    NamedKey::ArrowLeft if alt => Some(Motion::WordLeft),
                    NamedKey::ArrowRight if alt => Some(Motion::WordRight),
                    NamedKey::ArrowLeft => Some(Motion::Left),
                    NamedKey::ArrowRight => Some(Motion::Right),
                    NamedKey::ArrowUp => Some(Motion::Up),
                    NamedKey::ArrowDown => Some(Motion::Down),
                    NamedKey::Home => Some(Motion::LineStart),
                    NamedKey::End => Some(Motion::LineEnd),
                    NamedKey::PageUp => Some(Motion::PageUp(page)),
                    NamedKey::PageDown => Some(Motion::PageDown(page)),
                    _ => None,
                };
                if let Some(motion) = motion {
                    b.move_caret(motion, shift);
                } else {
                    match named {
                        NamedKey::Backspace if cmd => b.delete_lines(),
                        NamedKey::Backspace if alt => b.delete_word_left(),
                        NamedKey::Backspace => b.backspace(),
                        NamedKey::Delete => b.delete_forward(),
                        NamedKey::Enter => b.newline(),
                        NamedKey::Tab => b.tab(),
                        NamedKey::Space => b.insert(" "),
                        NamedKey::Escape => {
                            let at = b.caret();
                            b.set_caret(at, false);
                        }
                        _ => return false,
                    }
                }
            }
            _ => match key.text.as_deref() {
                Some(t) if !cmd && !m.control_key() && t.chars().all(|c| !c.is_control()) => {
                    b.insert(t)
                }
                _ => return false,
            },
        }
        self.reveal_caret();
        true
    }

    pub fn paint(&mut self, cx: &mut PaintCx, bounds: Rect, mouse: Option<(f32, f32)>) {
        self.bounds = bounds;
        if self.cache_scale != cx.scale {
            self.lines.clear();
            self.numbers.clear();
            self.cache_scale = cx.scale;
            let m = cx
                .text
                .shape_line("0000000000", &[], theme::TEXT, &self.style, cx.scale);
            self.char_w = m.width / cx.scale / 10.0;
        }
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
        // Re-clamp after resizes and edits that shorten the widest line.
        if self.scroll_x != 0.0 {
            self.scroll_x = self.scroll_x.clamp(0.0, self.max_scroll_x());
        }
        let s = cx.scale;
        let gutter = self.gutter_width();
        let text_x = self.text_x();

        cx.scene.quad(Quad::fill(bounds, theme::BG));
        cx.scene.quad(Quad::fill(
            Rect::new(bounds.x, bounds.y, gutter, bounds.h),
            theme::GUTTER,
        ));
        cx.scene.push_clip(bounds);

        let (caret_line, caret_col) = self.buffer.char_to_line_col(self.buffer.caret());
        let sel = self.buffer.sel.range();
        let first = (self.scroll_y / LINE_HEIGHT) as usize;
        let last = ((self.scroll_y + bounds.h) / LINE_HEIGHT) as usize + 1;
        let last = last.min(self.buffer.line_count());
        let text_clip = Rect::new(bounds.x + gutter, bounds.y, bounds.w - gutter, bounds.h);
        let mut hover: Option<(f32, f32, String)> = None;

        for line in first..last {
            let y = bounds.y + line as f32 * LINE_HEIGHT - self.scroll_y;
            if line == caret_line && self.buffer.sel.is_empty() {
                cx.scene.quad(Quad::fill(
                    Rect::new(bounds.x + gutter, y, bounds.w - gutter, LINE_HEIGHT),
                    theme::CURRENT_LINE,
                ));
            }

            // Line number, right-aligned in the gutter.
            let num = self.numbers.entry(line).or_insert_with(|| {
                cx.text.shape_line(
                    &(line + 1).to_string(),
                    &[],
                    theme::LINE_NUMBER,
                    &self.style,
                    s,
                )
            });
            let nx = bounds.x + gutter - 14.0 - num.width / s;
            cx.text.paint_line(cx.scene, num, (nx, y));

            cx.scene.push_clip(text_clip);
            let line_start = self.buffer.rope().line_to_char(line);
            let line_len = self.buffer.line_len(line);

            // Selection.
            if !sel.is_empty() && sel.start <= line_start + line_len && sel.end >= line_start {
                let c0 = sel.start.saturating_sub(line_start).min(line_len);
                let c1 = (sel.end - line_start).min(line_len);
                let x0 = self.x_at(cx, line, self.buffer.line_col_to_byte(line, c0));
                let mut x1 = self.x_at(cx, line, self.buffer.line_col_to_byte(line, c1));
                if sel.end > line_start + line_len {
                    x1 += self.char_w; // show the selected newline
                }
                cx.scene.quad(Quad::fill(
                    Rect::new(text_x + x0, y, x1 - x0, LINE_HEIGHT),
                    theme::SELECTION_INACTIVE.with_alpha(1.0),
                ));
            }

            // Text (with the IME preedit spliced in on the caret line).
            let preedit_here = self.preedit.clone().filter(|_| line == caret_line);
            let shaped = match &preedit_here {
                Some(p) => {
                    let mut text = self.buffer.line(line);
                    let at = self.buffer.line_col_to_byte(line, caret_col);
                    text.insert_str(at, &p.text);
                    let spans = (self.highlight)(&text);
                    cx.text
                        .shape_line(&text, &spans, theme::TEXT, &self.style, s)
                }
                None => self.shaped(cx, line),
            };
            cx.text.paint_line(cx.scene, &shaped, (text_x, y));

            // Diagnostics: wavy underline under the byte range.
            for d in self.diagnostics.iter().filter(|d| d.line == line) {
                let text_len = self.buffer.line(line).len();
                let (b0, b1) = (
                    d.start.min(text_len),
                    d.end.min(text_len).max(d.start.min(text_len)),
                );
                let x0 = text_x + shaped.x_for_byte(b0) / s;
                let x1 = text_x + shaped.x_for_byte(b1) / s;
                wavy(cx, x0, x1.max(x0 + self.char_w), y + LINE_HEIGHT - 3.0);
                if let Some((mx, my)) = mouse
                    && mx >= x0
                    && mx <= x1
                    && my >= y
                    && my < y + LINE_HEIGHT
                {
                    hover = Some((x0, y + LINE_HEIGHT, d.message.clone()));
                }
            }

            // Caret and preedit underline.
            if line == caret_line {
                let byte = self.buffer.line_col_to_byte(line, caret_col);
                let caret_byte = match &preedit_here {
                    Some(p) => {
                        let len = p.text.len();
                        let x0 = text_x + shaped.x_for_byte(byte) / s;
                        let x1 = text_x + shaped.x_for_byte(byte + len) / s;
                        cx.scene.quad(Quad::fill(
                            Rect::new(x0, y + LINE_HEIGHT - 3.0, x1 - x0, 1.0),
                            theme::TEXT,
                        ));
                        byte + p.cursor.map_or(len, |(_, e)| e)
                    }
                    None => byte,
                };
                let cxp = text_x + shaped.x_for_byte(caret_byte) / s;
                self.caret_rect = Rect::new(cxp, y + 2.0, 2.0, LINE_HEIGHT - 4.0);
                // Blink only while the window has focus. Each phase change
                // is one timed redraw, so idle stays near 0% CPU.
                if self.window_focused {
                    let phase = self.blink_epoch.elapsed().as_millis() / BLINK.as_millis();
                    if phase.is_multiple_of(2) {
                        cx.scene.quad(Quad::fill(self.caret_rect, theme::CARET));
                    }
                    cx.redraw_at(self.blink_epoch + BLINK * (phase as u32 + 1));
                }
            }
            cx.scene.pop_clip();
        }

        // Right edge: error stripe + scrollbar.
        let total = (self.buffer.line_count() as f32 * LINE_HEIGHT).max(bounds.h);
        let track = Rect::new(bounds.x + bounds.w - 12.0, bounds.y, 12.0, bounds.h);
        for d in &self.diagnostics {
            let y = track.y + d.line as f32 / self.buffer.line_count() as f32 * track.h;
            cx.scene.quad(Quad::fill(
                Rect::new(track.x + 3.0, y, 7.0, 3.0),
                ERROR_STRIPE,
            ));
        }
        let thumb_h = (bounds.h / total * track.h).max(24.0);
        let thumb_y = track.y + self.scroll_y / total * track.h;
        cx.scene.quad(
            Quad::fill(Rect::new(track.x + 3.0, thumb_y, 7.0, thumb_h), SCROLLBAR).rounded(3.5),
        );
        cx.scene.pop_clip();

        // Hover tooltip for a diagnostic, on its own layer.
        if let Some((x, y, message)) = hover {
            cx.scene.push_layer();
            let line = cx
                .text
                .shape_line(&message, &[], theme::TEXT, &self.style, s);
            let rect = Rect::new(x, y + 4.0, line.width / s + 20.0, LINE_HEIGHT + 12.0);
            cx.scene.quad(
                Quad::fill(rect, Color::rgba(0.0, 0.0, 0.0, 0.4))
                    .rounded(6.0)
                    .blur(10.0),
            );
            cx.scene.quad(
                Quad::fill(rect, theme::PANEL)
                    .rounded(6.0)
                    .border(1.0, theme::BORDER),
            );
            cx.text
                .paint_line(cx.scene, &line, (rect.x + 10.0, rect.y + 6.0));
        }

        // Bound the shaping cache.
        if self.lines.len() > 4096 {
            self.lines.clear();
        }
        if self.numbers.len() > 4096 {
            self.numbers.clear();
        }
    }
}

/// JetBrains-style waved underline from `x0` to `x1` at baseline `y`.
fn wavy(cx: &mut PaintCx, x0: f32, x1: f32, y: f32) {
    let step = 1.0;
    let mut x = x0;
    while x < x1 {
        // Triangle wave, period 4 px, amplitude 1.5 px.
        let phase = ((x - x0) % 4.0) / 4.0;
        let dy = if phase < 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        } * 2.0
            - 1.0;
        cx.scene.quad(Quad::fill(
            Rect::new(x, y + dy * 1.5, step + 0.5, 1.2),
            ERROR,
        ));
        x += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str) -> EditorView {
        let mut e = EditorView::new(text, None, Box::new(|_| Vec::new()));
        e.bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        e.char_w = 8.0;
        e
    }

    #[test]
    fn no_horizontal_scroll_when_lines_fit() {
        let mut e = editor("short\nlines\n");
        e.scroll_by(500.0, 0.0);
        assert_eq!(e.scroll_x, 0.0);
    }

    #[test]
    fn horizontal_scroll_stops_past_the_longest_line() {
        let long = "x".repeat(200); // 1600 px at 8 px/char
        let mut e = editor(&format!("short\n{long}\n"));
        e.scroll_by(10_000.0, 0.0);
        let max = e.max_scroll_x();
        assert_eq!(e.scroll_x, max);
        // The end of the longest line (plus margin) sits at the right edge.
        let visible = e.text_viewport_width();
        assert!((max + visible - (200.0 + 2.0) * 8.0).abs() < 0.01);
        // Deleting the long line removes horizontal scrolling on next clamp.
        e.buffer.select_line(1);
        e.buffer.insert("");
        e.scroll_by(1.0, 0.0);
        assert_eq!(e.scroll_x, 0.0);
    }
}
