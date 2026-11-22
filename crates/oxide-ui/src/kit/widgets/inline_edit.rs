//! A one-line editor drawn over text in place (IntelliJ's in-place
//! rename, D-097): the owner's font and line height, as wide as its text
//! (at least `min_width`, so the text under it stays covered). It opens
//! with everything selected, so typing replaces it. Enter accepts, Escape
//! cancels.

use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect, ShapedLine, TextStyle};

use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

const BLINK: Duration = Duration::from_millis(500);
/// Text inset from the outline (logical px).
const PAD: f32 = 2.0;
const BG: Color = theme::BG;
const OUTLINE: Color = Color::hex(0x3574f0);
const SELECTION: Color = Color::hex(0x214283);

/// Called once: `Some(text)` on Enter, `None` on Escape.
pub type DoneCallback = Box<dyn FnMut(&mut EventCx, Option<&str>)>;

pub struct InlineEdit {
    input: TextInput,
    /// The whole text is selected (typing replaces it), as when it opens.
    all: bool,
    style: TextStyle,
    height: f32,
    min_w: f32,
    on_done: Option<DoneCallback>,
    shaped: Option<(f32, ShapedLine)>,
    blink_epoch: Instant,
    caret_rect: Option<Rect>,
}

impl InlineEdit {
    /// Edit `text` in `family` at `size`, in rows `height` tall.
    pub fn new(text: &str, family: &'static str, size: f32, height: f32) -> Self {
        Self {
            input: TextInput {
                text: text.to_string(),
                caret: text.len(),
                ..Default::default()
            },
            all: !text.is_empty(),
            style: TextStyle {
                family: family.into(),
                size,
                line_height: height / size,
                cell_grid: true,
                weight: 400.0,
            },
            height,
            min_w: 0.0,
            on_done: None,
            shaped: None,
            blink_epoch: Instant::now(),
            caret_rect: None,
        }
    }

    /// At least this wide (logical px).
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_w = w;
        self
    }

    pub fn on_done(mut self, f: impl FnMut(&mut EventCx, Option<&str>) + 'static) -> Self {
        self.on_done = Some(Box::new(f));
        self
    }

    pub fn text(&self) -> &str {
        &self.input.text
    }

    fn done(&mut self, cx: &mut EventCx, accept: bool) {
        if let Some(mut f) = self.on_done.take() {
            let text = self.input.text.clone();
            f(cx, accept.then_some(text.as_str()));
        }
        cx.close_overlay(cx.id());
    }

    /// The text changed: maybe a new width.
    fn edited(&mut self, cx: &mut EventCx) {
        self.shaped = None;
        self.blink_epoch = Instant::now();
        cx.set_needs_layout();
        cx.set_needs_display();
        cx.accessibility_changed();
    }
}

impl Widget for InlineEdit {
    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let (display, ..) = self.input.display();
        let line = cx
            .text
            .shape_line(&display, &[], theme::TEXT, &self.style, cx.scale);
        let w = (line.width / cx.scale + 2.0 * PAD + 2.0).max(self.min_w);
        (w.ceil(), self.height)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene
            .quad(Quad::fill(b, BG).rounded(2.0).border(1.0, OUTLINE));
        let (display, preedit, caret) = self.input.display();
        let line = cx
            .text
            .shape_line(&display, &[], theme::TEXT, &self.style, s);
        let ox = b.x + PAD;
        let y = b.y + (b.h - line.height / s) / 2.0;
        if self.all && preedit.is_none() {
            let w = line.width / s;
            cx.scene.quad(Quad::fill(
                Rect::new(ox, b.y + 2.0, w, b.h - 4.0),
                SELECTION,
            ));
        }
        cx.text.paint_line(cx.scene, &line, (ox, y));
        if let Some(r) = preedit {
            let x0 = ox + line.x_for_byte(r.start) / s;
            let x1 = ox + line.x_for_byte(r.end) / s;
            cx.scene.quad(Quad::fill(
                Rect::new(x0, b.y + b.h - 3.0, x1 - x0, 1.0),
                theme::TEXT,
            ));
        }
        let x = ox + line.x_for_byte(caret) / s;
        let caret_rect = Rect::new(x, b.y + 2.0, 1.5, b.h - 4.0);
        self.caret_rect = Some(caret_rect);
        if cx.is_focused() && cx.is_window_focused() {
            let phase = self.blink_epoch.elapsed().as_millis() / BLINK.as_millis();
            if phase.is_multiple_of(2) {
                cx.scene.quad(Quad::fill(caret_rect, theme::CARET));
            }
            cx.set_needs_display_at(self.blink_epoch + BLINK * (phase as u32 + 1));
        }
        self.shaped = Some((s, line));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::KeyDown(_) | Event::Ime(_) => {
                // Typing over the selection replaces it.
                let types = match event {
                    Event::KeyDown(k) => {
                        let m = cx.modifiers();
                        !m.super_key()
                            && !m.control_key()
                            && k.text.as_deref().is_some_and(|t| {
                                !t.is_empty() && t.chars().all(|c| !c.is_control())
                            })
                    }
                    Event::Ime(winit::event::Ime::Commit(_) | winit::event::Ime::Preedit(..)) => {
                        true
                    }
                    _ => false,
                };
                let we = match event {
                    Event::KeyDown(k) => winit::event::WindowEvent::KeyboardInput {
                        device_id: winit::event::DeviceId::dummy(),
                        event: k.clone(),
                        is_synthetic: false,
                    },
                    Event::Ime(i) => winit::event::WindowEvent::Ime(i.clone()),
                    _ => unreachable!(),
                };
                let mut cleared = false;
                if types && self.all {
                    self.input.clear();
                    self.all = false;
                    cleared = true;
                }
                let result = self.input.handle(&we);
                if result == InputResult::Ignored && !cleared {
                    return false;
                }
                self.edited(cx);
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some((scale, line)) = &self.shaped {
                    let x = (pos.0 - cx.bounds().x - PAD) * scale;
                    self.input.caret = line.byte_for_x(x).min(self.input.text.len());
                }
                self.all = false;
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::FocusGained => {
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
            Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::INSERT_NEWLINE {
            self.done(cx, true);
            return true;
        }
        if *action == actions::CANCEL {
            self.done(cx, false);
            return true;
        }
        if self.all {
            let a = action;
            if *a == actions::DELETE_BACKWARD || *a == actions::DELETE_FORWARD {
                self.input.clear();
                self.all = false;
                self.edited(cx);
                return true;
            }
            if *a == actions::MOVE_LEFT || *a == actions::MOVE_TO_BEGINNING_OF_LINE {
                self.input.caret = 0;
                self.all = false;
                self.edited(cx);
                return true;
            }
            if *a == actions::MOVE_RIGHT || *a == actions::MOVE_TO_END_OF_LINE {
                self.input.caret = self.input.text.len();
                self.all = false;
                self.edited(cx);
                return true;
            }
        }
        match self.input.perform(action) {
            InputResult::Ignored => false,
            InputResult::Edited => {
                self.edited(cx);
                true
            }
            InputResult::Changed => {
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
        }
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE
            || *action == actions::CANCEL
            || TextInput::validates(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.caret_rect
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TextInput);
        cx.node.set_value(self.input.text.as_str());
        cx.node.add_action(accesskit::Action::Focus);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{OverlayOptions, Placement, WidgetTree};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn open(
        text: &str,
    ) -> (
        WidgetTree,
        crate::kit::WidgetId,
        Rc<RefCell<Vec<Option<String>>>>,
    ) {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(taffy::Style::default()));
        tree.set_root(root);
        let got: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let g = got.clone();
        let edit = InlineEdit::new(text, theme::MONO_FONT, 13.0, 20.0)
            .on_done(move |_, t| g.borrow_mut().push(t.map(str::to_string)));
        let id = tree.show_overlay(
            edit,
            Rect::new(100.0, 50.0, 8.0, 20.0),
            OverlayOptions {
                placement: Placement::At,
                takes_keys_first: true,
                ..Default::default()
            },
        );
        tree.set_focus(Some(id));
        let mut text_system = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text_system);
        (tree, id, got)
    }

    #[test]
    fn sits_on_its_anchor_and_typing_replaces_the_selection() {
        let (mut tree, id, got) = open("old_name");
        let f = tree.frame(id);
        assert_eq!(
            (f.x, f.y, f.h),
            (100.0, 50.0, 20.0),
            "exactly over the text"
        );
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("n".into())));
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("ew".into())));
        assert_eq!(tree.get_mut_quiet::<InlineEdit>(id).unwrap().text(), "new");
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(got.borrow().as_slice(), [Some("new".to_string())]);
        assert!(tree.overlays().is_empty(), "closed");
    }

    #[test]
    fn arrows_drop_the_selection_and_escape_cancels() {
        let (mut tree, id, got) = open("count");
        tree.perform_action(&actions::MOVE_RIGHT);
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("er".into())));
        assert_eq!(
            tree.get_mut_quiet::<InlineEdit>(id).unwrap().text(),
            "counter"
        );
        tree.perform_action(&actions::CANCEL);
        assert_eq!(got.borrow().as_slice(), [None]);
        assert!(tree.overlays().is_empty());
    }
}
