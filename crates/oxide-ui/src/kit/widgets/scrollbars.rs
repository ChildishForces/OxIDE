//! Scrollbars for any scrolling widget (D-187): a vertical one when the
//! content is taller than the view, a horizontal one when it's wider;
//! overlay thumbs (macOS style) that can be dragged, and a click on the
//! track pages towards it. Each widget can turn either off
//! (`Scrollbars::show`), and the Appearance setting turns them all off
//! (`set_shown`); both default to shown.
//!
//! Both bars hide themselves (horizontal D-192, vertical D-240): each
//! shows while the view scrolls that way or the mouse is near it
//! (`wake_h`, `wake_v`), and for `H_LINGER` after, or while its thumb is
//! held. (The editor's vertical bar is its own, always shown.) Each fades
//! in over `FADE` when it shows and out over `FADE` when it hides
//! (D-429); while it fades, `v_hides_at`/`h_hides_at` ask for the next
//! frame of its strip.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, Scene};

use crate::theme;

/// The bars' thickness (their column and row are kept out of blits).
pub const BAR: f32 = 10.0;
/// The thumb's inset from its track's ends and sides.
const PAD: f32 = 2.0;
const MIN_THUMB: f32 = 24.0;
const THUMB: crate::theme::Token = theme::SCROLLBAR;
const THUMB_ACTIVE: crate::theme::Token = theme::SCROLLBAR_ACTIVE;
/// How long the horizontal bar stays after it was last wanted.
pub const H_LINGER: Duration = Duration::from_secs(2);
/// How long a bar takes to fade in or out (D-429).
pub const FADE: Duration = Duration::from_millis(150);
/// Between a fading bar's frames.
const FADE_FRAME: Duration = Duration::from_millis(8);

static SHOWN: AtomicBool = AtomicBool::new(true);

/// Show (or hide) every widget's scrollbars: the Appearance setting.
pub fn set_shown(shown: bool) {
    SHOWN.store(shown, Ordering::Relaxed);
}

pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// A widget's scrollbars: which it shows, and a thumb being dragged.
#[derive(Clone, Debug)]
pub struct Scrollbars {
    /// Show the horizontal and vertical bars (when there's overflow).
    pub show: (bool, bool),
    /// The dragged thumb's axis and where it was grabbed (from its start).
    grab: Option<(Axis, f32)>,
    /// The horizontal bar shows until then (then fades out over `FADE`).
    h_until: Option<Instant>,
    /// The vertical bar shows until then (D-240); a cell, so a scroll from
    /// a `&self` path can wake it.
    v_until: std::cell::Cell<Option<Instant>>,
    /// When each bar last appeared (it fades in from then, D-429).
    h_since: Option<Instant>,
    v_since: std::cell::Cell<Option<Instant>>,
}

impl Default for Scrollbars {
    fn default() -> Self {
        Self {
            show: (true, true),
            grab: None,
            h_until: None,
            v_until: std::cell::Cell::new(None),
            h_since: None,
            v_since: std::cell::Cell::new(None),
        }
    }
}

/// How long fades take: `FADE`, or none when changes are instant
/// (verifiers: a partial frame and the full one it's compared with must
/// not depend on the clock; `focus::set_instant`).
fn fade() -> Duration {
    if crate::kit::focus::instant() {
        Duration::ZERO
    } else {
        FADE
    }
}

/// A bar's opacity at `now`: fading in from `since`, out after `until`.
fn opacity(since: Option<Instant>, until: Option<Instant>, now: Instant) -> f32 {
    let f = fade().as_secs_f32();
    if f == 0.0 {
        return if until.is_some_and(|u| now < u) {
            1.0
        } else {
            0.0
        };
    }
    let fade_in = since.map_or(1.0, |s| {
        (now.saturating_duration_since(s).as_secs_f32() / f).min(1.0)
    });
    let fade_out = until.map_or(0.0, |u| {
        if now <= u {
            1.0
        } else {
            1.0 - (now.duration_since(u).as_secs_f32() / f).min(1.0)
        }
    });
    let o = fade_in.min(fade_out);
    // Eased: smoothstep.
    o * o * (3.0 - 2.0 * o)
}

/// When a bar that shows until `until` (since `since`) next needs its strip
/// painted: the next frame while it fades, the start of its fade out
/// while it rests, `None` once it's gone.
fn next_paint(since: Option<Instant>, until: Option<Instant>, now: Instant) -> Option<Instant> {
    let until = until?;
    if now >= until + fade() {
        return None;
    }
    let fading_in = since.is_some_and(|s| now < s + fade());
    if fading_in || now >= until {
        Some(now + FADE_FRAME)
    } else {
        Some(until)
    }
}

/// Whether a bar that shows until `until` is drawn at `now` (its fade out
/// included).
fn up(until: Option<Instant>, now: Instant) -> bool {
    until.is_some_and(|u| now < u + fade())
}

/// A view onto content: where the view is, how big the content is, how
/// far it's scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub view: Rect,
    pub content: (f32, f32),
    pub offset: (f32, f32),
}

impl Geometry {
    fn max(&self) -> (f32, f32) {
        (
            (self.content.0 - self.view.w).max(0.0),
            (self.content.1 - self.view.h).max(0.0),
        )
    }
}

impl Scrollbars {
    /// Bars for the axes allowed (horizontal, vertical).
    pub fn new(x: bool, y: bool) -> Self {
        Self {
            show: (x, y),
            grab: None,
            h_until: None,
            v_until: std::cell::Cell::new(None),
            h_since: None,
            v_since: std::cell::Cell::new(None),
        }
    }

    /// Show the horizontal bar (the view scrolled sideways, or the mouse
    /// came near it) for `H_LINGER` from now.
    pub fn wake_h(&mut self) {
        let now = Instant::now();
        // Gone (or never shown): it fades in from now; fading out, back
        // from where it is.
        if !up(self.h_until, now) {
            self.h_since = Some(now);
        } else if let Some(u) = self.h_until.filter(|u| now > *u) {
            self.h_since = Some(now - FADE.mul_f32(opacity(None, Some(u), now)));
        }
        self.h_until = Some(now + H_LINGER);
    }

    /// Show the vertical bar (the view scrolled, or the mouse came near
    /// it) for `H_LINGER` from now (D-240).
    pub fn wake_v(&self) {
        let now = Instant::now();
        let until = self.v_until.get();
        if !up(until, now) {
            self.v_since.set(Some(now));
        } else if let Some(u) = until.filter(|u| now > *u) {
            self.v_since
                .set(Some(now - FADE.mul_f32(opacity(None, Some(u), now))));
        }
        self.v_until.set(Some(now + H_LINGER));
    }

    /// When the vertical bar's column next needs painting, while it's
    /// showing: the owner asks for a repaint of its column then (D-240):
    /// when it starts to hide, and each frame while it fades (D-429).
    pub fn v_hides_at(&self, g: &Geometry) -> Option<Instant> {
        if self.grab.is_some_and(|(a, _)| a == Axis::Y) {
            return None;
        }
        self.v_track(g)?;
        next_paint(self.v_since.get(), self.v_until.get(), Instant::now())
    }

    /// When the horizontal bar's row next needs painting, while it's
    /// showing (as `v_hides_at`).
    pub fn h_hides_at(&self, g: &Geometry) -> Option<Instant> {
        if self.grab.is_some_and(|(a, _)| a == Axis::X) {
            return None;
        }
        self.h_track(g)?;
        next_paint(self.h_since, self.h_until, Instant::now())
    }

    /// The bars showing: vertical when taller, horizontal when wider (and
    /// each allowed).
    pub fn visible(&self, g: &Geometry) -> (bool, bool) {
        let on = shown();
        let now = Instant::now();
        (
            on && self.show.0
                && g.content.0 > g.view.w + 0.5
                && (self.grab.is_some_and(|(a, _)| a == Axis::X) || up(self.h_until, now)),
            on && self.show.1
                && g.content.1 > g.view.h + 0.5
                && (self.grab.is_some_and(|(a, _)| a == Axis::Y) || up(self.v_until.get(), now)),
        )
    }

    /// Each bar's opacity now (horizontal, vertical; D-429): 1 while held.
    pub fn opacity(&self) -> (f32, f32) {
        let now = Instant::now();
        let held = |axis| self.grab.is_some_and(|(a, _)| a == axis);
        (
            if held(Axis::X) {
                1.0
            } else {
                opacity(self.h_since, self.h_until, now)
            },
            if held(Axis::Y) {
                1.0
            } else {
                opacity(self.v_since.get(), self.v_until.get(), now)
            },
        )
    }

    /// The vertical bar's column (right edge), if it shows.
    pub fn v_track(&self, g: &Geometry) -> Option<Rect> {
        let (h, v) = self.visible(g);
        let b = g.view;
        // Clear of the horizontal bar's corner.
        let bottom = if h { BAR } else { 0.0 };
        v.then(|| Rect::new(b.x + b.w - BAR, b.y, BAR, (b.h - bottom).max(0.0)))
    }

    /// The horizontal bar's row (bottom edge), if it shows.
    pub fn h_track(&self, g: &Geometry) -> Option<Rect> {
        let (h, v) = self.visible(g);
        let b = g.view;
        let right = if v { BAR } else { 0.0 };
        h.then(|| Rect::new(b.x, b.y + b.h - BAR, (b.w - right).max(0.0), BAR))
    }

    /// A thumb in its track: the view's share of the content, at the
    /// offset's place.
    fn thumb(track: Rect, axis: Axis, g: &Geometry) -> Rect {
        let (len, view, content, offset, max) = match axis {
            Axis::Y => (track.h, g.view.h, g.content.1, g.offset.1, g.max().1),
            Axis::X => (track.w, g.view.w, g.content.0, g.offset.0, g.max().0),
        };
        let inner = (len - 2.0 * PAD).max(0.0);
        let size = (view / content.max(1.0) * inner).clamp(MIN_THUMB.min(inner), inner);
        let at = if max > 0.0 {
            offset.clamp(0.0, max) / max
        } else {
            0.0
        };
        let start = PAD + at * (inner - size);
        match axis {
            Axis::Y => Rect::new(track.x + PAD, track.y + start, BAR - 2.0 * PAD, size),
            Axis::X => Rect::new(track.x + start, track.y + PAD, size, BAR - 2.0 * PAD),
        }
    }

    /// Draw the bars that show (over the content).
    pub fn draw(&self, scene: &mut Scene, g: &Geometry) {
        let (ho, vo) = self.opacity();
        for (track, axis, o) in [
            (self.v_track(g), Axis::Y, vo),
            (self.h_track(g), Axis::X, ho),
        ] {
            if let Some(t) = track {
                let thumb = Self::thumb(t, axis, g);
                let color = if self.grab.is_some_and(|(a, _)| a == axis) {
                    THUMB_ACTIVE
                } else {
                    THUMB
                }
                .get();
                scene.quad(
                    Quad::fill(thumb, color.with_alpha(color.a * o))
                        .rounded((BAR - 2.0 * PAD) / 2.0),
                );
            }
        }
    }

    /// Whether `pos` is on a bar (it takes the press, not the content).
    pub fn hit(&self, g: &Geometry, pos: (f32, f32)) -> bool {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        self.v_track(g).is_some_and(inside) || self.h_track(g).is_some_and(inside)
    }

    /// A press on a bar: on its thumb it's grabbed; elsewhere on the track
    /// the view pages towards it. Returns the new offset, if it moves.
    pub fn press(&mut self, g: &Geometry, pos: (f32, f32)) -> Option<(f32, f32)> {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        for (track, axis) in [(self.v_track(g), Axis::Y), (self.h_track(g), Axis::X)] {
            let Some(t) = track.filter(|t| inside(*t)) else {
                continue;
            };
            let thumb = Self::thumb(t, axis, g);
            let (p, start, end) = match axis {
                Axis::Y => (pos.1, thumb.y, thumb.y + thumb.h),
                Axis::X => (pos.0, thumb.x, thumb.x + thumb.w),
            };
            if p >= start && p < end {
                self.grab = Some((axis, p - start));
                return None;
            }
            // A page towards the press.
            let (mut x, mut y) = g.offset;
            let page = |v: f32, view: f32, before: bool| if before { v - view } else { v + view };
            match axis {
                Axis::Y => y = page(y, g.view.h * 0.9, p < start),
                Axis::X => x = page(x, g.view.w * 0.9, p < start),
            }
            let (mx, my) = g.max();
            return Some((x.clamp(0.0, mx), y.clamp(0.0, my)));
        }
        None
    }

    /// The mouse dragged while a thumb is held: the offset putting the
    /// thumb under it.
    pub fn drag(&self, g: &Geometry, pos: (f32, f32)) -> Option<(f32, f32)> {
        let (axis, grab) = self.grab?;
        let track = match axis {
            Axis::Y => self.v_track(g)?,
            Axis::X => self.h_track(g)?,
        };
        let thumb = Self::thumb(track, axis, g);
        let (mx, my) = g.max();
        let (p, track_start, len, size) = match axis {
            Axis::Y => (pos.1, track.y, track.h, thumb.h),
            Axis::X => (pos.0, track.x, track.w, thumb.w),
        };
        let room = (len - 2.0 * PAD - size).max(1.0);
        let at = ((p - grab - track_start - PAD) / room).clamp(0.0, 1.0);
        Some(match axis {
            Axis::Y => (g.offset.0, at * my),
            Axis::X => (at * mx, g.offset.1),
        })
    }

    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// The press ended.
    pub fn release(&mut self) -> bool {
        self.grab.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bar fades in over `FADE` from when it appears and out over `FADE`
    /// after its time; while it fades its strip repaints each frame, at
    /// rest only when it starts to go, and not at all once gone (D-429).
    #[test]
    fn bars_fade_in_and_out() {
        let t = Instant::now();
        let (since, until) = (Some(t), Some(t + H_LINGER));
        assert_eq!(opacity(since, until, t), 0.0);
        let mid = opacity(since, until, t + FADE / 2);
        assert!(mid > 0.3 && mid < 0.7, "halfway in: {mid}");
        assert_eq!(opacity(since, until, t + FADE), 1.0);
        assert_eq!(opacity(since, until, t + H_LINGER), 1.0);
        let out = opacity(since, until, t + H_LINGER + FADE / 2);
        assert!(out > 0.3 && out < 0.7, "halfway out: {out}");
        assert_eq!(opacity(since, until, t + H_LINGER + FADE), 0.0);
        assert!(up(until, t + H_LINGER + FADE / 2));
        assert!(!up(until, t + H_LINGER + FADE));
        // Repaints: frames while fading in, then once at its time, frames
        // while fading out, then none.
        assert_eq!(next_paint(since, until, t), Some(t + FADE_FRAME));
        let rest = t + FADE + Duration::from_millis(100);
        assert_eq!(next_paint(since, until, rest), until);
        let going = t + H_LINGER + FADE / 3;
        assert_eq!(next_paint(since, until, going), Some(going + FADE_FRAME));
        assert_eq!(next_paint(since, until, t + H_LINGER + FADE), None);
    }

    /// Woken again while fading out, it comes back from where it was, not
    /// from nothing.
    #[test]
    fn a_bar_woken_while_fading_out_turns_back() {
        let mut b = Scrollbars::new(true, true);
        let now = Instant::now();
        b.h_since = Some(now - H_LINGER - FADE);
        b.h_until = Some(now - FADE / 2);
        let before = b.opacity().0;
        assert!(before > 0.2 && before < 0.8);
        b.wake_h();
        let after = b.opacity().0;
        assert!((after - before).abs() < 0.1, "{before} {after}");
    }

    fn geo(content: (f32, f32), offset: (f32, f32)) -> Geometry {
        Geometry {
            view: Rect::new(0.0, 0.0, 200.0, 100.0),
            content,
            offset,
        }
    }

    #[test]
    fn bars_show_for_the_axis_that_overflows_and_can_be_turned_off() {
        let mut s = Scrollbars::default();
        assert_eq!(
            s.visible(&geo((500.0, 100.0), (0.0, 0.0))),
            (false, false),
            "the horizontal bar hides until it's wanted"
        );
        assert_eq!(
            s.visible(&geo((200.0, 400.0), (0.0, 0.0))),
            (false, false),
            "the vertical one too (D-240)"
        );
        s.wake_h();
        s.wake_v();
        assert_eq!(s.visible(&geo((200.0, 100.0), (0.0, 0.0))), (false, false));
        assert_eq!(s.visible(&geo((200.0, 400.0), (0.0, 0.0))), (false, true));
        assert_eq!(s.visible(&geo((500.0, 100.0), (0.0, 0.0))), (true, false));
        let both = geo((500.0, 400.0), (0.0, 0.0));
        assert_eq!(s.visible(&both), (true, true));
        // Each stops short of the other's corner.
        assert_eq!(s.v_track(&both).unwrap().h, 90.0);
        assert_eq!(s.h_track(&both).unwrap().w, 190.0);
        let mut off = Scrollbars::new(false, true);
        off.wake_h();
        off.wake_v();
        assert_eq!(off.visible(&both), (false, true), "the widget turned X off");
    }

    #[test]
    fn a_thumb_drags_and_the_track_pages() {
        let mut s = Scrollbars::default();
        s.wake_h();
        s.wake_v();
        let g = geo((200.0, 400.0), (0.0, 0.0));
        let track = s.v_track(&g).unwrap();
        let thumb = Scrollbars::thumb(track, Axis::Y, &g);
        assert_eq!(
            (thumb.y, thumb.h),
            (2.0, 24.0),
            "a quarter of 96, at least 24"
        );
        // Grab the thumb and drag it to the end.
        assert_eq!(s.press(&g, (195.0, 10.0)), None);
        assert!(s.dragging());
        assert_eq!(s.drag(&g, (195.0, 1000.0)), Some((0.0, 300.0)));
        assert_eq!(s.drag(&g, (195.0, -50.0)), Some((0.0, 0.0)));
        assert!(s.release());
        // A press below the thumb pages down.
        assert_eq!(s.press(&g, (195.0, 80.0)), Some((0.0, 90.0)));
        // The horizontal bar too.
        let w = geo((800.0, 100.0), (0.0, 0.0));
        assert_eq!(s.press(&w, (150.0, 95.0)), Some((180.0, 0.0)));
    }
}
