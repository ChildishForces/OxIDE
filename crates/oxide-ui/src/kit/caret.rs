//! Blinking carets (ADR 0030): drawn by the widget they're in while the
//! window is busy, and by the platform's compositor once nothing but the
//! caret has been drawn for [`QUIET`].
//!
//! A frame, even one that repaints two pixels, makes the GPU driver hold
//! hundreds of MB (macOS: measured 390 MB), let go only once an app stops
//! drawing. A caret blinking through frames never lets it stop. So a caret
//! at rest is a small layer of the platform's, shown and hidden on the
//! same beat, and no frame is drawn at all.
//!
//! The two never show different things, by construction:
//! - the compositor takes over in a blink's off phase, when neither shows;
//! - while it has the caret nothing in the window changes: the first thing
//!   that does ([`WidgetTree::invalidate`], [`WidgetTree::scroll_rect`])
//!   gives the caret back before the change, so it never has to follow.
//!
//! Taken back while it shows, its layer goes in the same screen update as
//! the frame that draws it ([`View::frame_with_layers`]), or there would be
//! a moment with none.
//!
//! Widgets know nothing of it: they say what blinks ([`DrawCx::caret`]).
//!
//! [`WidgetTree::invalidate`]: super::WidgetTree::invalidate
//! [`WidgetTree::scroll_rect`]: super::WidgetTree::scroll_rect
//! [`DrawCx::caret`]: super::DrawCx::caret
//! [`View::frame_with_layers`]: crate::host::View::frame_with_layers

use std::time::{Duration, Instant};

use oxide_render::{Color, Rect, SceneMark};

/// How long nothing but the caret must have been drawn before the
/// compositor takes it: past a pause between words, so typing doesn't
/// pass it back and forth.
pub(crate) const QUIET: Duration = Duration::from_secs(2);

/// Since when a caret blinks, and how long each phase lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blink {
    /// The start of its first phase, in which it shows.
    pub epoch: Instant,
    pub period: Duration,
}

impl Blink {
    pub fn new(epoch: Instant, period: Duration) -> Self {
        Self { epoch, period }
    }

    fn phase(&self, now: Instant) -> u32 {
        let e = now.saturating_duration_since(self.epoch);
        (e.as_millis() / self.period.as_millis().max(1)) as u32
    }

    /// Whether the caret shows at `now`.
    pub fn on(&self, now: Instant) -> bool {
        self.phase(now).is_multiple_of(2)
    }

    /// When that next changes.
    pub fn next(&self, now: Instant) -> Instant {
        self.epoch + self.period * (self.phase(now) + 1)
    }
}

/// Whether the compositor can show carets: on this platform, in a window
/// that's seen (a headless snapshot has only what we draw).
pub(crate) fn supported() -> bool {
    !crate::host::headless() && crate::platform::native_caret_supported()
}

/// `r` on whole device pixels, at least one each way: the compositor's
/// layer and the quad must cover the same ones.
pub(crate) fn snap(r: Rect, scale: f32) -> Rect {
    let s = scale.max(0.1);
    let px = |v: f32| (v * s).round() / s;
    let len = |v: f32| (v * s).round().max(1.0) / s;
    Rect::new(px(r.x), px(r.y), len(r.w), len(r.h))
}

/// A blinking caret as a widget last drew it.
pub(crate) struct Caret {
    /// All of it (window px): what its next phase repaints.
    pub rect: Rect,
    /// The part inside every clip.
    pub shown: Rect,
    pub color: Color,
    pub blink: Blink,
    /// When it next shows or hides.
    pub next: Instant,
    pub on: bool,
    /// Where in the scene it was drawn. `None`: it can't be a layer (in a
    /// popup's own window, or a group being faded).
    pub mark: Option<SceneMark>,
    /// Drawn in the frame being painted.
    pub fresh: bool,
}

/// The carets the compositor shows.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeCaret {
    /// Window px, on whole device pixels.
    pub carets: Vec<(Rect, Color)>,
    pub blink: Blink,
    pub on: bool,
}

/// The tree's carets and who shows them.
#[derive(Default)]
pub(crate) struct Carets {
    /// The compositor may show them: a window that's seen, where the
    /// platform can.
    pub allowed: bool,
    pub drawn: Vec<Caret>,
    pub native: Option<NativeCaret>,
    /// What the platform was last told.
    pub applied: Option<NativeCaret>,
    /// The compositor's caret goes with the next frame, which has ours.
    pub taken_back: bool,
    /// Something other than a caret's phase asked for this frame.
    pub changed: bool,
    pub quiet_since: Option<Instant>,
}

impl Carets {
    /// The carets due by `now`, to repaint; those the compositor has are
    /// shown or hidden instead.
    pub fn due(&mut self, now: Instant) -> Vec<Rect> {
        if let Some(n) = &mut self.native {
            n.on = n.blink.on(now);
        }
        let mut due = Vec::new();
        self.drawn.retain(|c| {
            let later = c.next > now;
            if !later {
                due.push(c.rect);
            }
            later
        });
        due
    }

    pub fn next(&self, now: Instant) -> Option<Instant> {
        let native = self.native.as_ref().map(|n| n.blink.next(now));
        self.drawn.iter().map(|c| c.next).chain(native).min()
    }

    /// After a frame: hand the carets over if it drew only them, hidden,
    /// all blinking together, with nothing over them, and the window has
    /// been quiet long enough.
    pub fn after_frame(&mut self, now: Instant, only_carets: bool, scene: &oxide_render::Scene) {
        if !only_carets {
            self.quiet_since = Some(now);
        }
        let quiet = self
            .quiet_since
            .is_some_and(|t| now.saturating_duration_since(t) >= QUIET);
        let ready = self.allowed
            && only_carets
            && quiet
            && !self.drawn.is_empty()
            && self.drawn.iter().all(|c| {
                c.fresh
                    && !c.on
                    && c.blink == self.drawn[0].blink
                    && c.mark.is_some_and(|m| !scene.covered_since(m, c.rect))
            });
        if ready {
            self.native = Some(NativeCaret {
                carets: self
                    .drawn
                    .iter()
                    .filter(|c| c.shown.w > 0.0 && c.shown.h > 0.0)
                    .map(|c| (c.shown, c.color))
                    .collect(),
                blink: self.drawn[0].blink,
                on: false,
            });
            self.drawn.clear();
        }
        for c in &mut self.drawn {
            c.fresh = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{DrawCx, Widget, WidgetId, WidgetTree};
    use oxide_render::{Quad, Scene, TextSystem};

    const PERIOD: Duration = Duration::from_millis(500);
    const BAR: Rect = Rect {
        x: 10.3,
        y: 20.0,
        w: 1.5,
        h: 16.0,
    };

    /// A field with a caret, and maybe something drawn over it.
    struct Field {
        epoch: Instant,
        over: Option<Quad>,
        blinks: bool,
    }

    impl Widget for Field {
        fn draw(&mut self, cx: &mut DrawCx) {
            cx.scene.quad(Quad::fill(cx.bounds(), Color::hex(0x202020)));
            let blink = self.blinks.then(|| Blink::new(self.epoch, PERIOD));
            cx.caret(BAR, Color::hex(0xffffff), blink);
            if let Some(q) = self.over {
                cx.scene.quad(q);
            }
        }
        crate::impl_as_any!();
    }

    struct Fixture {
        tree: WidgetTree,
        id: WidgetId,
        text: TextSystem,
    }

    impl Fixture {
        /// Drawn once with the caret showing, then quiet for long enough.
        fn new(over: Option<Quad>) -> Self {
            let mut tree = WidgetTree::new();
            let id = tree.add(Field {
                epoch: Instant::now(),
                over,
                blinks: true,
            });
            tree.set_root(id);
            let mut f = Self {
                tree,
                id,
                text: TextSystem::new(),
            };
            f.tree.carets.allowed = true;
            f.tree.layout((200.0, 100.0), 2.0, &mut f.text);
            f.paint();
            f.tree.carets.quiet_since = Some(Instant::now() - QUIET);
            f
        }

        /// Move the clock: the blink's phases started `ms` earlier, and
        /// the caret's next one is due now.
        fn later(&mut self, ms: u64) {
            let d = Duration::from_millis(ms);
            self.tree.get_mut_quiet::<Field>(self.id).unwrap().epoch -= d;
            for c in &mut self.tree.carets.drawn {
                c.blink.epoch -= d;
                c.next -= d;
            }
            if let Some(n) = &mut self.tree.carets.native {
                n.blink.epoch -= d;
            }
            self.tree.update(0.0);
        }

        /// What was drawn, and whether the caret was.
        fn paint(&mut self) -> (Option<Vec<Rect>>, bool) {
            let mut scene = Scene::new(2.0);
            let regions = self.tree.paint(&mut scene, &mut self.text);
            let bar = snap(BAR, 2.0);
            let drawn = scene.quads().any(|q| q.bounds == bar);
            (regions, drawn)
        }

        fn native(&self) -> Option<&NativeCaret> {
            self.tree.carets.native.as_ref()
        }
    }

    #[test]
    fn a_caret_at_rest_goes_to_the_compositor_while_hidden() {
        let mut f = Fixture::new(None);
        // Its off phase, repainting only itself; then nobody shows it.
        f.later(500);
        assert_eq!(f.paint(), (Some(vec![snap(BAR, 2.0)]), false));
        let n = f.native().expect("handed over");
        assert_eq!(n.carets, vec![(snap(BAR, 2.0), Color::hex(0xffffff))]);
        assert!(!n.on);
        // From then on it blinks with nothing to draw.
        for on in [true, false, true] {
            f.later(500);
            assert_eq!(f.native().unwrap().on, on);
            assert_eq!(f.paint(), (Some(vec![]), false));
            assert!(f.tree.next_timer().is_some(), "woken for the next phase");
        }
    }

    #[test]
    fn it_stays_here_until_the_window_is_quiet() {
        let mut f = Fixture::new(None);
        f.tree.carets.quiet_since = Some(Instant::now());
        f.later(500);
        f.paint();
        assert!(f.native().is_none());
        // Something else in the caret's frame isn't quiet either.
        f.tree.carets.quiet_since = Some(Instant::now() - QUIET);
        f.later(1000);
        f.tree.invalidate(Rect::new(100.0, 50.0, 5.0, 5.0));
        f.paint();
        assert!(f.native().is_none());
    }

    #[test]
    fn it_is_never_handed_over_while_showing() {
        let mut f = Fixture::new(None);
        f.later(1000);
        assert!(f.paint().1);
        assert!(f.native().is_none());
    }

    #[test]
    fn any_change_brings_it_back_in_the_same_frame() {
        type Change = fn(&mut Fixture);
        let changes: [Change; 3] = [
            |f| f.tree.invalidate(Rect::new(100.0, 50.0, 5.0, 5.0)),
            |f| f.tree.invalidate_all(),
            |f| {
                let all = Rect::new(0.0, 0.0, 200.0, 100.0);
                f.tree.scroll_rect(all, 0.0, -10.0);
            },
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let mut f = Fixture::new(None);
            f.later(500);
            f.paint();
            f.later(500);
            assert!(f.native().is_some_and(|n| n.on));
            change(&mut f);
            let (regions, drawn) = f.paint();
            assert!(f.native().is_none(), "change {i}");
            assert!(drawn, "change {i}");
            // Its place is repainted (all of it is, in a full redraw).
            let bar = snap(BAR, 2.0);
            let hit = |d: &Rect| d.intersect(&bar).w > 0.0 && d.intersect(&bar).h > 0.0;
            assert!(regions.is_none_or(|r| r.iter().any(hit)), "change {i}");
        }
    }

    #[test]
    fn it_stays_here_under_something_else() {
        let full = Rect::new(0.0, 0.0, 200.0, 100.0);
        let clear = Color::rgba(0.0, 0.0, 0.0, 0.0);
        let border = Quad::fill(full, clear).border(2.0, Color::hex(0x3771e1));
        for (over, goes) in [
            (Quad::fill(full, Color::hex(0x505050)), false),
            // A focus border around it isn't over it.
            (border, true),
        ] {
            let mut f = Fixture::new(Some(over));
            f.later(500);
            f.paint();
            assert_eq!(f.native().is_some(), goes);
        }
    }

    #[test]
    fn a_caret_that_does_not_blink_asks_for_no_frames() {
        let mut f = Fixture::new(None);
        f.tree.get_mut_quiet::<Field>(f.id).unwrap().blinks = false;
        f.tree.invalidate_all();
        f.tree.carets.drawn.clear();
        assert!(f.paint().1);
        assert_eq!(f.tree.next_timer(), None);
    }

    #[test]
    fn only_a_seen_window_hands_it_over() {
        let mut f = Fixture::new(None);
        f.tree.carets.allowed = false;
        f.later(500);
        f.paint();
        assert!(f.native().is_none());
    }
}
