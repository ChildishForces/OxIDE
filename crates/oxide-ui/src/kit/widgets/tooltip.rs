//! A tooltip (D-164): a small dark label the tree shows when the mouse
//! rests on a widget whose `Widget::tooltip` answers, and closes when the
//! mouse moves on, a button is pressed or a key typed.

use oxide_render::{Quad, ShapedLine};
use taffy::Style;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme;

const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 4.0;

pub struct Tooltip {
    text: String,
    shaped: Option<(f32, ShapedLine)>,
}

impl Tooltip {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            shaped: None,
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> ShapedLine {
        if let Some((s, l)) = &self.shaped
            && *s == scale
        {
            return l.clone();
        }
        let l = text.shape_line(&self.text, &[], theme::UI_TEXT, &ui_style(12.0), scale);
        self.shaped = Some((scale, l.clone()));
        l
    }
}

impl Widget for Tooltip {
    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let l = self.shaped(cx.text, cx.scale);
        (
            l.width / cx.scale + 2.0 * PAD_X,
            l.height / cx.scale + 2.0 * PAD_Y,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(b, theme::POPUP)
                .rounded(4.0)
                .border(1.0, theme::BORDER),
        );
        let l = self.shaped(cx.text, s);
        cx.text.paint_line(
            cx.scene,
            &l,
            (b.x + PAD_X, b.y + (b.h - l.height / s) / 2.0),
        );
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tooltip);
        cx.node.set_label(self.text.clone());
    }

    crate::impl_as_any!();
}
