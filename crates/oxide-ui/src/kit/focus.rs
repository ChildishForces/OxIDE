//! How a focusable control shows focus (D-276), the rule for all of them:
//! a 1 px grey border at rest, a 2 px blue one (`#3771e1`) while focused,
//! with a short eased change between the two. The border is drawn inside
//! the control's bounds, so focusing moves nothing and needs no overdraw.
//!
//! A control keeps a [`FocusBorder`] and draws it with
//! [`FocusBorder::draw`]: it follows the control's focus (or what its owner
//! sets, for a frame around a field, [`FocusBorder::set`]), and repaints
//! the control on timed redraws while it changes, so idle stays idle.

use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect};

use crate::kit::DrawCx;
use crate::theme;

/// How long the change takes (`motion::FOCUS`).
pub const DURATION: Duration = theme::motion::FOCUS;
/// Between frames while it changes.
const FRAME: Duration = theme::motion::FRAME;
/// The border's widths at rest and focused.
pub const WIDTH: f32 = 1.0;
pub const FOCUSED_WIDTH: f32 = 2.0;

/// Changes take effect at once (verifiers: a partial frame and the full
/// one it's compared with must not depend on the clock). Every animation's
/// switch: `theme::motion::set_instant` (D-430).
pub fn set_instant(on: bool) {
    theme::motion::set_instant(on);
}

pub fn instant() -> bool {
    theme::motion::instant()
}

/// A control's focus border and its change in progress.
#[derive(Clone, Debug, Default)]
pub struct FocusBorder {
    focused: bool,
    /// The progress (0 at rest, 1 focused) when the change began, and when.
    from: f32,
    since: Option<Instant>,
    /// Set by the owner instead of following the control's own focus.
    owned: bool,
}

impl FocusBorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shown as focused or not, by the owner (a frame around a field that
    /// has the focus). From then on it no longer follows its own control's
    /// focus. Returns whether it changed (repaint the control).
    pub fn set(&mut self, focused: bool) -> bool {
        self.owned = true;
        self.retarget(focused)
    }

    fn retarget(&mut self, focused: bool) -> bool {
        if focused == self.focused {
            return false;
        }
        self.from = self.progress();
        self.since = Some(Instant::now());
        self.focused = focused;
        true
    }

    /// Take up its control's focus, unless its owner sets it. `draw` does;
    /// first where the border goes depends on its progress.
    pub fn follow(&mut self, cx: &DrawCx) {
        if !self.owned {
            self.retarget(cx.is_focused() && cx.is_window_focused());
        }
    }

    /// 0 at rest, 1 focused, eased out in between.
    pub fn progress(&self) -> f32 {
        let target = if self.focused { 1.0 } else { 0.0 };
        let Some(since) = self.since else {
            return target;
        };
        if instant() {
            return target;
        }
        let x = (since.elapsed().as_secs_f32() / DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let e = theme::motion::EASE_RESPOND.at(x);
        self.from + (target - self.from) * e
    }

    /// Still changing.
    pub fn is_animating(&self) -> bool {
        !instant() && self.since.is_some_and(|s| s.elapsed() < DURATION)
    }

    /// The border at `rect` (rounded by `radius`), from `rest` (its colour
    /// at rest) to the focus blue; following the control's focus unless
    /// its owner sets it. Schedules the next frame while it changes.
    pub fn draw(&mut self, cx: &mut DrawCx, rect: Rect, radius: f32, rest: Color) {
        self.draw_by(cx, rect, radius, rest, 1.0);
    }

    /// [`Self::draw`], only `shown` (0 to 1) of the way to focused at most:
    /// a control that hides it for a while (a pressed button).
    pub fn draw_by(&mut self, cx: &mut DrawCx, rect: Rect, radius: f32, rest: Color, shown: f32) {
        self.follow(cx);
        let p = self.progress() * shown;
        let (w, c) = border_at(p, rest);
        cx.scene.quad(
            Quad::fill(rect, Color::TRANSPARENT)
                .rounded(radius)
                .border(w, c),
        );
        if self.is_animating() {
            cx.set_needs_display_in_at(rect, Instant::now() + FRAME);
        }
    }
}

/// The border's width and colour `p` of the way to focused.
pub fn border_at(p: f32, rest: Color) -> (f32, Color) {
    let mix = |a: f32, b: f32| a + (b - a) * p;
    let f = theme::FOCUS_RING.get();
    (
        mix(WIDTH, FOCUSED_WIDTH),
        Color::rgba(
            mix(rest.r, f.r),
            mix(rest.g, f.g),
            mix(rest.b, f.b),
            mix(rest.a, f.a),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At rest grey and 1 px; set focused, it eases to 2 px of blue over
    /// its duration; retargeted mid-way it turns back from where it is.
    #[test]
    fn it_eases_between_rest_and_focus() {
        let mut f = FocusBorder::new();
        assert_eq!(f.progress(), 0.0);
        assert!(!f.is_animating());
        assert!(f.set(true));
        assert!(!f.set(true), "no change");
        assert!(f.is_animating());
        assert!(f.progress() < 0.5, "just begun");
        // Time passes by moving the change's start back, not by sleeping: a
        // loaded machine (CI's) oversleeps past the whole change.
        let ago = |d: Duration| Instant::now().checked_sub(d).unwrap();
        f.since = Some(ago(DURATION / 2));
        let mid = f.progress();
        assert!(mid > 0.5 && mid < 1.0, "eased out: {mid}");
        f.set(false);
        assert!((f.progress() - mid).abs() < 0.1, "turns back from there");
        f.since = Some(ago(DURATION + Duration::from_millis(10)));
        assert_eq!(f.progress(), 0.0);
        assert!(!f.is_animating());
        let (w, c) = border_at(1.0, theme::CONTROL_BORDER.get());
        assert_eq!((w, c), (FOCUSED_WIDTH, theme::FOCUS_RING.get()));
        assert_eq!(border_at(0.0, theme::CONTROL_BORDER.get()).0, WIDTH);
    }
}
