//! A tooltip (D-164): a small dark label the tree shows when the mouse
//! rests on a widget whose `Widget::tooltip` answers, and closes when the
//! mouse moves on, a button is pressed or a key typed. Its text may run to
//! several lines (`\n`; D-317).

use oxide_render::{Quad, ShapedLine};
use taffy::Style;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme;

const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 4.0;

pub struct Tooltip {
    text: String,
    /// Each line shaped, at a scale.
    shaped: Option<(f32, Vec<ShapedLine>)>,
}

impl Tooltip {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: crate::i18n::tr_owned(text.into()),
            shaped: None,
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> Vec<ShapedLine> {
        if let Some((s, l)) = &self.shaped
            && *s == scale
        {
            return l.clone();
        }
        let lines: Vec<ShapedLine> = self
            .text
            .lines()
            .map(|t| text.shape_line(t, &[], theme::UI_TEXT.get(), &ui_style(12.0), scale))
            .collect();
        self.shaped = Some((scale, lines.clone()));
        lines
    }
}

impl Widget for Tooltip {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style::default()
    }

    /// The mouse goes through to what's under it, as AppKit's tooltips
    /// do: one pushed under the cursor (at the window's edge) would
    /// otherwise take the hover from its trigger and close, then show
    /// again on the next move (D-278).
    fn hit_testable(&self) -> bool {
        false
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let lines = self.shaped(cx.text, cx.scale);
        let w = lines.iter().map(|l| l.width).fold(0.0, f32::max);
        let h: f32 = lines.iter().map(|l| l.height).sum();
        (w / cx.scale + 2.0 * PAD_X, h / cx.scale + 2.0 * PAD_Y)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(4.0)
                .border(1.0, theme::BORDER.get()),
        );
        let lines = self.shaped(cx.text, s);
        let h: f32 = lines.iter().map(|l| l.height / s).sum();
        let mut y = b.y + (b.h - h) / 2.0;
        for l in &lines {
            cx.text
                .paint_line(cx.scene, l, (b.x + PAD_X, (y * s).round() / s));
            y += l.height / s;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tooltip);
        cx.node.set_label(self.text.clone());
    }

    crate::impl_as_any!();
}

/// A tool window stripe's tooltip (D-240), as IntelliJ's: larger, beside
/// its button, the name and then its shortcut muted (`"Commit  ⌘0"`: what
/// follows two spaces is the shortcut).
pub struct RailTooltip {
    title: String,
    keys: String,
    shaped: Option<(f32, ShapedLine, ShapedLine)>,
}

const RAIL_PAD_X: f32 = 10.0;
const RAIL_H: f32 = 30.0;
const RAIL_GAP: f32 = 10.0;

impl RailTooltip {
    pub fn new(text: &str) -> Self {
        let (title, keys) = text.split_once("  ").unwrap_or((text, ""));
        Self {
            title: crate::i18n::tr(title.trim()).into_owned(),
            keys: keys.trim().to_string(),
            shaped: None,
        }
    }

    fn shaped(
        &mut self,
        text: &mut oxide_render::TextSystem,
        scale: f32,
    ) -> (ShapedLine, ShapedLine) {
        if self.shaped.as_ref().is_none_or(|(s, ..)| *s != scale) {
            let style = ui_style(13.0);
            let t = text.shape_line(&self.title, &[], theme::UI_TEXT.get(), &style, scale);
            let k = text.shape_line(
                &self.keys,
                &[],
                theme::UI_TEXT_SECONDARY.get(),
                &style,
                scale,
            );
            self.shaped = Some((scale, t, k));
        }
        let (_, t, k) = self.shaped.as_ref().unwrap();
        (t.clone(), k.clone())
    }
}

impl Widget for RailTooltip {
    fn style(&self) -> Style {
        Style::default()
    }

    /// The mouse goes through to what's under it, as AppKit's tooltips
    /// do: one pushed under the cursor (at the window's edge) would
    /// otherwise take the hover from its trigger and close, then show
    /// again on the next move (D-278).
    fn hit_testable(&self) -> bool {
        false
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let s = cx.scale;
        let (t, k) = self.shaped(cx.text, s);
        let keys = if self.keys.is_empty() {
            0.0
        } else {
            RAIL_GAP + k.width / s
        };
        ((t.width / s + keys + 2.0 * RAIL_PAD_X).ceil(), RAIL_H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(6.0)
                .border(1.0, theme::LINE.get()),
        );
        let (t, k) = self.shaped(cx.text, s);
        let y = ((b.y + (b.h - t.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &t, (b.x + RAIL_PAD_X, y));
        if !self.keys.is_empty() {
            let x = b.x + RAIL_PAD_X + t.width / s + RAIL_GAP;
            cx.text.paint_line(cx.scene, &k, (x, y));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tooltip);
        let label = if self.keys.is_empty() {
            self.title.clone()
        } else {
            format!("{} {}", self.title, self.keys)
        };
        cx.node.set_label(label);
    }

    crate::impl_as_any!();
}
