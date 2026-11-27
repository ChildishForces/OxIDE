//! Shimmering text (D-264): text whose glow sweeps across it while
//! something is under way ("Thinking", a running command), as OpenIDEA's
//! `.shimmer` does: a band brighter than the text, peaking in its middle,
//! crossing left to right every 2 s and starting again.
//!
//! The band is drawn as narrow clipped strips of the line in colours
//! between the base and the glow, so no new primitive is needed.
//! [`ShimmerText`] paints it for any widget (a summary row shimmers part of
//! its text); [`Shimmer`] is a label of it. Either redraws on a timer only
//! while active, about 30 times a second, and only its own bounds.

use std::time::{Duration, Instant};

use oxide_render::{Color, Rect, ShapedLine, TextStyle};
use taffy::Style;

use super::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme::{self, Paint, Token};

/// The shortest sweep, start to end (OpenIDEA's 2 s, for a short line).
pub const PERIOD: f32 = crate::theme::motion::SHIMMER_PERIOD.as_secs_f32();
/// How fast the band travels (logical px a second): a long line's sweep
/// takes longer than a short one's, at the same pace (D-298).
pub const SPEED: f32 = crate::theme::motion::SHIMMER_SPEED;

/// How long a sweep across a line `w` wide takes: the band's whole travel
/// at [`SPEED`], at least [`PERIOD`].
pub fn period(w: f32) -> f32 {
    ((w + 2.0 * half_width(w)) / SPEED).max(PERIOD)
}
/// Strips the band is drawn in, each side of its centre.
const STRIPS: usize = 6;
/// Between frames while it shimmers.
pub const FRAME: Duration = crate::theme::motion::FRAME_30;
/// The base colour and the glow (OpenIDEA's `--fg-muted` and `--fg`).
pub const BASE: Token = theme::SHIMMER;
pub const GLOW: Token = theme::SHIMMER_GLOW;

/// The band's half width for a line `w` wide: OpenIDEA's gradient is three
/// times the text with a band a fifth of it, so 0.3 of the text each side
/// (kept between 16 and 60 px).
pub fn half_width(w: f32) -> f32 {
    (0.3 * w).clamp(16.0, 60.0)
}

/// Where the band's centre is at `t` seconds, across a line `w` wide: it
/// enters from the left and leaves at the right, then starts again.
pub fn band_center(t: f32, w: f32) -> f32 {
    let half = half_width(w);
    let p = (t / period(w)).fract();
    -half + p * (w + 2.0 * half)
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    Color::rgba(
        a.r + (b.r - a.r) * k,
        a.g + (b.g - a.g) * k,
        a.b + (b.b - a.b) * k,
        a.a + (b.a - a.a) * k,
    )
}

/// Strip `j`'s brightness (0 at the band's edge, `STRIPS - 1` at its
/// centre), eased so the band has soft edges.
fn level(j: usize) -> f32 {
    let k = (j as f32 + 0.5) / STRIPS as f32;
    k * k * (3.0 - 2.0 * k)
}

/// A line of text that can shimmer, shaped once per scale.
pub struct ShimmerText {
    text: String,
    color: Paint,
    glow: Paint,
    /// The colours it was shaped in (a theme switch reshapes it).
    shaped_in: (Color, Color),
    style: TextStyle,
    /// The base line, then one a brightness level, for a scale.
    shaped: Option<(f32, ShapedLine, Vec<ShapedLine>)>,
    /// The same cut with "…" to a width, for (width, scale) (D-298).
    fit: Option<(f32, f32, ShapedLine, Vec<ShapedLine>)>,
    /// The last paint was cut to fit.
    was_cut: bool,
}

impl ShimmerText {
    pub fn new(
        text: impl Into<String>,
        color: impl Into<Paint>,
        glow: impl Into<Paint>,
        style: TextStyle,
    ) -> Self {
        Self {
            text: text.into(),
            color: color.into(),
            glow: glow.into(),
            shaped_in: (Color::TRANSPARENT, Color::TRANSPARENT),
            style,
            shaped: None,
            fit: None,
            was_cut: false,
        }
    }

    /// Whether it was cut with "…" the last time it was painted.
    pub fn was_cut(&self) -> bool {
        self.was_cut
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns whether it changed (re-measure and repaint then).
    pub fn set_text(&mut self, text: impl Into<String>) -> bool {
        let text = text.into();
        if text == self.text {
            return false;
        }
        self.text = text;
        self.shaped = None;
        self.fit = None;
        true
    }

    fn shape(&mut self, text: &mut oxide_render::TextSystem, s: f32) {
        let colors = (self.color.get(), self.glow.get());
        if colors != self.shaped_in {
            self.shaped_in = colors;
            self.shaped = None;
            self.fit = None;
        }
        let (color, glow) = colors;
        if self.shaped.as_ref().is_none_or(|(sc, ..)| *sc != s) {
            let base = text.shape_line(&self.text, &[], color, &self.style, s);
            let levels = (0..STRIPS)
                .map(|j| {
                    let color = mix(color, glow, level(j));
                    text.shape_line(&self.text, &[], color, &self.style, s)
                })
                .collect();
            self.shaped = Some((s, base, levels));
        }
    }

    /// Its size (logical px).
    pub fn size(&mut self, text: &mut oxide_render::TextSystem, s: f32) -> (f32, f32) {
        self.shape(text, s);
        let line = &self.shaped.as_ref().unwrap().1;
        (line.width / s, line.height / s)
    }

    /// Paint it with its top-left at `at`; shimmering if `t` (seconds since
    /// it started) is given, else still in its base colour.
    pub fn paint(&mut self, cx: &mut DrawCx, at: (f32, f32), t: Option<f32>) {
        self.paint_within(cx, at, t, f32::INFINITY);
    }

    /// [`paint`](Self::paint) in at most `max_w` (logical px): cut with
    /// "…" to fit when it's wider (D-298), shimmering just the same.
    pub fn paint_within(&mut self, cx: &mut DrawCx, at: (f32, f32), t: Option<f32>, max_w: f32) {
        let s = cx.scale;
        self.shape(cx.text, s);
        let whole = self.shaped.as_ref().unwrap().1.width / s;
        let cut = whole > max_w + 0.5;
        self.was_cut = cut;
        if cut && self.fit.as_ref().is_none_or(|f| f.0 != max_w || f.1 != s) {
            let (base, glow) = self.shaped_in;
            let mut lines = (0..=STRIPS).map(|j| {
                let color = if j == 0 {
                    base
                } else {
                    mix(base, glow, level(j - 1))
                };
                super::popup::elide(cx.text, &self.text, max_w, color, false, &self.style, s)
            });
            let base = lines.next().unwrap();
            self.fit = Some((max_w, s, base, lines.collect()));
        }
        let (base, levels) = if cut {
            let f = self.fit.as_ref().unwrap();
            (&f.2, &f.3)
        } else {
            let f = self.shaped.as_ref().unwrap();
            (&f.1, &f.2)
        };
        let (x, y) = (at.0, (at.1 * s).round() / s);
        let Some(t) = t else {
            cx.text.paint_line(cx.scene, base, (x, y));
            return;
        };
        let (w, h) = (base.width / s, base.height / s);
        let half = half_width(w);
        let c = x + band_center(t, w);
        let strip = half / STRIPS as f32;
        // The base outside the band.
        for clip in [
            Rect::new(x - 2.0, y, (c - half - x + 2.0).max(0.0), h),
            Rect::new(c + half, y, (x + w + 2.0 - c - half).max(0.0), h),
        ] {
            if clip.w > 0.0 {
                cx.scene.push_clip(clip);
                cx.text.paint_line(cx.scene, base, (x, y));
                cx.scene.pop_clip();
            }
        }
        // The band's strips, brightest at its centre.
        for i in 0..2 * STRIPS {
            let x0 = c - half + i as f32 * strip;
            if x0 + strip < x - 2.0 || x0 > x + w + 2.0 {
                continue;
            }
            let j = if i < STRIPS { i } else { 2 * STRIPS - 1 - i };
            cx.scene.push_clip(Rect::new(x0, y, strip, h));
            cx.text.paint_line(cx.scene, &levels[j], (x, y));
            cx.scene.pop_clip();
        }
    }
}

/// A label that shimmers while active.
pub struct Shimmer {
    line: ShimmerText,
    active: bool,
    epoch: Instant,
}

impl Shimmer {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            line: ShimmerText::new(text, BASE, GLOW, ui_style(theme::UI_FONT_SIZE)),
            active: true,
            epoch: Instant::now(),
        }
    }

    /// A smaller one (12 px, a summary's size).
    pub fn small(text: impl Into<String>) -> Self {
        Self {
            line: ShimmerText::new(text, BASE, GLOW, ui_style(12.0)),
            active: true,
            epoch: Instant::now(),
        }
    }

    pub fn text(&self) -> &str {
        self.line.text()
    }

    /// Through `tree.get_mut` (re-measures and repaints it).
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.line.set_text(text);
    }

    /// Shimmering or still. Through `tree.get_mut`.
    pub fn set_active(&mut self, active: bool) {
        if active && !self.active {
            self.epoch = Instant::now();
        }
        self.active = active;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Widget for Shimmer {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        self.line.size(cx.text, cx.scale)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let (_, h) = self.line.size(cx.text, cx.scale);
        let t = self.active.then(|| self.epoch.elapsed().as_secs_f32());
        self.line.paint(cx, (b.x, b.y + (b.h - h) / 2.0), t);
        if self.active {
            cx.set_needs_display_in_at(b, Instant::now() + FRAME);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(self.line.text());
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The band starts off the left edge and ends off the right, then
    /// starts again; it's 0.3 of the text each side.
    #[test]
    fn a_long_line_sweeps_at_the_same_pace() {
        assert_eq!(period(100.0), PERIOD, "a short line: the least");
        let (short, long) = (period(300.0), period(900.0));
        assert!(short > PERIOD && long > short);
        let pace = |w: f32| (w + 2.0 * half_width(w)) / period(w);
        assert!((pace(300.0) - SPEED).abs() < 0.01 && (pace(900.0) - SPEED).abs() < 0.01);
        // Halfway through its own sweep, the band is at the middle.
        assert!((band_center(long / 2.0, 900.0) - 450.0).abs() < 0.5);
    }

    #[test]
    fn the_band_sweeps_across_and_repeats() {
        let half = half_width(100.0);
        assert!((half - 30.0).abs() < 1e-4);
        assert_eq!(band_center(0.0, 100.0), -half);
        let mid = band_center(PERIOD / 2.0, 100.0);
        assert!((mid - 50.0).abs() < 0.01);
        assert!(band_center(PERIOD * 0.999, 100.0) > 100.0 + half - 1.0);
        assert_eq!(band_center(PERIOD, 100.0), -half);
        assert_eq!(half_width(10.0), 16.0);
    }
}
