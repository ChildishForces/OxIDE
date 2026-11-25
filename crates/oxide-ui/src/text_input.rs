//! Single-line text input with IME composition (preedit) support.
//!
//! macOS delivers plain typing as `KeyboardInput { text }` and composed text
//! (CJK input methods, dead keys) as `Ime::Preedit` / `Ime::Commit`, never
//! both for the same keystroke, so both paths insert. See DECISIONS.md D-023.
//!
//! A selection runs from `anchor` to `caret` (D-194): ⌘A, ⇧ with the caret
//! moves, and the owner's mouse handling make one; typing, deleting and
//! pasting replace it; ⌘C and ⌘X copy it.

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
}

impl TextInput {
    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.anchor = None;
        self.preedit = None;
    }

    /// Insert `s` at the caret, replacing the selection.
    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
    }

    /// The selected bytes, if any (empty and stale ones aren't).
    pub fn selection(&self) -> Option<std::ops::Range<usize>> {
        let a = self.anchor?;
        let ok = |i: usize| i <= self.text.len() && self.text.is_char_boundary(i);
        (a != self.caret && ok(a) && ok(self.caret)).then(|| a.min(self.caret)..a.max(self.caret))
    }

    /// Remove the selection, the caret where it was. Whether there was one.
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
    }

    /// Select the word (or run of other characters) around byte `at`.
    pub fn select_word_at(&mut self, at: usize) {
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
        self.anchor = Some(start);
        self.caret = end;
    }

    /// Move the caret to `to`, extending the selection or dropping it.
    pub fn move_to(&mut self, to: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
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
        } else if *a == MOVE_TO_BEGINNING_OF_LINE || *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            Some((0, false))
        } else if *a == MOVE_TO_END_OF_LINE || *a == MOVE_TO_END_OF_DOCUMENT {
            Some((end, false))
        } else if *a == MOVE_TO_BEGINNING_OF_LINE_SEL || *a == MOVE_TO_BEGINNING_OF_DOCUMENT_SEL {
            Some((0, true))
        } else if *a == MOVE_TO_END_OF_LINE_SEL || *a == MOVE_TO_END_OF_DOCUMENT_SEL {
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
        } else if *a == DELETE_BACKWARD || *a == DELETE_FORWARD || *a == DELETE_WORD_BACKWARD {
            if self.delete_selection() {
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
            self.caret = range.start;
            self.text.replace_range(range, "");
            InputResult::Edited
        } else if *a == COPY || *a == CUT {
            // Handled even with nothing selected: the editor behind the
            // field mustn't copy its own selection instead.
            let Some(r) = sel else {
                return InputResult::Changed;
            };
            crate::clipboard::set(&self.text[r]);
            if *a == CUT {
                self.delete_selection();
                return InputResult::Edited;
            }
            InputResult::Changed
        } else if *a == PASTE {
            // One line: line breaks become spaces.
            let Some(t) = crate::clipboard::get() else {
                return InputResult::Changed;
            };
            let t = t
                .trim_end_matches(['\n', '\r'])
                .replace("\r\n", " ")
                .replace(['\n', '\r'], " ");
            self.insert(&t);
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
        ]
        .contains(action)
    }

    pub fn handle(&mut self, event: &WindowEvent) -> InputResult {
        match event {
            WindowEvent::Ime(ime) => match ime {
                Ime::Preedit(text, cursor) => {
                    // Composing over a selection replaces it.
                    if !text.is_empty() {
                        self.delete_selection();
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
                ) && self.delete_selection()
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
                        self.text.replace_range(start..self.caret, "");
                        self.caret = start;
                        InputResult::Edited
                    }
                    Key::Named(NamedKey::Delete) if self.caret < self.text.len() => {
                        let end = self.next_boundary();
                        self.text.replace_range(self.caret..end, "");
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
        scene.quad(Quad::fill(self.caret_rect, theme::CARET.get()));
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
