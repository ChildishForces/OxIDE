//! A container whose content fades in as it rises into place (D-266),
//! OpenIDEA's `entryIn`: opacity 0 → 1 and 4 px below → in place over
//! 360 ms, eased out (D-415; 180 ms before). It's drawn as one image while it fades
//! ([`Widget::composite`]), so its parts fade together; once in place it
//! draws straight into the frame again.
//!
//! It redraws itself by its id (not a rect), so a fade that's scrolled
//! mid-way still finishes where the row is.

use std::time::{Duration, Instant};

use taffy::Style;

use crate::kit::{AccessCx, Composite, DrawCx, Widget};

/// How long it takes, and how far below it starts (logical px).
pub const DURATION: Duration = crate::theme::motion::ENTER;
pub const RISE: f32 = crate::theme::motion::ENTER_RISE;
/// Between frames while it fades.
const FRAME: Duration = crate::theme::motion::FRAME;

pub struct FadeIn {
    style: Style,
    started: Option<Instant>,
    /// Held at this progress (verifiers and tests: a frame that doesn't
    /// depend on the clock).
    held: Option<f32>,
}

impl FadeIn {
    /// A container laid out with `style`, fading in from when it's first
    /// drawn.
    pub fn new(style: Style) -> Self {
        Self {
            style,
            started: None,
            held: None,
        }
    }

    /// Hold it at `progress` (0 to 1, eased) instead of the clock, through
    /// `tree.get_mut` (repaints it).
    pub fn hold(&mut self, progress: f32) {
        self.held = Some(progress.clamp(0.0, 1.0));
    }

    /// How far along it is (0 to 1, eased out), `t` seconds in.
    pub fn progress(t: f32) -> f32 {
        crate::theme::motion::EASE_RESPOND.at(t / DURATION.as_secs_f32())
    }

    fn eased(&self) -> f32 {
        if let Some(h) = self.held {
            return h;
        }
        self.started
            .map_or(0.0, |s| Self::progress(s.elapsed().as_secs_f32()))
    }
}

impl Widget for FadeIn {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn overdraw(&self) -> f32 {
        RISE
    }

    fn composite(&self) -> Option<Composite> {
        let e = self.eased();
        (e < 1.0).then_some(Composite {
            opacity: e,
            offset: (0.0, RISE * (1.0 - e)),
        })
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if self.held.is_some() {
            return;
        }
        let now = Instant::now();
        let started = *self.started.get_or_insert(now);
        if now.duration_since(started) < DURATION {
            cx.set_needs_display_at(now + FRAME);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::GenericContainer);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_eases_out_over_its_duration() {
        assert_eq!(FadeIn::progress(0.0), 0.0);
        assert_eq!(FadeIn::progress(DURATION.as_secs_f32()), 1.0);
        assert_eq!(FadeIn::progress(10.0), 1.0);
        // Eased out: most of the way there by halfway.
        assert!(FadeIn::progress(DURATION.as_secs_f32() / 2.0) > 0.85);
    }
}
