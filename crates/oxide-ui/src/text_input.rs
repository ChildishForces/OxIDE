//! Single-line text input with IME composition (preedit) support.
//!
//! macOS delivers plain typing as `KeyboardInput { text }` and composed text
//! (CJK input methods, dead keys) as `Ime::Preedit` / `Ime::Commit`, never
//! both for the same keystroke, so both paths insert. See DECISIONS.md D-023.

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
    pub preedit: Option<Preedit>,
    /// Where the caret was last painted (logical px), for the IME candidate
    /// window position.
    pub caret_rect: Rect,
}

impl TextInput {
    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.preedit = None;
    }

    pub fn insert(&mut self, s: &str) {
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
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

    /// Perform an editing/caret action (ADR 0002). Ignored while composing
    /// (the input method owns the keyboard).
    pub fn perform(&mut self, action: &crate::kit::Action) -> InputResult {
        use crate::kit::actions::*;
        if self.preedit.is_some() {
            return InputResult::Ignored;
        }
        let a = action;
        if *a == DELETE_BACKWARD && self.caret > 0 {
            let start = self.prev_boundary();
            self.text.replace_range(start..self.caret, "");
            self.caret = start;
            InputResult::Edited
        } else if *a == DELETE_FORWARD && self.caret < self.text.len() {
            let end = self.next_boundary();
            self.text.replace_range(self.caret..end, "");
            InputResult::Edited
        } else if *a == MOVE_LEFT {
            self.caret = self.prev_boundary();
            InputResult::Changed
        } else if *a == MOVE_RIGHT {
            self.caret = self.next_boundary();
            InputResult::Changed
        } else if *a == MOVE_TO_BEGINNING_OF_LINE || *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            self.caret = 0;
            InputResult::Changed
        } else if *a == MOVE_TO_END_OF_LINE || *a == MOVE_TO_END_OF_DOCUMENT {
            self.caret = self.text.len();
            InputResult::Changed
        } else if *a == DELETE_BACKWARD || *a == DELETE_FORWARD {
            // At the start/end: handled, nothing to delete (don't let the
            // keystroke travel on and delete something else).
            InputResult::Changed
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
            MOVE_LEFT,
            MOVE_RIGHT,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
        ]
        .contains(action)
    }

    pub fn handle(&mut self, event: &WindowEvent) -> InputResult {
        match event {
            WindowEvent::Ime(ime) => match ime {
                Ime::Preedit(text, cursor) => {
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
                        self.caret = self.prev_boundary();
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        self.caret = self.next_boundary();
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::Home) => {
                        self.caret = 0;
                        InputResult::Changed
                    }
                    Key::Named(NamedKey::End) => {
                        self.caret = self.text.len();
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
        scene.quad(Quad::fill(self.caret_rect, theme::CARET));
        line
    }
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
