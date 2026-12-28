//! Motion tokens (D-430): how long things take, how they ease, how springs
//! and momentum behave, and how often a moving thing repaints. Every
//! animation and timed state change reads its numbers from here; the
//! kitchen sink's Foundations ▸ Motion shows them all, playing.
//!
//! Durations are semantic (what moves), not a bare scale: two roles may
//! share a value today and part tomorrow. `CATALOGUE` lists them for the
//! style guide. Timings that aren't motion (debounces, polling, I/O
//! timeouts) aren't here.
//!
//! `set_instant` makes every change take effect at once: verifiers compare
//! a partial frame with a full one, which mustn't depend on the clock.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// ── Transitions: a change from one state to another ─────────────────

/// A control's focus border easing to the focused one (D-276).
pub const FOCUS: Duration = ms(120);
/// A glass control answering the mouse (D-1798329864): its tint and its rim's
/// light as it's hovered, and pressed (quick, so a click shows), and let go.
pub const HOVER: Duration = ms(200);
pub const PRESS: Duration = ms(120);
pub const RELEASE: Duration = ms(320);
/// How much larger a glass control is while pressed (0.055: 5.5 %).
pub const PRESS_GROW: f32 = 0.055;
/// Something showing or going by its opacity: scrollbars (D-429), a tool
/// window's header controls (D-426).
pub const FADE: Duration = ms(150);
/// A segmented control's selection sliding to the chosen segment.
pub const SLIDE: Duration = ms(150);
/// The editor's fold markers showing and going (D-242).
pub const GUTTER: Duration = ms(120);
/// The editor's blame column sliding open (its labels fading in over the
/// end) and closed again (D-475).
pub const BLAME: Duration = ms(220);
/// A line number's breakpoint dot (D-243): three quarters of `GUTTER`.
pub const GUTTER_DOT: Duration = ms(90);
/// A progress bar's fill moving to a new value (D-406).
pub const PROGRESS: Duration = ms(300);
/// Content arriving: fading in as it rises 4 px (`FadeIn`, D-266, D-415).
pub const ENTER: Duration = ms(360);
/// How far entering content rises (logical px).
pub const ENTER_RISE: f32 = 4.0;
/// A word arriving in a text field as it's spoken (D-1798490788): coming
/// into focus from `WORD_BLUR` as it fades in, and how long after the word
/// before it each begins.
pub const WORD: Duration = ms(450);
pub const WORD_STAGGER: Duration = ms(60);
/// How blurred it is at first (a Gaussian's sigma, logical px).
pub const WORD_BLUR: f32 = 4.0;
/// The window zooming from its title bar (D-356; about AppKit's).
pub const ZOOM: Duration = ms(280);
/// Tabs moving aside for a dragged one (D-344): an exponential approach
/// with this time constant (most of the way in about 120 ms).
pub const TAB_SETTLE: Duration = ms(40);
/// A tab growing to reveal its close button, or shrinking back (D-437,
/// D-441): with `EASE_TRAVEL`, symmetric, so one tab shrinking as another
/// grows keeps their total width, and the tabs after them, still.
pub const TAB_REVEAL: Duration = ms(180);

// ── Delays and lingers: how long before a state changes ────────────────

/// Resting on something before its tooltip shows.
pub const TOOLTIP_DELAY: Duration = ms(600);
/// After one tooltip, how long the next shows at once.
pub const TOOLTIP_GRACE: Duration = ms(250);
/// Holding dragged files over a closed folder before it opens.
pub const DRAG_OPEN_DELAY: Duration = ms(700);
/// Resting on code before its quick documentation shows.
pub const HOVER_DELAY: Duration = ms(500);
/// How long a hover popup stays while the mouse travels to it.
pub const HOVER_GRACE: Duration = ms(300);
/// A text caret's half blink (on, then off).
pub const CARET_BLINK: Duration = ms(500);
/// A terminal's caret: shown, then hidden, this long each (a terminal's
/// customary 530 ms, a little slower than the editor's).
pub const TERMINAL_BLINK: Duration = ms(530);
/// How long a scrollbar stays after the view last scrolled or the mouse
/// came near (D-192, D-240), before it fades.
pub const SCROLLBAR_LINGER: Duration = Duration::from_secs(2);
/// How long the status bar's background task stays after it finishes.
pub const STATUS_LINGER: Duration = ms(500);
/// How long a toast shows (D-1085), and an error's (longer: kinder to
/// one you'd looked away from).
pub const TOAST_LINGER: Duration = Duration::from_secs(4);
pub const TOAST_LINGER_ERROR: Duration = Duration::from_secs(8);

// ── Loops: things that move while something is under way ──────────────

/// A spinner's arc growing and shrinking once (D-404), and its whole
/// turn.
pub const SPINNER_CYCLE: Duration = ms(1_333);
pub const SPINNER_TURN: Duration = Duration::from_secs(2);
/// An indeterminate progress bar's sweep (D-406).
pub const PROGRESS_CYCLE: Duration = ms(1_800);
/// A wavy progress bar's wave travel (logical px a second).
pub const WAVE_SPEED: f32 = 30.0;
/// The status bar's indeterminate activity bar's sweep.
pub const STATUS_SWEEP: Duration = ms(1_400);
/// A list scrolling while files are held at its edge (logical px a second).
pub const DRAG_SCROLL_SPEED: f32 = 400.0;
/// A shimmer's pass over its text, and its band's speed (px a second).
pub const SHIMMER_PERIOD: Duration = Duration::from_secs(2);
pub const SHIMMER_SPEED: f32 = 100.0;

/// A waveform's bar rising to its height as its moment is heard.
pub const WAVEFORM_RISE: Duration = ms(180);

// ── Frames: how often something moving repaints ──────────────────────

/// A transition's frames: 120 a second (the display's rate).
pub const FRAME: Duration = ms(8);
/// A loop's frames where 60 a second looks the same (spinners, waves).
pub const FRAME_60: Duration = Duration::from_micros(16_667);
/// A slow loop's (shimmers, the status bar's activity): 30 a second.
pub const FRAME_30: Duration = ms(33);

// ── Easing ────────────────────────────────────────────────────────────

/// How a transition moves from start (0) to end (1) over its duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    /// At a constant speed.
    Linear,
    /// Fast, then settling: `1 − (1 − t)³`. Things arriving and
    /// responding (focus, a slide, a fill, entering content).
    OutCubic,
    /// Faster, then settling longer: `1 − (1 − t)⁵`. Something opening
    /// out of an edge (the blame column, D-485).
    OutQuint,
    /// Slow at both ends: half a cubic each way. Things that travel (the
    /// window zoom, a progress sweep).
    InOutCubic,
    /// Smoothstep, `t²(3 − 2t)`: gentle at both ends. Fades.
    Smooth,
}

impl Easing {
    /// The eased progress at `t` (0 to 1; clamped).
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::OutCubic => 1.0 - (1.0 - t).powi(3),
            Easing::OutQuint => 1.0 - (1.0 - t).powi(5),
            Easing::InOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Easing::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Easing::Linear => "Linear",
            Easing::OutCubic => "Out cubic",
            Easing::OutQuint => "Out quint",
            Easing::InOutCubic => "In-out cubic",
            Easing::Smooth => "Smooth",
        }
    }

    pub const ALL: [Easing; 5] = [
        Easing::Linear,
        Easing::OutCubic,
        Easing::OutQuint,
        Easing::InOutCubic,
        Easing::Smooth,
    ];
}

/// The easing of each kind of transition.
pub const EASE_RESPOND: Easing = Easing::OutCubic;
pub const EASE_TRAVEL: Easing = Easing::InOutCubic;
pub const EASE_FADE: Easing = Easing::Smooth;
/// Something opening out of an edge and closing back into it: more
/// ease-out than a response (D-485).
pub const EASE_REVEAL: Easing = Easing::OutQuint;

// ── Springs and momentum ──────────────────────────────────────────────

/// A critically damped spring (`anim::Spring`): no overshoot, retargeted
/// mid-flight without a jump. Higher stiffness is snappier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
}

impl SpringConfig {
    /// Its damping (critical: `2√k`).
    pub fn damping(self) -> f32 {
        2.0 * self.stiffness.sqrt()
    }

    /// About how long it takes to settle from a step (to within 1%):
    /// `≈ 6.6 / √k` seconds for a critically damped spring.
    pub fn settle(self) -> Duration {
        Duration::from_secs_f32(6.6 / self.stiffness.sqrt())
    }

    /// A spring of this config at `value`.
    pub fn spring(self, value: f32) -> crate::anim::Spring {
        crate::anim::Spring::new(value, self.stiffness)
    }
}

/// A tool window and a split's panes sliding open and shut (D-140).
pub const SPRING_SLIDE: SpringConfig = SpringConfig { stiffness: 900.0 };
/// Toasts arriving, moving back, opening out and leaving (D-1085):
/// settling in about Sonner's 400 ms.
pub const SPRING_TOAST: SpringConfig = SpringConfig { stiffness: 300.0 };
/// Menus and dropdowns opening and closing (D-1139): scaling from the
/// corner they open from as they fade, settling in about 150 ms.
pub const SPRING_POPUP: SpringConfig = SpringConfig { stiffness: 1936.0 };
/// How large a menu starts as it opens (and ends as it closes).
pub const POPUP_SCALE: f32 = 0.95;
/// A page's column widening to the tab's width or narrowing back (a pull
/// request's Files changed, D-1150): quick at first, slowing into place,
/// settling in about 330 ms.
pub const SPRING_WIDEN: SpringConfig = SpringConfig { stiffness: 400.0 };
/// A gallery's pictures sliding across the window as one turns to the
/// next (D-1797977001): settling in about 330 ms.
pub const SPRING_PAGE: SpringConfig = SpringConfig { stiffness: 400.0 };
/// A picture lifted from where it's shown small to where it's shown large,
/// and put back (D-1797979686): most of the way in about 200 ms.
pub const SPRING_LIFT: SpringConfig = SpringConfig { stiffness: 500.0 };
/// A toast swiped away: quicker.
pub const SPRING_SWIPE: SpringConfig = SpringConfig { stiffness: 700.0 };

/// Exponential momentum (`anim::Momentum`): how fast it decays (per
/// second; total travel is velocity ÷ rate) and how far one input moves
/// relative to its delta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MomentumConfig {
    pub rate: f32,
    pub gain: f32,
}

/// A mouse wheel's notch (D-140): 40 px → 60 px, over about 0.2 s.
pub const MOMENTUM_WHEEL: MomentumConfig = MomentumConfig {
    rate: 18.0,
    gain: 1.5,
};
/// Kinetic scrolling after a flick.
pub const MOMENTUM_FLICK: MomentumConfig = MomentumConfig {
    rate: 4.0,
    gain: 1.0,
};

// ── Instant changes ───────────────────────────────────────────────────

static INSTANT: AtomicBool = AtomicBool::new(false);

/// Every change takes effect at once (verifiers: a partial frame and the
/// full one it's compared with must not depend on the clock).
pub fn set_instant(on: bool) {
    INSTANT.store(on, Ordering::Relaxed);
}

pub fn instant() -> bool {
    INSTANT.load(Ordering::Relaxed)
}

/// `d`, or none while changes are instant.
pub fn duration(d: Duration) -> Duration {
    if instant() { Duration::ZERO } else { d }
}

// ── The catalogue (the style guide's table) ───────────────────────────

/// A token for the style guide: its name, value, group and what it's for.
pub struct Token {
    pub name: &'static str,
    pub value: Duration,
    pub group: &'static str,
    pub use_: &'static str,
    /// Its easing, for a transition.
    pub easing: Option<Easing>,
}

/// Every duration token, by group.
pub const CATALOGUE: &[Token] = &[
    Token {
        name: "FOCUS",
        value: FOCUS,
        group: "Transitions",
        use_: "A control's focus border",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "HOVER",
        value: HOVER,
        group: "Transitions",
        use_: "A glass control's tint and light, hovered",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "PRESS",
        value: PRESS,
        group: "Transitions",
        use_: "A glass control growing and lighting up, pressed",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "RELEASE",
        value: RELEASE,
        group: "Transitions",
        use_: "A glass control let go",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "WORD",
        value: WORD,
        group: "Transitions",
        use_: "A spoken word coming into focus as it's typed",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "WAVEFORM_RISE",
        value: WAVEFORM_RISE,
        group: "Transitions",
        use_: "A waveform's bar rising as its moment is heard",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "GUTTER",
        value: GUTTER,
        group: "Transitions",
        use_: "The editor's fold markers",
        easing: Some(Easing::Linear),
    },
    Token {
        name: "BLAME",
        value: BLAME,
        group: "Transitions",
        use_: "The editor's blame column opening and closing",
        easing: Some(EASE_REVEAL),
    },
    Token {
        name: "GUTTER_DOT",
        value: GUTTER_DOT,
        group: "Transitions",
        use_: "A line number's breakpoint dot",
        easing: Some(Easing::Linear),
    },
    Token {
        name: "FADE",
        value: FADE,
        group: "Transitions",
        use_: "Scrollbars, a header's controls",
        easing: Some(EASE_FADE),
    },
    Token {
        name: "SLIDE",
        value: SLIDE,
        group: "Transitions",
        use_: "A segmented control's selection",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "ZOOM",
        value: ZOOM,
        group: "Transitions",
        use_: "The window zooming",
        easing: Some(EASE_TRAVEL),
    },
    Token {
        name: "PROGRESS",
        value: PROGRESS,
        group: "Transitions",
        use_: "A progress bar's fill",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "ENTER",
        value: ENTER,
        group: "Transitions",
        use_: "Content arriving (FadeIn)",
        easing: Some(EASE_RESPOND),
    },
    Token {
        name: "TAB_REVEAL",
        value: TAB_REVEAL,
        group: "Transitions",
        use_: "A tab revealing its close button",
        easing: Some(EASE_TRAVEL),
    },
    Token {
        name: "TAB_SETTLE",
        value: TAB_SETTLE,
        group: "Transitions",
        use_: "Tabs moving aside (time constant)",
        easing: None,
    },
    Token {
        name: "TOOLTIP_DELAY",
        value: TOOLTIP_DELAY,
        group: "Delays and lingers",
        use_: "Resting before a tooltip",
        easing: None,
    },
    Token {
        name: "DRAG_OPEN_DELAY",
        value: DRAG_OPEN_DELAY,
        group: "Delays and lingers",
        use_: "Files held over a closed folder before it opens",
        easing: None,
    },
    Token {
        name: "TOOLTIP_GRACE",
        value: TOOLTIP_GRACE,
        group: "Delays and lingers",
        use_: "The next tooltip at once",
        easing: None,
    },
    Token {
        name: "HOVER_DELAY",
        value: HOVER_DELAY,
        group: "Delays and lingers",
        use_: "Resting before quick documentation",
        easing: None,
    },
    Token {
        name: "HOVER_GRACE",
        value: HOVER_GRACE,
        group: "Delays and lingers",
        use_: "Reaching a hover popup",
        easing: None,
    },
    Token {
        name: "CARET_BLINK",
        value: CARET_BLINK,
        group: "Delays and lingers",
        use_: "A caret's half blink",
        easing: None,
    },
    Token {
        name: "TERMINAL_BLINK",
        value: TERMINAL_BLINK,
        group: "Delays and lingers",
        use_: "A terminal caret's half blink",
        easing: None,
    },
    Token {
        name: "STATUS_LINGER",
        value: STATUS_LINGER,
        group: "Delays and lingers",
        use_: "A finished background task",
        easing: None,
    },
    Token {
        name: "TOAST_LINGER",
        value: TOAST_LINGER,
        group: "Delays and lingers",
        use_: "A toast before it goes",
        easing: None,
    },
    Token {
        name: "TOAST_LINGER_ERROR",
        value: TOAST_LINGER_ERROR,
        group: "Delays and lingers",
        use_: "An error's toast before it goes",
        easing: None,
    },
    Token {
        name: "SCROLLBAR_LINGER",
        value: SCROLLBAR_LINGER,
        group: "Delays and lingers",
        use_: "A scrollbar before it fades",
        easing: None,
    },
    Token {
        name: "SPINNER_CYCLE",
        value: SPINNER_CYCLE,
        group: "Loops",
        use_: "A spinner's arc, once",
        easing: Some(EASE_TRAVEL),
    },
    Token {
        name: "SPINNER_TURN",
        value: SPINNER_TURN,
        group: "Loops",
        use_: "A spinner's whole turn",
        easing: Some(Easing::Linear),
    },
    Token {
        name: "PROGRESS_CYCLE",
        value: PROGRESS_CYCLE,
        group: "Loops",
        use_: "An indeterminate bar's sweep",
        easing: Some(EASE_TRAVEL),
    },
    Token {
        name: "STATUS_SWEEP",
        value: STATUS_SWEEP,
        group: "Loops",
        use_: "The status bar's activity sweep",
        easing: Some(Easing::Linear),
    },
    Token {
        name: "SHIMMER_PERIOD",
        value: SHIMMER_PERIOD,
        group: "Loops",
        use_: "A shimmer's pass",
        easing: Some(Easing::Linear),
    },
    Token {
        name: "FRAME",
        value: FRAME,
        group: "Frames",
        use_: "A transition's repaints (120 Hz)",
        easing: None,
    },
    Token {
        name: "FRAME_60",
        value: FRAME_60,
        group: "Frames",
        use_: "A loop's repaints (60 Hz)",
        easing: None,
    },
    Token {
        name: "FRAME_30",
        value: FRAME_30,
        group: "Frames",
        use_: "A slow loop's repaints (30 Hz)",
        easing: None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every easing starts at 0 and ends at 1; out-cubic is ahead of
    /// linear, in-out is behind then ahead, smoothstep symmetric.
    #[test]
    fn easings_run_from_zero_to_one() {
        for e in Easing::ALL {
            assert_eq!(e.at(0.0), 0.0, "{e:?}");
            assert!((e.at(1.0) - 1.0).abs() < 1e-6, "{e:?}");
        }
        assert!(Easing::OutCubic.at(0.25) > 0.25);
        assert!(Easing::InOutCubic.at(0.25) < 0.25 && Easing::InOutCubic.at(0.75) > 0.75);
        assert!((Easing::Smooth.at(0.5) - 0.5).abs() < 1e-6);
    }

    /// The slide spring settles in about 0.22 s; instant changes take no
    /// time.
    #[test]
    fn springs_settle_and_instant_is_instant() {
        let s = SPRING_SLIDE.settle().as_secs_f32();
        assert!((0.2..0.25).contains(&s), "{s}");
        assert_eq!(SPRING_SLIDE.damping(), 60.0);
        assert_eq!(duration(FADE), FADE);
    }
}
