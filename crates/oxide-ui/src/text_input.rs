//! Single-line text input with IME composition (preedit) support.
//!
//! macOS delivers plain typing as `KeyboardInput { text }` and composed text
//! (CJK input methods, dead keys) as `Ime::Preedit` / `Ime::Commit`, never
//! both for the same keystroke, so both paths insert. See decisions.md D-023.
//!
//! A selection runs from `anchor` to `caret` (D-194): ⌘A, ⇧ with the caret
//! moves, and the owner's mouse handling make one; typing, deleting and
//! pasting replace it; ⌘C and ⌘X copy it.
//!
//! Undo and redo (⌘Z, ⇧⌘Z; D-413): each edit keeps the state before it. A
//! run of typing, or of deleting, is one step, as macOS groups it; moving
//! the caret or selecting starts a new one.
//!
//! The mouse (D-413): [`TextInput::mouse_down`] places the caret, or
//! selects a word (double-click) or everything (triple-click), and
//! [`TextInput::mouse_drag`] extends the selection by the same unit,
//! ignoring the jitter of a click (a pointer that hasn't moved 3 px).

use oxide_render::{Color, Quad, Rect, Scene, ShapedLine, TextStyle, TextSystem};
use winit::event::{ElementState, Ime, WindowEvent};
use winit::keyboard::{Key, NamedKey};

use crate::theme;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Preedit {
    pub text: String,
    /// Caret/selection inside the preedit text, as byte offsets.
    pub cursor: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputResult {
    /// The event was not for us.
    Ignored,
    /// Consumed; the visible state changed.
    Changed,
    /// Consumed; the committed text changed.
    Edited,
}

/// The text, caret and selection at a moment: an undo step.
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

/// What an edit was, for grouping runs of them into one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    Deleting,
    Other,
}

/// Steps kept to undo.
const HISTORY: usize = 200;

/// A text input's undo and redo steps (D-413).
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last edit, while the next of its kind joins its step.
    last: Option<EditKind>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// A press's selecting, for the drag after it (D-413): by characters,
/// words or everything (one, two or three clicks), from what the press
/// selected, and whether the pointer has moved past a click's jitter.
#[derive(Clone, Debug)]
pub struct MouseSelect {
    clicks: u8,
    origin: std::ops::Range<usize>,
    press: (f32, f32),
    moved: bool,
}

/// How far the pointer moves before a press becomes a drag.
const DRAG_SLOP: f32 = 3.0;

#[derive(Default)]
pub struct TextInput {
    pub text: String,
    /// Byte offset into `text`, always on a char boundary.
    pub caret: usize,
    /// The selection's other end (a byte offset), if there's a selection.
    pub anchor: Option<usize>,
    pub preedit: Option<Preedit>,
    /// Where the caret was last painted (logical px), for the IME candidate
    /// window position.
    pub caret_rect: Rect,
    /// Undo and redo (D-413).
    pub history: History,
    /// Line breaks are kept (a find bar's query after New Line, D-1097):
    /// a paste keeps its lines, and Home and End go to the caret's line's
    /// ends.
    pub multiline: bool,
}

impl TextInput {
    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.anchor = None;
        self.preedit = None;
    }

    /// Replace the text (its owner setting it, not an edit), the caret at
    /// the end; what came before can't be undone into.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.caret = self.text.len();
        self.anchor = None;
        self.preedit = None;
        self.history = History::default();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.text = s.text;
        self.caret = s.caret.min(self.text.len());
        self.anchor = s.anchor.filter(|a| *a <= self.text.len());
        self.preedit = None;
    }

    /// Keep the state before an edit of `kind` as an undo step, unless it
    /// continues a run of the same kind (one step for a word typed).
    fn checkpoint(&mut self, kind: EditKind) {
        let h = &mut self.history;
        let joins = kind != EditKind::Other && h.last == Some(kind);
        if !joins {
            let snap = self.snapshot();
            let h = &mut self.history;
            h.undo.push(snap);
            if h.undo.len() > HISTORY {
                h.undo.remove(0);
            }
        }
        let h = &mut self.history;
        h.redo.clear();
        h.last = (kind != EditKind::Other).then_some(kind);
    }

    /// The next edit starts a step of its own (the caret moved).
    fn break_run(&mut self) {
        self.history.last = None;
    }

    /// Undo the last step. Whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.history.undo.pop() else {
            return false;
        };
        let now = self.snapshot();
        self.history.redo.push(now);
        self.restore(prev);
        self.history.last = None;
        true
    }

    /// Redo the last step undone. Whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.history.redo.pop() else {
            return false;
        };
        let now = self.snapshot();
        self.history.undo.push(now);
        self.restore(next);
        self.history.last = None;
        true
    }

    /// Insert `s` at the caret, replacing the selection: typing (one
    /// character over no selection joins the run being typed) or pasting.
    pub fn insert(&mut self, s: &str) {
        let typing = s.chars().count() == 1 && self.selection().is_none();
        self.checkpoint(if typing {
            EditKind::Typing
        } else {
            EditKind::Other
        });
        self.delete_selection();
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
    }

    /// Delete `range` (the caret to its start), as one of a run of
    /// deletions.
    fn delete_range(&mut self, range: std::ops::Range<usize>) {
        self.checkpoint(EditKind::Deleting);
        self.anchor = None;
        self.caret = range.start;
        self.text.replace_range(range, "");
    }

    /// Delete the selection as an edit of its own. Whether there was one.
    fn delete_selected(&mut self) -> bool {
        if self.selection().is_none() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.delete_selection()
    }

    /// A press at byte `at` (`pos` in window px): one click places the
    /// caret (⇧ extends the selection), two select the word there, three
    /// everything. The drag after it goes to [`mouse_drag`](Self::mouse_drag).
    pub fn mouse_down(
        &mut self,
        at: usize,
        pos: (f32, f32),
        clicks: u8,
        shift: bool,
    ) -> MouseSelect {
        let at = at.min(self.text.len());
        match clicks {
            2 => self.select_word_at(at),
            3.. => self.select_all(),
            _ => self.move_to(at, shift),
        }
        let origin = match self.selection() {
            Some(r) if clicks >= 2 => r,
            _ => self.anchor.unwrap_or(self.caret)..self.anchor.unwrap_or(self.caret),
        };
        MouseSelect {
            clicks: clicks.clamp(1, 3),
            origin,
            press: pos,
            moved: false,
        }
    }

    /// The pointer dragged to byte `at` (`pos` in window px) after a
    /// press: the selection runs from where the press began to it, by
    /// characters, by whole words after a double-click, and stays
    /// everything after a triple-click. Until it has moved 3 px it's a
    /// click's jitter and changes nothing. Whether the selection changed.
    pub fn mouse_drag(&mut self, m: &mut MouseSelect, at: usize, pos: (f32, f32)) -> bool {
        if !m.moved {
            let (dx, dy) = (pos.0 - m.press.0, pos.1 - m.press.1);
            if dx * dx + dy * dy < DRAG_SLOP * DRAG_SLOP {
                return false;
            }
            m.moved = true;
        }
        let at = at.min(self.text.len());
        let before = (self.anchor, self.caret);
        match m.clicks {
            1 => {
                self.anchor = Some(m.origin.start);
                self.caret = at;
            }
            2 => {
                let w = self.word_range(at);
                if w.start < m.origin.start {
                    self.anchor = Some(m.origin.end);
                    self.caret = w.start;
                } else {
                    self.anchor = Some(m.origin.start);
                    self.caret = w.end.max(m.origin.end);
                }
            }
            _ => self.select_all(),
        }
        self.break_run();
        (self.anchor, self.caret) != before
    }

    /// The selected bytes, if any (empty and stale ones aren't).
    pub fn selection(&self) -> Option<std::ops::Range<usize>> {
        let a = self.anchor?;
        let ok = |i: usize| i <= self.text.len() && self.text.is_char_boundary(i);
        (a != self.caret && ok(a) && ok(self.caret)).then(|| a.min(self.caret)..a.max(self.caret))
    }

    /// Remove the selection, the caret where it was. Whether there was one.
    /// (Callers keep the undo step: an edit's own checkpoint.)
    fn delete_selection(&mut self) -> bool {
        let sel = self.selection();
        self.anchor = None;
        match sel {
            Some(r) => {
                self.text.replace_range(r.clone(), "");
                self.caret = r.start;
                true
            }
            None => false,
        }
    }

    /// Select all of it.
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
        self.break_run();
    }

    /// Select the word (or run of other characters) around byte `at`.
    pub fn select_word_at(&mut self, at: usize) {
        let r = self.word_range(at);
        self.anchor = Some(r.start);
        self.caret = r.end;
        self.break_run();
    }

    /// The word (or run of other characters) around byte `at`.
    fn word_range(&self, at: usize) -> std::ops::Range<usize> {
        let at = at.min(self.text.len());
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let kind = self.text[at..]
            .chars()
            .next()
            .or_else(|| self.text[..at].chars().next_back())
            .map(word);
        let same = |c: char| Some(word(c)) == kind && !c.is_whitespace();
        let start = self.text[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| same(*c))
            .last()
            .map_or(at, |(i, _)| i);
        let end = self.text[at..]
            .char_indices()
            .take_while(|(_, c)| same(*c))
            .last()
            .map_or(at, |(i, c)| at + i + c.len_utf8());
        start..end
    }

    /// Move the caret to `to`, extending the selection or dropping it.
    pub fn move_to(&mut self, to: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
        self.break_run();
    }

    fn prev_boundary(&self) -> usize {
        self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.caret..]
            .chars()
            .next()
            .map_or(self.caret, |c| self.caret + c.len_utf8())
    }

    /// The start of the word before the caret (blanks and punctuation
    /// skipped first), as ⌥← does.
    fn prev_word(&self) -> usize {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut it = self.text[..self.caret].char_indices().rev().peekable();
        while it.next_if(|(_, c)| !word(*c)).is_some() {}
        let mut at = self.caret;
        for (i, c) in it {
            if !word(c) {
                break;
            }
            at = i;
        }
        if at == self.caret { 0 } else { at }
    }

    /// The end of the word after the caret, as ⌥→ does.
    fn next_word(&self) -> usize {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let rest = &self.text[self.caret..];
        let mut it = rest.char_indices().peekable();
        while it.next_if(|(_, c)| !word(*c)).is_some() {}
        let mut at = rest.len();
        for (i, c) in it {
            if !word(c) {
                at = i;
                break;
            }
        }
        self.caret + at
    }

    /// The start of the caret's line (0 unless `multiline`).
    fn line_start(&self) -> usize {
        if !self.multiline {
            return 0;
        }
        self.text[..self.caret].rfind('\n').map_or(0, |i| i + 1)
    }

    /// The end of the caret's line (the text's end unless `multiline`).
    fn line_end(&self) -> usize {
        if !self.multiline {
            return self.text.len();
        }
        self.text[self.caret..]
            .find('\n')
            .map_or(self.text.len(), |i| self.caret + i)
    }

    /// Perform an editing/caret action (ADR 0002). Ignored while composing
    /// (the input method owns the keyboard).
    pub fn perform(&mut self, action: &crate::kit::Action) -> InputResult {
        use crate::kit::actions::*;
        if self.preedit.is_some() {
            return InputResult::Ignored;
        }
        let a = action;
        let sel = self.selection();
        let end = self.text.len();
        // Caret moves: (where to, extending the selection).
        let to = if *a == MOVE_LEFT {
            Some((
                sel.as_ref()
                    .map_or_else(|| self.prev_boundary(), |r| r.start),
                false,
            ))
        } else if *a == MOVE_RIGHT {
            Some((
                sel.as_ref().map_or_else(|| self.next_boundary(), |r| r.end),
                false,
            ))
        } else if *a == MOVE_LEFT_SEL {
            Some((self.prev_boundary(), true))
        } else if *a == MOVE_RIGHT_SEL {
            Some((self.next_boundary(), true))
        } else if *a == MOVE_WORD_LEFT || *a == MOVE_WORD_LEFT_SEL {
            Some((self.prev_word(), *a == MOVE_WORD_LEFT_SEL))
        } else if *a == MOVE_WORD_RIGHT || *a == MOVE_WORD_RIGHT_SEL {
            Some((self.next_word(), *a == MOVE_WORD_RIGHT_SEL))
        } else if *a == MOVE_TO_BEGINNING_OF_LINE || *a == MOVE_TO_BEGINNING_OF_LINE_SEL {
            Some((self.line_start(), *a == MOVE_TO_BEGINNING_OF_LINE_SEL))
        } else if *a == MOVE_TO_END_OF_LINE || *a == MOVE_TO_END_OF_LINE_SEL {
            Some((self.line_end(), *a == MOVE_TO_END_OF_LINE_SEL))
        } else if *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            Some((0, false))
        } else if *a == MOVE_TO_END_OF_DOCUMENT {
            Some((end, false))
        } else if *a == MOVE_TO_BEGINNING_OF_DOCUMENT_SEL {
            Some((0, true))
        } else if *a == MOVE_TO_END_OF_DOCUMENT_SEL {
            Some((end, true))
        } else {
            None
        };
        if let Some((to, extend)) = to {
            self.move_to(to, extend);
            return InputResult::Changed;
        }
        if *a == SELECT_ALL {
            self.select_all();
            InputResult::Changed
        } else if *a == UNDO || *a == REDO {
            // Handled even with nothing to undo: the editor behind the
            // field mustn't undo its own edits instead.
            let done = if *a == UNDO { self.undo() } else { self.redo() };
            if done {
                InputResult::Edited
            } else {
                InputResult::Changed
            }
        } else if *a == DELETE_BACKWARD || *a == DELETE_FORWARD || *a == DELETE_WORD_BACKWARD {
            if self.delete_selected() {
                return InputResult::Edited;
            }
            let range = if *a == DELETE_FORWARD {
                self.caret..self.next_boundary()
            } else if *a == DELETE_WORD_BACKWARD {
                self.prev_word()..self.caret
            } else {
                self.prev_boundary()..self.caret
            };
            if range.is_empty() {
                // At the start/end: handled, nothing to delete (don't let
                // the keystroke travel on and delete something else).
                return InputResult::Changed;
            }
            self.delete_range(range);
            InputResult::Edited
        } else if *a == COPY || *a == CUT {
            // Handled even with nothing selected: the editor behind the
            // field mustn't copy its own selection instead.
            let Some(r) = sel else {
                return InputResult::Changed;
            };
            crate::clipboard::set(&self.text[r]);
            if *a == CUT {
                self.delete_selected();
                return InputResult::Edited;
            }
            InputResult::Changed
        } else if *a == PASTE {
            // One line: line breaks become spaces.
            let Some(t) = crate::clipboard::get() else {
                return InputResult::Changed;
            };
            let t = if self.multiline {
                t.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                t.trim_end_matches(['\n', '\r'])
                    .replace("\r\n", " ")
                    .replace(['\n', '\r'], " ")
            };
            // A paste is a step of its own, even of one character.
            self.checkpoint(EditKind::Other);
            self.delete_selection();
            self.text.insert_str(self.caret, &t);
            self.caret += t.len();
            InputResult::Edited
        } else {
            InputResult::Ignored
        }
    }

    /// Whether `perform` handles `action`.
    pub fn validates(action: &crate::kit::Action) -> bool {
        use crate::kit::actions::*;
        [
            DELETE_BACKWARD,
            DELETE_FORWARD,
            DELETE_WORD_BACKWARD,
            MOVE_LEFT,
            MOVE_RIGHT,
            MOVE_LEFT_SEL,
            MOVE_RIGHT_SEL,
            MOVE_WORD_LEFT,
            MOVE_WORD_RIGHT,
            MOVE_WORD_LEFT_SEL,
            MOVE_WORD_RIGHT_SEL,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
            MOVE_TO_BEGINNING_OF_LINE_SEL,
            MOVE_TO_END_OF_LINE_SEL,
            MOVE_TO_BEGINNING_OF_DOCUMENT_SEL,
            MOVE_TO_END_OF_DOCUMENT_SEL,
            SELECT_ALL,
            COPY,
            CUT,
            PASTE,
            // Claimed while a text input has the keys (as copying is), so
            // ⌘Z never reaches the editor behind it (D-413).
            UNDO,
            REDO,
        ]
        .contains(action)
    }

    pub fn handle(&mut self, event: &WindowEvent) -> InputResult {
        match event {
            WindowEvent::Ime(ime) => match ime {
                Ime::Preedit(text, cursor) => {
                    // Composing over a selection replaces it.
                    if !text.is_empty() {
                        self.delete_selected();
                    }
                    self.preedit = (!text.is_empty()).then(|| Preedit {
                        text: text.clone(),
                        cursor: *cursor,
                    });
                    InputResult::Changed
                }
                Ime::Commit(text) => {
                    self.preedit = None;
                    self.insert(text);
                    InputResult::Edited
                }
                Ime::Enabled => InputResult::Ignored,
                Ime::Disabled => {
                    self.preedit = None;
                    InputResult::Changed
                }
            },
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                // While composing, the input method owns the keyboard.
                if self.preedit.is_some() {
                    return InputResult::Ignored;
                }
                if matches!(
                    event.logical_key,
                    Key::Named(NamedKey::Backspace | NamedKey::Delete)
                ) && self.delete_selected()
                {
                    return InputResult::Edited;
                }
                if let Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight)) =
                    &event.logical_key
                    && let Some(r) = self.selection()
                {
                    self.move_to(
                        if *k == NamedKey::ArrowLeft {
                            r.start
                        } else {
                            r.end
                        },
                        false,
                    );
                    return InputResult::Changed;
                }
                match &event.logical_key {
                    Key::Named(NamedKey::Backspace) if self.caret > 0 => {
                        let start = self.prev_boundary();
                        self.delete_range(start..self.caret);
                        InputResult::Edited
                    }
                    Key::Named(NamedKey::Delete) if self.caret < self.text.len() => {
                        let end = self.next_boundary();
                        self.delete_range(self.caret..end);
                        InputResult::Edited
                    }
                    Key::Named(NamedKey::ArrowLeft) => {
                        self.move_to(self.prev_boundary(), false);
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        self.move_to(self.next_boundary(), false);
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::Home) => {
                        self.move_to(0, false);
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::End) => {
                        self.move_to(self.text.len(), false);
                        InputResult::Changed
                    }
                    _ => match event.text.as_deref() {
                        Some(t) if t.chars().all(|c| !c.is_control()) && !t.is_empty() => {
                            self.insert(t);
                            InputResult::Edited
                        }
                        _ => InputResult::Ignored,
                    },
                }
            }
            _ => InputResult::Ignored,
        }
    }

    /// The string to display: committed text with any preedit spliced in at
    /// the caret. Returns `(display, preedit byte range, caret byte)`.
    pub fn display(&self) -> (String, Option<std::ops::Range<usize>>, usize) {
        match &self.preedit {
            None => (self.text.clone(), None, self.caret),
            Some(p) => {
                let mut s = String::with_capacity(self.text.len() + p.text.len());
                s.push_str(&self.text[..self.caret]);
                s.push_str(&p.text);
                s.push_str(&self.text[self.caret..]);
                let range = self.caret..self.caret + p.text.len();
                let caret = self.caret + p.cursor.map_or(p.text.len(), |(_, end)| end);
                (s, Some(range), caret)
            }
        }
    }

    /// Paint text, preedit underline and caret, with the text's top-left at
    /// `origin` (logical px). Returns the shaped line.
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut TextSystem,
        scale: f32,
        origin: (f32, f32),
        style: &TextStyle,
        color: Color,
    ) -> ShapedLine {
        self.paint_with_caret(scene, text, scale, origin, style, color, true)
    }

    /// [`paint`](Self::paint), drawing the caret only when `show_caret`
    /// (a blink's off phase, or the field unfocused). `caret_rect` is
    /// kept either way, for IME.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_with_caret(
        &mut self,
        scene: &mut Scene,
        text: &mut TextSystem,
        scale: f32,
        origin: (f32, f32),
        style: &TextStyle,
        color: Color,
        show_caret: bool,
    ) -> ShapedLine {
        let (display, preedit, caret) = self.display();
        let line = shape(text, &display, style, color, scale);
        let s = scale;
        let h = line.height / s;
        if self.preedit.is_none()
            && let Some(r) = self.selection()
        {
            scene.quad(Quad::fill(
                selection_rect(&line, s, origin, h, r),
                theme::SELECTION.get(),
            ));
        }
        text.paint_line(scene, &line, origin);
        if let Some(r) = preedit {
            let x0 = origin.0 + line.x_for_byte(r.start) / s;
            let x1 = origin.0 + line.x_for_byte(r.end) / s;
            scene.quad(Quad::fill(
                Rect::new(x0, origin.1 + h - 2.0, x1 - x0, 1.0),
                color,
            ));
        }
        let cx_ = origin.0 + line.x_for_byte(caret) / s;
        self.caret_rect = Rect::new(cx_, origin.1 + 2.0, 1.5, h - 4.0);
        if show_caret {
            scene.quad(Quad::fill(self.caret_rect, theme::CARET.get()));
        }
        line
    }
}

/// The selection's rect behind `line` drawn at `origin`, `h` tall.
pub fn selection_rect(
    line: &ShapedLine,
    scale: f32,
    origin: (f32, f32),
    h: f32,
    r: std::ops::Range<usize>,
) -> Rect {
    let x0 = origin.0 + line.x_for_byte(r.start) / scale;
    let x1 = origin.0 + line.x_for_byte(r.end) / scale;
    Rect::new(x0, origin.1, (x1 - x0).max(1.0), h)
}

fn shape(
    text: &mut TextSystem,
    s: &str,
    style: &TextStyle,
    color: Color,
    scale: f32,
) -> ShapedLine {
    text.shape_line(s, &[], color, style, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::Ime;

    fn typed(input: &mut TextInput, s: &str) {
        for c in s.chars() {
            input.insert(&c.to_string());
        }
    }

    /// A run of typing undoes as one step; moving the caret starts a new
    /// one; redo brings it back; a new edit clears what could be redone.
    #[test]
    fn undo_groups_runs_and_redo_restores() {
        use crate::kit::actions::{REDO, UNDO};
        let mut input = TextInput::default();
        typed(&mut input, "hello");
        input.move_to(0, false);
        typed(&mut input, "oh ");
        assert_eq!(input.text, "oh hello");
        assert_eq!(input.perform(&UNDO), InputResult::Edited);
        assert_eq!(input.text, "hello", "the second run, whole");
        assert_eq!(input.caret, 0, "the caret where it was");
        input.perform(&UNDO);
        assert_eq!(input.text, "", "the first run");
        assert_eq!(
            input.perform(&UNDO),
            InputResult::Changed,
            "nothing more: still handled"
        );
        input.perform(&REDO);
        input.perform(&REDO);
        assert_eq!(input.text, "oh hello");
        input.perform(&UNDO);
        typed(&mut input, "x");
        assert_eq!(
            input.perform(&REDO),
            InputResult::Changed,
            "a new edit drops redo"
        );
        assert_eq!(input.text, "xhello");
    }

    /// Deleting is a run of its own; a paste and a cut are steps of their
    /// own; a selection replaced by typing comes back whole.
    #[test]
    fn deletes_pastes_and_replacements_undo_as_steps() {
        use crate::kit::actions::{DELETE_BACKWARD, SELECT_ALL, UNDO};
        let mut input = TextInput::default();
        typed(&mut input, "abcdef");
        input.perform(&DELETE_BACKWARD);
        input.perform(&DELETE_BACKWARD);
        assert_eq!(input.text, "abcd");
        input.perform(&UNDO);
        assert_eq!(input.text, "abcdef", "both deletions, one step");
        input.perform(&SELECT_ALL);
        typed(&mut input, "z");
        assert_eq!(input.text, "z");
        input.perform(&UNDO);
        assert_eq!(input.text, "abcdef");
        assert_eq!(input.selection(), Some(0..6), "the selection back too");
    }

    /// A double-click's word, a triple-click's everything: kept through a
    /// click's jitter, and a drag after a double-click extends by words.
    #[test]
    fn multi_clicks_select_and_drags_keep_their_unit() {
        let mut input = TextInput::default();
        input.set_text("alpha beta gamma");
        // Double-click in "beta" (bytes 6..10), then the pointer twitches.
        let mut m = input.mouse_down(8, (100.0, 10.0), 2, false);
        assert_eq!(input.selection(), Some(6..10));
        assert!(
            !input.mouse_drag(&mut m, 7, (101.0, 10.5)),
            "jitter: nothing"
        );
        assert_eq!(input.selection(), Some(6..10), "the word stays");
        // Dragged on into "gamma": whole words.
        input.mouse_drag(&mut m, 13, (140.0, 10.0));
        assert_eq!(input.selection(), Some(6..16));
        // Back into "alpha": from beta's end to alpha's start.
        input.mouse_drag(&mut m, 2, (20.0, 10.0));
        assert_eq!(input.selection(), Some(0..10));

        let mut m = input.mouse_down(8, (100.0, 10.0), 3, false);
        assert_eq!(input.selection(), Some(0..16));
        input.mouse_drag(&mut m, 3, (30.0, 10.0));
        assert_eq!(
            input.selection(),
            Some(0..16),
            "a triple-click's drag keeps all"
        );

        // One click and a drag: characters, from where it was pressed.
        let mut m = input.mouse_down(2, (20.0, 10.0), 1, false);
        assert_eq!(input.selection(), None);
        input.mouse_drag(&mut m, 9, (90.0, 10.0));
        assert_eq!(input.selection(), Some(2..9));
    }

    #[test]
    fn ime_preedit_then_commit() {
        let mut input = TextInput::default();
        input.insert("ab");
        input.caret = 1;
        input.handle(&WindowEvent::Ime(Ime::Preedit("にほ".into(), Some((6, 6)))));
        let (display, range, caret) = input.display();
        assert_eq!(display, "aにほb");
        assert_eq!(range, Some(1..7));
        assert_eq!(caret, 7);
        // Committed text replaces the preedit.
        assert_eq!(
            input.handle(&WindowEvent::Ime(Ime::Commit("日本".into()))),
            InputResult::Edited
        );
        assert_eq!(input.text, "a日本b");
        assert_eq!(input.caret, 7);
        assert!(input.preedit.is_none());
    }

    #[test]
    fn empty_preedit_clears_composition() {
        let mut input = TextInput::default();
        input.handle(&WindowEvent::Ime(Ime::Preedit("k".into(), None)));
        assert!(input.preedit.is_some());
        input.handle(&WindowEvent::Ime(Ime::Preedit(String::new(), None)));
        assert!(input.preedit.is_none());
    }

    fn act(i: &mut TextInput, a: &crate::kit::Action) -> InputResult {
        i.perform(a)
    }

    #[test]
    fn select_all_then_type_replaces_it() {
        use crate::kit::actions::*;
        let mut i = TextInput::default();
        i.insert("fetch");
        assert_eq!(act(&mut i, &SELECT_ALL), InputResult::Changed);
        assert_eq!(i.selection(), Some(0..5));
        i.insert("store");
        assert_eq!(
            (i.text.as_str(), i.caret, i.selection()),
            ("store", 5, None)
        );
        // Select all, then Backspace clears it.
        act(&mut i, &SELECT_ALL);
        assert_eq!(act(&mut i, &DELETE_BACKWARD), InputResult::Edited);
        assert_eq!(i.text, "");
        assert!(
            TextInput::validates(&SELECT_ALL),
            "the field takes ⌘A, not the editor"
        );
    }

    #[test]
    fn shift_moves_extend_and_plain_moves_collapse() {
        use crate::kit::actions::*;
        let mut i = TextInput::default();
        i.insert("let mut x");
        act(&mut i, &MOVE_LEFT_SEL);
        act(&mut i, &MOVE_WORD_LEFT_SEL);
        assert_eq!(i.selection(), Some(4..9), "`mut x`");
        act(&mut i, &MOVE_LEFT);
        assert_eq!(
            (i.caret, i.selection()),
            (4, None),
            "to the selection's start"
        );
        act(&mut i, &MOVE_TO_END_OF_LINE_SEL);
        assert_eq!(i.selection(), Some(4..9));
        act(&mut i, &MOVE_RIGHT);
        assert_eq!((i.caret, i.selection()), (9, None));
        act(&mut i, &MOVE_WORD_LEFT);
        assert_eq!(i.caret, 8);
        act(&mut i, &MOVE_WORD_LEFT);
        assert_eq!(i.caret, 4);
        act(&mut i, &MOVE_WORD_RIGHT);
        assert_eq!(i.caret, 7);
        i.select_word_at(5);
        assert_eq!(i.selection(), Some(4..7), "double-click: `mut`");
    }

    #[test]
    fn copy_cut_and_paste_one_line() {
        use crate::kit::actions::*;
        let mut i = TextInput::default();
        i.insert("alpha beta");
        i.select_word_at(7);
        assert_eq!(act(&mut i, &COPY), InputResult::Changed);
        assert_eq!(crate::clipboard::get().as_deref(), Some("beta"));
        assert_eq!(act(&mut i, &CUT), InputResult::Edited);
        assert_eq!(i.text, "alpha ");
        act(&mut i, &MOVE_TO_BEGINNING_OF_LINE);
        crate::clipboard::set("one\ntwo\n");
        assert_eq!(act(&mut i, &PASTE), InputResult::Edited);
        assert_eq!(i.text, "one twoalpha ", "line breaks become spaces");
        // Nothing selected: ⌘C is still the field's (no copy).
        crate::clipboard::set("kept");
        assert_eq!(act(&mut i, &COPY), InputResult::Changed);
        assert_eq!(crate::clipboard::get().as_deref(), Some("kept"));
    }

    /// A multi-line input (the find bar's, D-1097) keeps a paste's lines,
    /// and Home and End go to the caret's line's ends.
    #[test]
    fn multiline_keeps_line_breaks_and_home_end_stay_on_the_line() {
        use crate::kit::actions::*;
        let mut i = TextInput {
            multiline: true,
            ..Default::default()
        };
        crate::clipboard::set("one\r\ntwo");
        assert_eq!(act(&mut i, &PASTE), InputResult::Edited);
        assert_eq!(i.text, "one\ntwo");
        act(&mut i, &MOVE_TO_BEGINNING_OF_LINE);
        assert_eq!(i.caret, 4, "the second line's start");
        act(&mut i, &MOVE_LEFT);
        act(&mut i, &MOVE_TO_BEGINNING_OF_LINE_SEL);
        assert_eq!(i.selection(), Some(0..3), "the first line");
        act(&mut i, &MOVE_TO_END_OF_LINE);
        assert_eq!(i.caret, 3);
        act(&mut i, &MOVE_TO_END_OF_DOCUMENT);
        assert_eq!(i.caret, 7);
    }

    #[test]
    fn caret_moves_by_chars_not_bytes() {
        let mut input = TextInput::default();
        input.insert("é日");
        assert_eq!(input.caret, 5);
        input.caret = input.prev_boundary();
        assert_eq!(input.caret, 2);
        input.caret = input.prev_boundary();
        assert_eq!(input.caret, 0);
        assert_eq!(input.next_boundary(), 2);
    }
}
