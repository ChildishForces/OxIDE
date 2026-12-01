//! Prose (D-399, D-431): a paragraph that wraps to the width it's given,
//! with `code` in backticks set in the monospace font. Made for the style
//! guide; the Documentation window's leads use it too.

use std::ops::Range;

use oxide_render::{Color, ShapedLine, SpanStyle};
use taffy::{LengthPercentageAuto, Size, Style};

use crate::kit::widgets::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme::{self, Paint};

/// A paragraph that wraps to the width it's given (up to `max`), with
/// `code` in backticks set in the monospace font.
pub struct Prose {
    text: String,
    spans: Vec<(Range<usize>, bool)>,
    size: f32,
    weight: f32,
    color: Paint,
    max: f32,
    /// All of it in the monospace font (code shown as it is).
    mono: bool,
    /// Shaped at a width, a scale and a colour.
    shaped: Option<(f32, f32, Color, ShapedLine)>,
}

impl Prose {
    pub fn new(text: &str) -> Self {
        // Backticks mark code: drop them, remember the ranges.
        let mut plain = String::with_capacity(text.len());
        let mut spans = Vec::new();
        let mut code = false;
        let mut start = 0;
        for part in text.split('`') {
            if !part.is_empty() {
                start = plain.len();
                plain.push_str(part);
                spans.push((start..plain.len(), code));
            }
            code = !code;
        }
        let _ = start;
        Self {
            text: plain,
            spans,
            size: 13.0,
            weight: 400.0,
            color: theme::UI_TEXT.into(),
            max: f32::INFINITY,
            mono: false,
            shaped: None,
        }
    }

    /// Text as it is: backticks are kept, not read as code's marks (a
    /// command shown for consent, D-700).
    pub fn plain(text: &str) -> Self {
        let mut p = Self::new("");
        p.text = text.to_string();
        p.spans = if text.is_empty() {
            Vec::new()
        } else {
            vec![(0..text.len(), false)]
        };
        p
    }

    /// Set in the monospace font, in its own colour (a command, a path).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, c: impl Into<Paint>) -> Self {
        self.color = c.into();
        self
    }

    /// The widest it wraps at, however much room it has (a readable
    /// measure for long text).
    pub fn max_width(mut self, w: f32) -> Self {
        self.max = w;
        self
    }

    fn shape(
        &mut self,
        text: &mut oxide_render::TextSystem,
        width: f32,
        scale: f32,
    ) -> &ShapedLine {
        let color = self.color.get();
        let stale = self
            .shaped
            .as_ref()
            .is_none_or(|(w, s, c, _)| *w != width || *s != scale || *c != color);
        if stale {
            let mut style = ui_style(self.size);
            style.weight = self.weight;
            style.line_height = 1.45;
            let code = theme::LINK_BRIGHT.get();
            let mono = self.mono;
            let spans: Vec<(Range<usize>, SpanStyle)> = self
                .spans
                .iter()
                .map(|(r, is_code)| {
                    (
                        r.clone(),
                        if mono {
                            SpanStyle {
                                color,
                                family: Some(theme::MONO_FONT),
                                ..Default::default()
                            }
                        } else if *is_code {
                            SpanStyle {
                                color: code,
                                family: Some(theme::MONO_FONT),
                                ..Default::default()
                            }
                        } else {
                            color.into()
                        },
                    )
                })
                .collect();
            let line = text.shape_block(&self.text, &spans, color, &style, scale, width);
            self.shaped = Some((width, scale, color, line));
        }
        &self.shaped.as_ref().unwrap().3
    }
}

impl Widget for Prose {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let w = width.unwrap_or(self.max).min(self.max).max(40.0);
        let s = cx.scale;
        let line = self.shape(cx.text, w, s);
        ((line.width / s).ceil().min(w), line.height / s)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        // Wrapped at the width laid out (a hair over, so a measured line
        // that just fitted still does).
        let w = (b.w + 0.5).min(self.max);
        let s = cx.scale;
        let line = self.shape(cx.text, w, s).clone();
        cx.text
            .paint_line(cx.scene, &line, (b.x, (b.y * s).round() / s));
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Paragraph);
        cx.node.set_value(self.text.as_str());
    }

    crate::impl_as_any!();
}
