//! The glass look of a button (D-1798329864): its colours, light and
//! growth, eased between at rest, hovered and pressed. `Button` draws with
//! it, and so do widgets that draw a button of their own (the Agents
//! panel's Send, the editor's floating button): follow the mouse with
//! [`GlassLook::follow`], draw [`GlassLook::at`], and return its area from
//! `Widget::backdrop_area`.

use std::time::{Duration, Instant};

use oxide_render::{Color, Glass, Rect};

use crate::theme;

/// How far around it its edge takes colours from, how far what's under it
/// is blurred, and how much of the default's blue covers that.
pub(crate) const REACH: f32 = 20.0;
const BLUR: f32 = 8.0;
const DEFAULT_ALPHA: f32 = 0.9;
/// How far its light goes round when hovered, and further when pressed
/// (radians), how lit up its rim is, at rest and hovered (pressed: fully), and the
/// most it grows across when pressed (logical px).
const HOVER_TURN: f32 = 0.7;
const PRESS_TURN: f32 = 0.5;
const RIM_SHINE: f32 = 0.35;
const MAX_GROW: f32 = 6.0;
/// How far past its bounds it draws, pressed.
pub const GLASS_OVERDRAW: f32 = MAX_GROW / 2.0;
/// Its corners: rounder than a field's 4 px, as its rim makes them look
/// tighter.
pub const GLASS_RADIUS: f32 = 8.0;

/// A state coming on (1) or going (0), eased, turning back from wherever
/// it had got to.
#[derive(Default)]
pub(crate) struct Ease {
    pub(crate) on: bool,
    from: f32,
    pub(crate) since: Option<Instant>,
    over: Duration,
}

impl Ease {
    fn set(&mut self, on: bool, over: Duration) {
        if on != self.on {
            self.from = self.progress();
            self.on = on;
            self.over = over;
            self.since = Some(Instant::now());
        }
    }

    /// How far along its time it is, 1 when it's done.
    fn time(&self) -> f32 {
        let over = theme::motion::duration(self.over).as_secs_f32();
        match self.since {
            Some(since) if over > 0.0 => (since.elapsed().as_secs_f32() / over).min(1.0),
            _ => 1.0,
        }
    }

    pub(crate) fn progress(&self) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        self.from + (to - self.from) * theme::motion::EASE_RESPOND.at(self.time())
    }
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let m = |a: f32, b: f32| a + (b - a) * k;
    Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

/// How hovered and pressed a glass button is.
#[derive(Default)]
pub struct GlassLook {
    hover: Ease,
    pub(crate) press: Ease,
}

impl GlassLook {
    /// Hovered and pressed as they are now (as it's drawn). Returns
    /// whether it's still easing: draw it again next frame.
    pub fn follow(&mut self, hovered: bool, pressed: bool) -> bool {
        use theme::motion::{HOVER, PRESS, RELEASE};
        self.hover.set(hovered, HOVER);
        self.press
            .set(pressed, if pressed { PRESS } else { RELEASE });
        self.hover.time() < 1.0 || self.press.time() < 1.0
    }

    /// The glass at `bounds`, the default button's blue or plain, dimmed
    /// when it isn't enabled.
    pub fn at(&self, bounds: Rect, radius: f32, default: bool, enabled: bool) -> Glass {
        let (h, p) = (self.hover.progress(), self.press.progress());
        let (rest, hover, pressed) = if default && enabled {
            (
                theme::BUTTON_DEFAULT.with_alpha(DEFAULT_ALPHA),
                theme::BUTTON_DEFAULT_HOVER.with_alpha(DEFAULT_ALPHA),
                theme::GLASS_DEFAULT_PRESSED.with_alpha(DEFAULT_ALPHA),
            )
        } else {
            (
                theme::GLASS.get(),
                theme::GLASS_HOVER.get(),
                theme::GLASS_PRESSED.get(),
            )
        };
        self.tinted(
            bounds,
            radius,
            mix(mix(rest, hover, h), pressed, p),
            enabled,
        )
    }

    /// Glass of the theme's colour `rest`, for a part of a control that has
    /// one of its own (a segmented control's choice): lighter hovered, and
    /// lighter still pressed.
    pub fn of(&self, bounds: Rect, radius: f32, rest: Color) -> Glass {
        let k = 0.06 * self.hover.progress() + 0.08 * self.press.progress();
        let tint = mix(rest, Color::rgba(1.0, 1.0, 1.0, rest.a), k);
        self.tinted(bounds, radius, tint, true)
    }

    fn tinted(&self, bounds: Rect, radius: f32, tint: Color, enabled: bool) -> Glass {
        let (h, p) = (self.hover.progress(), self.press.progress());
        Glass {
            bounds,
            corner_radius: radius,
            blur: BLUR,
            reach: REACH,
            tint,
            highlight: theme::GLASS_HIGHLIGHT.get(),
            outline: theme::GLASS_OUTLINE.get(),
            strength: if enabled { 1.0 } else { 0.4 },
            turn: HOVER_TURN * h + PRESS_TURN * p,
            shine: RIM_SHINE * (1.0 - p) + p,
            // A wide one grows by no more across than a usual one.
            grow: theme::motion::PRESS_GROW.min(MAX_GROW / bounds.w.max(1.0)) * p,
        }
    }
}
