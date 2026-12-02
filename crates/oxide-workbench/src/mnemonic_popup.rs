//! Toggle Bookmark with Mnemonic (⌥F3, D-905), IntelliJ's: a grid of the
//! digits and letters a bookmark can be named by, those in use filled and
//! the caret line's own outlined; typing one (or clicking it) chooses it,
//! Escape closes. Choosing the line's own takes its bookmark away.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::widgets::{Popup, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

/// The characters, in IntelliJ's order: 1 to 9 and 0, then A to Z.
pub const CHARS: &str = "1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const COLS: usize = 10;
const CELL: f32 = 26.0;
const GAP: f32 = 4.0;
const PAD: f32 = 12.0;
const TITLE: f32 = 24.0;

struct Grid {
    used: Vec<char>,
    own: Option<char>,
    chosen: Rc<Cell<Option<char>>>,
    hover: Option<usize>,
    /// The overlay it's in (closed on a choice).
    overlay: WidgetId,
}

impl Grid {
    fn rows() -> usize {
        CHARS.len().div_ceil(COLS)
    }

    fn size() -> (f32, f32) {
        let w = PAD * 2.0 + COLS as f32 * CELL + (COLS - 1) as f32 * GAP;
        let h = PAD * 2.0 + TITLE + Self::rows() as f32 * (CELL + GAP) - GAP;
        (w, h)
    }

    fn cell(b: Rect, i: usize) -> Rect {
        let (r, c) = (i / COLS, i % COLS);
        Rect::new(
            b.x + PAD + c as f32 * (CELL + GAP),
            b.y + PAD + TITLE + r as f32 * (CELL + GAP),
            CELL,
            CELL,
        )
    }

    fn at(b: Rect, pos: (f32, f32)) -> Option<usize> {
        (0..CHARS.len()).find(|&i| {
            let r = Self::cell(b, i);
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        })
    }

    fn choose(&mut self, cx: &mut EventCx, c: char) {
        self.chosen.set(Some(c));
        cx.close_overlay(self.overlay);
    }
}

impl Widget for Grid {
    fn style(&self) -> Style {
        let (w, h) = Self::size();
        Style {
            size: Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        Self::size()
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let title = cx.text.shape_line(
            "Bookmark Mnemonic",
            &[],
            theme::UI_TEXT.get(),
            &ui_style(13.0),
            s,
        );
        cx.text.paint_line(cx.scene, &title, (b.x + PAD, b.y + PAD));
        for (i, c) in CHARS.chars().enumerate() {
            let r = Self::cell(b, i);
            let used = self.used.contains(&c);
            let fill = if used {
                theme::BOOKMARK_MNEMONIC
            } else if self.hover == Some(i) {
                theme::FILL
            } else {
                theme::POPUP
            };
            let border = if self.own == Some(c) {
                theme::FOCUS_RING
            } else {
                theme::BORDER
            };
            let width = if self.own == Some(c) { 2.0 } else { 1.0 };
            cx.scene.quad(
                Quad::fill(r, fill.get())
                    .rounded(4.0)
                    .border(width, border.get()),
            );
            let label = cx.text.shape_line(
                &c.to_string(),
                &[],
                theme::UI_TEXT.get(),
                &ui_style(12.0),
                s,
            );
            let x = ((r.x + (r.w - label.width / s) / 2.0) * s).round() / s;
            let y = ((r.y + (r.h - label.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &label, (x, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::KeyDown(key) => {
                let typed = key
                    .text
                    .as_ref()
                    .and_then(|t| t.chars().next())
                    .map(|c| c.to_ascii_uppercase());
                if let Some(c) = typed.filter(|c| CHARS.contains(*c)) {
                    self.choose(cx, c);
                    return true;
                }
                false
            }
            Event::Ime(winit::event::Ime::Commit(t)) => {
                match t.chars().next().map(|c| c.to_ascii_uppercase()) {
                    Some(c) if CHARS.contains(c) => {
                        self.choose(cx, c);
                        true
                    }
                    _ => false,
                }
            }
            Event::MouseMoved { pos } => {
                let at = Self::at(b, *pos);
                if at != self.hover {
                    for i in [self.hover, at].into_iter().flatten() {
                        cx.set_needs_display_in(Self::cell(b, i));
                    }
                    self.hover = at;
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = Self::at(b, *pos)
                    && let Some(c) = CHARS.chars().nth(i)
                {
                    self.choose(cx, c);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL {
            cx.close_overlay(self.overlay);
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::CANCEL
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Grid);
        cx.node
            .set_label("Bookmark Mnemonic: type a digit or letter");
    }

    oxide_ui::impl_as_any!();
}

/// The open picker: its overlay and the character chosen, once.
pub struct MnemonicPopup {
    overlay: WidgetId,
    chosen: Rc<Cell<Option<char>>>,
}

impl MnemonicPopup {
    /// Show it near the top of a `window_width` window: `used` are the
    /// mnemonics taken, `own` the caret line's.
    pub fn show(
        tree: &mut WidgetTree,
        used: Vec<char>,
        own: Option<char>,
        window_width: f32,
    ) -> Self {
        let chosen: Rc<Cell<Option<char>>> = Rc::default();
        let (w, _) = Grid::size();
        let x = ((window_width - w) / 2.0).max(0.0).round();
        let overlay = tree.show_overlay(
            Popup::default(),
            Rect::new(x, 80.0, w, 0.0),
            OverlayOptions {
                placement: Placement::Below,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let grid = tree.add_child(
            overlay,
            Grid {
                used,
                own,
                chosen: chosen.clone(),
                hover: None,
                overlay,
            },
        );
        tree.set_focus(Some(grid));
        Self { overlay, chosen }
    }

    /// The character chosen, once: `Some(Some(c))`; `Some(None)` once it
    /// closed without one; `None` while it's open.
    pub fn take(&self, tree: &WidgetTree) -> Option<Option<char>> {
        if let Some(c) = self.chosen.take() {
            return Some(Some(c));
        }
        (!tree.overlays().contains(&self.overlay)).then_some(None)
    }
}
