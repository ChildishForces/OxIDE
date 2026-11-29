//! A container that fades its content in and out (D-426), as a tool
//! window's header controls do when it's hovered: `set_shown` eases its
//! opacity toward 1 or 0 over [`DURATION`] from wherever it is (a fade
//! reversed midway turns back). It's drawn as one image while it fades
//! ([`Widget::composite`]), so its parts fade together; fully shown it
//! draws straight into the frame.
//!
//! Faded out it still takes its room: its owner hides it once
//! `is_faded_out` (`tree.set_hidden`) if the room should go too.

use std::time::{Duration, Instant};

use taffy::Style;

use crate::kit::{AccessCx, Composite, DrawCx, Widget};

/// How long a whole fade takes (`motion::FADE`).
pub const DURATION: Duration = crate::theme::motion::FADE;
/// Between frames while it fades.
const FRAME: Duration = crate::theme::motion::FRAME;

pub struct Fade {
    style: Style,
    /// Fading from this opacity to `to`, since then.
    from: f32,
    to: f32,
    since: Option<Instant>,
    /// Held at this opacity (tests and verifiers).
    held: Option<f32>,
    label: Option<String>,
    drops: bool,
}

impl Fade {
    /// Laid out with `style`, shown.
    pub fn new(style: Style) -> Self {
        Self {
            style,
            from: 1.0,
            to: 1.0,
            since: None,
            held: None,
            label: None,
            drops: false,
        }
    }

    /// Start hidden (opacity 0): the first `set_shown(true)` fades it in.
    pub fn hidden(mut self) -> Self {
        self.from = 0.0;
        self.to = 0.0;
        self
    }

    /// Its name to accessibility.
    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Drop its lowest-weight children when they don't fit (D-422).
    pub fn drops_by_weight(mut self) -> Self {
        self.drops = true;
        self
    }

    /// Fade in (`true`) or out, from the opacity it has now (through
    /// `tree.get_mut`, which repaints it).
    pub fn set_shown(&mut self, shown: bool) {
        let to = if shown { 1.0 } else { 0.0 };
        if to == self.to {
            return;
        }
        self.from = self.opacity_at(Instant::now());
        self.to = to;
        self.since = Some(Instant::now());
    }

    /// Hold it at `opacity` instead of the clock (tests, verifiers).
    pub fn hold(&mut self, opacity: f32) {
        self.held = Some(opacity.clamp(0.0, 1.0));
    }

    /// Fading toward shown.
    pub fn is_shown(&self) -> bool {
        self.to == 1.0
    }

    /// Faded all the way out (hide it now, if its room should go).
    pub fn is_faded_out(&self) -> bool {
        self.to == 0.0 && self.opacity_at(Instant::now()) == 0.0
    }

    /// Its opacity at `now`: eased (in and out) from `from` to `to`, over
    /// the share of `DURATION` the distance takes.
    pub fn opacity_at(&self, now: Instant) -> f32 {
        if let Some(h) = self.held {
            return h;
        }
        let Some(since) = self.since else {
            return self.to;
        };
        // Honours `motion::instant()` (D-430).
        let span =
            crate::theme::motion::duration(DURATION).as_secs_f32() * (self.to - self.from).abs();
        if span <= 0.0 {
            return self.to;
        }
        let u = (now.duration_since(since).as_secs_f32() / span).min(1.0);
        let e = crate::theme::motion::EASE_FADE.at(u);
        self.from + (self.to - self.from) * e
    }
}

impl Widget for Fade {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn drops_by_weight(&self) -> bool {
        self.drops
    }

    fn composite(&self) -> Option<Composite> {
        let o = self.opacity_at(Instant::now());
        (o < 1.0).then_some(Composite {
            opacity: o,
            offset: (0.0, 0.0),
        })
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if self.held.is_some() {
            return;
        }
        let now = Instant::now();
        if self.opacity_at(now) != self.to {
            cx.set_needs_display_at(now + FRAME);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        if let Some(l) = &self.label {
            cx.node.set_label(l.as_str());
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It eases to shown or hidden over its duration, and turns back from
    /// where it is (a shorter fade for a shorter way).
    #[test]
    fn it_fades_both_ways_and_turns_back_midway() {
        let mut f = Fade::new(Style::default()).hidden();
        assert_eq!(f.opacity_at(Instant::now()), 0.0);
        assert!(f.is_faded_out());
        f.set_shown(true);
        let t0 = f.since.unwrap();
        let mid = f.opacity_at(t0 + DURATION / 2);
        assert!((mid - 0.5).abs() < 0.01, "halfway: {mid}");
        assert_eq!(f.opacity_at(t0 + DURATION), 1.0);
        // Turned back at halfway (as `set_shown(false)` does then): from
        // 0.5, over half the time.
        let t1 = t0 + DURATION / 2;
        (f.from, f.to, f.since) = (0.5, 0.0, Some(t1));
        assert_eq!(f.opacity_at(t1 + DURATION / 2), 0.0);
        assert!(f.opacity_at(t1 + DURATION / 4) > 0.0);
    }
}
