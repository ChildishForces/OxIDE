//! A clipped item shown in full (D-230), IntelliJ's expandable items: when
//! the mouse rests on a row whose content runs past its view's edge, the
//! tree shows the whole row as an overlay over it, past the edge (onto the
//! editor beside a tool window). A widget offers one with
//! `Widget::expansion`; the overlay lets the mouse through, so the row
//! underneath keeps the hover and takes clicks.

use std::ops::Range;

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine, SpanStyle, TextStyle};

use taffy::{Dimension, Style};

use crate::kit::{DrawCx, Widget};

/// What to show for a clipped item.
#[derive(Clone)]
pub struct Expansion {
    /// What it shows (a row), so moving within it keeps it up.
    pub key: u64,
    /// Where it's drawn, window px: over the item, past the view's edge.
    pub rect: Rect,
    pub background: Color,
    /// Its corners' radius (a row's highlight's, D-239).
    pub radius: f32,
    /// An outline from this x (window px) on: only where it sticks out of
    /// its view (D-239), in this colour.
    pub border: Option<(f32, Color)>,
    /// An icon and where it goes, relative to `rect`.
    pub icon: Option<(Icon, Rect)>,
    pub text: String,
    pub spans: Vec<(Range<usize>, SpanStyle)>,
    pub color: Color,
    pub style: TextStyle,
    /// The text's left edge, relative to `rect`.
    pub text_x: f32,
}

/// The overlay drawing an [`Expansion`].
pub struct ExpansionView {
    e: Expansion,
    shaped: Option<(f32, ShapedLine)>,
}

impl ExpansionView {
    pub fn new(e: Expansion) -> Self {
        Self { e, shaped: None }
    }
}

impl Widget for ExpansionView {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::length(self.e.rect.w),
                height: Dimension::length(self.e.rect.h),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene
            .quad(Quad::fill(b, self.e.background).rounded(self.e.radius));
        // The outline, clipped to where it's past the view's edge.
        if let Some((from, color)) = self.e.border {
            let clip = Rect::new(
                from,
                b.y - 1.0,
                (b.x + b.w + 1.0 - from).max(0.0),
                b.h + 2.0,
            );
            cx.scene.push_clip(clip);
            cx.scene.quad(
                Quad::fill(b, Color::TRANSPARENT)
                    .rounded(self.e.radius)
                    .border(1.0, color),
            );
            cx.scene.pop_clip();
        }
        if let Some((icon, r)) = &self.e.icon {
            cx.text
                .paint_icon(cx.scene, icon, (b.x + r.x, b.y + r.y), r.w, 1.0);
        }
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let line = cx.text.shape_line_styled(
                &self.e.text,
                &self.e.spans,
                self.e.color,
                &self.e.style,
                s,
            );
            self.shaped = Some((s, line));
        }
        if let Some((_, line)) = &self.shaped {
            let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, line, (b.x + self.e.text_x, y));
        }
    }

    /// The mouse goes through to the row underneath.
    fn hit_testable(&self) -> bool {
        false
    }

    crate::impl_as_any!();
}
