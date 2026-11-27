//! A linear progress bar (D-406), flat or wavy (Material 3's expressive
//! progress indicator), determinate (a value from 0 to 1) or indeterminate.
//!
//! The filled part is the progress blue (`CHECKED`, as the status bar's
//! tasks), the rest a flat track (`FILL_STRONG`), with a gap between them
//! and, when wavy and determinate, Material's stop dot at the track's end
//! (the flat bar has none: there it reads as a stray dot, D-414). The wavy bar's
//! filled part is a travelling sine wave whose height eases in from its
//! ends, so it starts and finishes flat. The renderer draws quads and
//! glyphs only, so a wave is round quads a fraction of a pixel apart.
//!
//! Animation is timed redraws of just the bar: while indeterminate, while
//! wavy and between 0 and 1, and for 300 ms after a new value (the fill
//! eases to it). A flat bar at rest asks for nothing.

use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect};
use taffy::{Dimension, Style};

use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme;

/// The flat bar's thickness, and the wave's stroke, height and length.
const THICK: f32 = 4.0;
const STROKE: f32 = 3.0;
const AMPLITUDE: f32 = 2.5;
const WAVELENGTH: f32 = 24.0;
/// Between the filled part and the track.
const GAP: f32 = 4.0;
/// How long the fill takes to reach a new value.
const EASE: Duration = Duration::from_millis(300);
/// The wave travels this many px a second; an indeterminate cycle.
const SPEED: f32 = 30.0;
const CYCLE: f32 = 1.8;
const FRAME: Duration = Duration::from_micros(16_667);

pub struct ProgressBar {
    /// `None`: indeterminate.
    value: Option<f32>,
    /// The value the fill is easing from, and since when.
    from: f32,
    since: Option<Instant>,
    wavy: bool,
    width: f32,
    epoch: Instant,
}

impl ProgressBar {
    /// A bar filled to `value` (0 to 1).
    pub fn determinate(value: f32) -> Self {
        Self::make(Some(value.clamp(0.0, 1.0)))
    }

    /// A bar that says work is going on without saying how much is left.
    pub fn indeterminate() -> Self {
        Self::make(None)
    }

    fn make(value: Option<f32>) -> Self {
        Self {
            value,
            from: value.unwrap_or(0.0),
            since: None,
            wavy: false,
            width: 200.0,
            epoch: Instant::now(),
        }
    }

    /// Material 3's wavy bar: the filled part a travelling wave.
    pub fn wavy(mut self) -> Self {
        self.wavy = true;
        self
    }

    /// Its width when nothing stretches it (logical px; 200 by default).
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    pub fn value(&self) -> Option<f32> {
        self.value
    }

    /// A new value (`None`: indeterminate), through `tree.get_mut`. The
    /// fill eases from where it is to it.
    pub fn set_value(&mut self, value: Option<f32>) {
        let value = value.map(|v| v.clamp(0.0, 1.0));
        if value == self.value {
            return;
        }
        self.from = self.shown(Instant::now());
        self.since = value.is_some().then(Instant::now);
        self.value = value;
    }

    /// The fill's value now, eased toward the value set.
    fn shown(&self, now: Instant) -> f32 {
        let Some(to) = self.value else {
            return 0.0;
        };
        let Some(since) = self.since else {
            return to;
        };
        let u = (now.duration_since(since).as_secs_f32() / EASE.as_secs_f32()).min(1.0);
        let e = 1.0 - (1.0 - u).powi(3);
        self.from + (to - self.from) * e
    }

    fn height(&self) -> f32 {
        if self.wavy {
            (2.0 * AMPLITUDE + STROKE).ceil() + 2.0
        } else {
            THICK
        }
    }

    /// The filled parts at `t` seconds, as fractions of the length (start,
    /// end): one when determinate, up to two sweeping across otherwise.
    fn active(&self, t: f32, now: Instant) -> Vec<(f32, f32)> {
        match self.value {
            Some(_) => vec![(0.0, self.shown(now))],
            None => indeterminate(t),
        }
    }
}

/// Material's indeterminate linear motion, simplified: two segments chase
/// across each cycle, each head leading its tail, eased in and out.
fn indeterminate(t: f32) -> Vec<(f32, f32)> {
    let u = (t / CYCLE).fract();
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        if x < 0.5 {
            4.0 * x * x * x
        } else {
            1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
        }
    };
    let seg = |head_at: f32, head_for: f32, tail_at: f32, tail_for: f32| {
        (
            ease((u - tail_at) / tail_for),
            ease((u - head_at) / head_for),
        )
    };
    [seg(0.0, 0.55, 0.15, 0.6), seg(0.5, 0.45, 0.62, 0.38)]
        .into_iter()
        .filter(|(a, b)| b - a > 0.002)
        .collect()
}

/// `[0, 1]` without the filled parts and a gap around each (as fractions,
/// `gap` of the length).
fn track(active: &[(f32, f32)], gap: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut at = 0.0f32;
    let mut parts = active.to_vec();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (a, b) in parts {
        // A part at the very start needs no gap before it.
        let start = if a <= 0.0 { 0.0 } else { a - gap };
        if start > at {
            out.push((at, start));
        }
        at = at.max(b + gap);
    }
    if at < 1.0 {
        out.push((at, 1.0));
    }
    out
}

impl Widget for ProgressBar {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 1.0,
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(self.height()),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (self.width, self.height())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let now = Instant::now();
        let t = now.duration_since(self.epoch).as_secs_f32();
        let thick = if self.wavy { STROKE } else { THICK };
        let cy = b.y + b.h / 2.0;
        let fill = theme::CHECKED.get();
        let rest = theme::FILL_STRONG.get();
        // Whole device pixels for the bar's ends and centre line.
        let x0 = (b.x * s).round() / s;
        let len = ((b.x + b.w) * s).round() / s - x0;
        if len <= thick {
            return;
        }
        let active = self.active(t, now);
        let line = |cx: &mut DrawCx, a: f32, z: f32, c: Color| {
            let (l, r) = (x0 + a * len, x0 + z * len);
            if r - l < 0.5 {
                return;
            }
            let w = (r - l).max(thick);
            let y = ((cy - thick / 2.0) * s).round() / s;
            cx.scene
                .quad(Quad::fill(Rect::new(l, y, w, thick), c).rounded(thick / 2.0));
        };
        for (a, z) in track(&active, GAP / len) {
            line(cx, a, z, rest);
        }
        for &(a, z) in &active {
            if self.wavy {
                wave(cx, x0 + a * len, x0 + z * len, cy, t, fill);
            } else {
                line(cx, a, z, fill);
            }
        }
        // The wavy bar's stop dot at the end, while determinate and short
        // of it; the flat bar has none (D-414).
        if self.wavy
            && self.value.is_some()
            && active.first().is_some_and(|p| p.1 < 1.0 - GAP / len)
        {
            let d = thick;
            let r = Rect::new(x0 + len - d, cy - d / 2.0, d, d);
            cx.scene.quad(Quad::fill(r, fill).rounded(d / 2.0));
        }
        let moving = self.value.is_none()
            || self
                .since
                .is_some_and(|since| now.duration_since(since) < EASE)
            || (self.wavy && self.value.is_some_and(|v| v > 0.0 && v < 1.0));
        if moving {
            cx.set_needs_display_in_at(b, now + FRAME);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ProgressIndicator);
        if let Some(v) = self.value {
            cx.node.set_min_numeric_value(0.0);
            cx.node.set_max_numeric_value(1.0);
            cx.node.set_numeric_value(v as f64);
        }
    }

    crate::impl_as_any!();
}

/// A wave from `l` to `r` about `cy`, travelling right: round quads every
/// 0.4 px, its height easing in over half a wavelength at each end.
fn wave(cx: &mut DrawCx, l: f32, r: f32, cy: f32, t: f32, c: Color) {
    let w = r - l;
    if w < 0.5 {
        return;
    }
    let taper = WAVELENGTH / 2.0;
    let n = (w / 0.4).ceil() as usize;
    let phase = t * SPEED;
    for k in 0..=n {
        let x = l + w * k as f32 / n as f32;
        let edge = ((x - l).min(r - x) / taper).clamp(0.0, 1.0);
        let amp = AMPLITUDE * (edge * std::f32::consts::FRAC_PI_2).sin();
        let y = cy + amp * ((x - phase) / WAVELENGTH * std::f32::consts::TAU).sin();
        let d = Rect::new(x - STROKE / 2.0, y - STROKE / 2.0, STROKE, STROKE);
        cx.scene.quad(Quad::fill(d, c).rounded(STROKE / 2.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The track is what the filled parts leave, a gap from each; a part
    /// at the start needs no gap before it.
    #[test]
    fn the_track_leaves_room_around_the_filled_parts() {
        assert_eq!(track(&[(0.0, 0.5)], 0.1), vec![(0.6, 1.0)]);
        assert_eq!(
            track(&[(0.25, 0.375), (0.625, 0.75)], 0.125),
            vec![(0.0, 0.125), (0.875, 1.0)],
            "parts closer than two gaps leave no track between them"
        );
        assert_eq!(track(&[(0.0, 1.0)], 0.1), vec![], "full: no track");
    }

    /// Indeterminate segments stay within the bar, heads ahead of tails,
    /// and move smoothly (no jumps from one millisecond to the next).
    #[test]
    fn indeterminate_segments_stay_in_the_bar_and_move_smoothly() {
        let mut last = indeterminate(0.0);
        for i in 1..4000 {
            let t = i as f32 * 0.001;
            let now = indeterminate(t);
            for &(a, b) in &now {
                assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) && a <= b);
            }
            if now.len() == last.len() {
                for (p, q) in now.iter().zip(&last) {
                    assert!(
                        (p.0 - q.0).abs() < 0.02 && (p.1 - q.1).abs() < 0.02,
                        "at {t}"
                    );
                }
            }
            last = now;
        }
    }

    /// A new value eases in: not there at once, there after the ease.
    #[test]
    fn a_new_value_eases_in() {
        let mut bar = ProgressBar::determinate(0.2);
        bar.set_value(Some(0.8));
        let start = bar.since.unwrap();
        let mid = bar.shown(start + EASE / 4);
        assert!(mid > 0.2 && mid < 0.8, "on its way: {mid}");
        assert_eq!(bar.shown(start + EASE * 2), 0.8);
    }
}
