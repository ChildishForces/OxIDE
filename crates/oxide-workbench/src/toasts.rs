//! Notifications as they arrive (D-1085): toasts stacked at the bottom
//! right, above the status bar, moving as Sonner's do.
//!
//! - **Arriving:** a toast rises from below its place as it fades in;
//!   those already there move back, each narrower and dimmer than the one
//!   in front, 14 px of its top showing (at most three: more wait behind,
//!   unseen, for their turn).
//! - **Hovered:** the stack opens out into a column, 14 px apart, every
//!   toast whole; it closes again when the mouse leaves.
//! - **Going:** after 4 s (an error 8 s), counted only while the stack
//!   isn't hovered and the window is in front; × (shown while hovered), a
//!   link clicked, or swiped right or down (45 px, or flicked) sends it
//!   at once. It drops back down as it fades; a swiped one carries on
//!   the way it was swiped. The others close up after it.
//!
//! What it shows is the Notifications window's (D-326): each kept there
//! too, its links queued the same way. None show while that window is
//! open, where they're listed anyway.
//!
//! One overlay holds them all, sized to where they rest (the mouse goes
//! through everywhere else), anchored at its bottom right by the
//! workbench; they're drawn past it as they move (`overdraw`). Every
//! position, size, scale and opacity is a spring, so a change mid-flight
//! (a toast arriving as another goes) carries on without a jump.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine, SpanStyle};
use oxide_ui::anim::Spring;
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{
    AccessCx, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, OverlayWindow, Placement, Widget,
    WidgetId, WidgetTree,
};
use oxide_ui::theme;

use crate::notifications::{Level, Notification, Store};

/// A toast's width (Sonner's).
pub const WIDTH: f32 = 356.0;
/// From the main area's right and bottom edges.
pub const MARGIN: f32 = 16.0;
/// Between toasts, opened out; and how much of each one behind shows.
const GAP: f32 = 14.0;
const PEEK: f32 = 14.0;
/// How many show at once.
const VISIBLE: usize = 3;
/// Each one behind is this much smaller (of 1) than the one in front.
const SHRINK: f32 = 0.05;
/// How long one stays, and an error.
pub const DURATION: Duration = Duration::from_secs(4);
pub const ERROR_DURATION: Duration = Duration::from_secs(8);
/// A swipe this far, or this fast (px a millisecond), sends it.
const SWIPE: f32 = 45.0;
const FLICK: f32 = 0.11;
/// Sonner's transitions take 400 ms: a spring settling in about that.
const STIFFNESS: f32 = 300.0;
/// A swiped toast leaving: quicker.
const SWIPE_STIFFNESS: f32 = 700.0;
/// Its shadow's reach.
const SHADOW: f32 = 16.0;
const RADIUS: f32 = 8.0;
/// Inside: top, right, bottom, left (the right leaves room for ×).
const PAD: (f32, f32, f32, f32) = (14.0, 32.0, 14.0, 16.0);
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 10.0;
const LINK_GAP: f32 = 16.0;
/// A body longer than this is cut (a tool's whole error output): the
/// Notifications window has it all.
const BODY_LINES: usize = 6;
const BODY_CHARS: usize = 400;
/// Between frames while anything moves.
const FRAME: Duration = theme::motion::FRAME;

/// What the workbench and the stack share.
#[derive(Default)]
struct Shared {
    /// Arrived since the stack last drew, oldest first.
    incoming: Vec<Notification>,
    /// Every toast to go (the Notifications window opened).
    dismiss_all: bool,
    /// The size the overlay should be: where the toasts rest.
    size: (f32, f32),
    /// Nothing showing or going: the overlay can close.
    empty: bool,
}

/// The workbench's side: which notifications it has shown, and the
/// overlay while there's one.
pub struct Toasts {
    shared: Rc<RefCell<Shared>>,
    store: Rc<RefCell<Store>>,
    /// The newest notification seen (shown or not).
    seen: u64,
    overlay: Option<WidgetId>,
    /// Off in tests and screenshots, unless asked for.
    enabled: bool,
}

impl Toasts {
    pub fn new(store: Rc<RefCell<Store>>) -> Self {
        let screenshot = std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_some()
            && std::env::var_os("OXIDE_SNAPSHOT_TOASTS").is_none();
        Self {
            shared: Rc::default(),
            store,
            seen: 0,
            overlay: None,
            enabled: !cfg!(test) && !screenshot,
        }
    }

    #[cfg(test)]
    pub fn enable(&mut self) {
        self.enabled = true;
    }

    /// The overlay, while toasts show.
    #[cfg(test)]
    pub fn overlay(&self) -> Option<WidgetId> {
        self.overlay
    }

    /// Each frame: notifications new since the last frame shown (none
    /// while the Notifications window is `listed`), the overlay opened,
    /// placed at `area`'s bottom right, and closed once they've all gone.
    pub fn run(&mut self, tree: &mut WidgetTree, area: Rect, listed: bool) {
        let fresh: Vec<Notification> = {
            let store = self.store.borrow();
            let fresh = store
                .items
                .iter()
                .take_while(|n| n.id > self.seen)
                .cloned()
                .collect();
            if let Some(n) = store.items.first() {
                self.seen = self.seen.max(n.id);
            }
            fresh
        };
        if !self.enabled {
            return;
        }
        let mut changed = false;
        {
            let mut s = self.shared.borrow_mut();
            if listed {
                if self.overlay.is_some() && !s.dismiss_all {
                    s.dismiss_all = true;
                    changed = true;
                }
            } else if !fresh.is_empty() {
                s.incoming.extend(fresh.into_iter().rev());
                s.empty = false;
                changed = true;
            }
        }
        if self.overlay.is_none() {
            if !changed || listed {
                return;
            }
            let stack = Stack::new(self.shared.clone(), self.store.clone());
            self.overlay = Some(tree.show_overlay(
                stack,
                Rect::new(area.x + area.w, area.y + area.h, 0.0, 0.0),
                OverlayOptions {
                    placement: Placement::At,
                    gap: 0.0,
                    takes_keys_first: false,
                    dismiss_on_outside_click: false,
                    window: OverlayWindow::InWindow,
                },
            ));
        }
        let Some(o) = self.overlay else { return };
        if !tree.is_overlay(o) {
            self.overlay = None;
            return;
        }
        let (size, empty) = {
            let s = self.shared.borrow();
            (s.size, s.empty && s.incoming.is_empty())
        };
        if empty {
            tree.close_overlay(o);
            self.overlay = None;
            let mut s = self.shared.borrow_mut();
            s.dismiss_all = false;
            s.size = (0.0, 0.0);
            return;
        }
        let frame = tree.frame(o);
        let sized = (frame.w - size.0).abs() < 0.5 && (frame.h - size.1).abs() < 0.5;
        tree.move_overlay(
            o,
            Rect::new(
                area.x + area.w - MARGIN - size.0,
                area.y + area.h - MARGIN - size.1,
                0.0,
                0.0,
            ),
        );
        if changed || !sized {
            // Measured again and repainted.
            let _ = tree.get_mut::<Stack>(o);
        }
    }
}

/// A toast's text, laid out.
struct Laid {
    title: ShapedLine,
    body: Option<ShapedLine>,
    links: Vec<ShapedLine>,
    /// Its whole height, logical px.
    h: f32,
}

struct Toast {
    id: u64,
    level: Level,
    title: String,
    body: String,
    actions: Vec<String>,
    key: String,
    /// How long it has left, counted while the stack isn't hovered.
    left: Duration,
    /// Its bottom's height above the stack's bottom.
    lift: Spring,
    /// Its opacity, its content's, and its scale (each ×100: springs
    /// settle to a quarter of a unit).
    alpha: Spring,
    content: Spring,
    scale: Spring,
    /// Its height as drawn (one behind takes the front one's).
    height: Spring,
    /// Moved by a swipe.
    dx: Spring,
    dy: Spring,
    /// Its own height, once laid out (0 until then).
    h: f32,
    /// Laid out for this scale.
    laid: Option<(f32, Laid)>,
    /// Going: fading as it moves away.
    gone: bool,
    swiped: bool,
}

impl Toast {
    fn new(n: Notification) -> Self {
        let left = if n.level == Level::Error {
            ERROR_DURATION
        } else {
            DURATION
        };
        let spring = |v: f32| Spring::new(v, STIFFNESS);
        Self {
            id: n.id,
            level: n.level,
            title: n.title,
            body: shortened(&n.body),
            actions: n.actions,
            key: n.key,
            left,
            lift: spring(0.0),
            alpha: spring(0.0),
            content: spring(100.0),
            scale: spring(100.0),
            height: spring(0.0),
            dx: spring(0.0),
            dy: spring(0.0),
            h: 0.0,
            laid: None,
            gone: false,
            swiped: false,
        }
    }

    fn springs(&mut self) -> [&mut Spring; 7] {
        [
            &mut self.lift,
            &mut self.alpha,
            &mut self.content,
            &mut self.scale,
            &mut self.height,
            &mut self.dx,
            &mut self.dy,
        ]
    }

    /// Send it: dropping back as it fades, unless it was swiped (then on
    /// the way it went).
    fn dismiss(&mut self) {
        if self.gone {
            return;
        }
        self.gone = true;
        self.alpha.target = 0.0;
        if !self.swiped {
            self.lift.target = self.lift.value - self.height.value.max(self.h) * 0.6;
        }
    }
}

/// `body` cut to a few lines.
fn shortened(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut out = lines[..lines.len().min(BODY_LINES)].join("\n");
    let mut cut = lines.len() > BODY_LINES;
    if out.chars().count() > BODY_CHARS {
        out = out.chars().take(BODY_CHARS).collect();
        cut = true;
    }
    if cut {
        out = out.trim_end().to_string();
        out.push('…');
    }
    out
}

/// A swipe under way: the toast, where it began, when, and which way it
/// goes once it's clear (true: right).
struct Swipe {
    id: u64,
    from: (f32, f32),
    at: Instant,
    across: Option<bool>,
    last: (f32, f32),
}

/// The toasts' overlay.
pub struct Stack {
    shared: Rc<RefCell<Shared>>,
    store: Rc<RefCell<Store>>,
    /// Newest first.
    toasts: Vec<Toast>,
    expanded: bool,
    /// Each toast's card as last drawn (window px), for the mouse.
    cards: Vec<(u64, Rect)>,
    /// Each × and link as last drawn: its toast, and the link's place
    /// (`None`: the ×).
    hits: Vec<(Rect, u64, Option<usize>)>,
    hover: Option<(u64, Option<usize>)>,
    swipe: Option<Swipe>,
    last_frame: Option<Instant>,
    /// What it painted last frame, beyond its frame (for `overdraw`), and
    /// where (window px, to repaint as it moves away).
    reach: f32,
    painted: Option<Rect>,
}

impl Stack {
    fn new(shared: Rc<RefCell<Shared>>, store: Rc<RefCell<Store>>) -> Self {
        Self {
            shared,
            store,
            toasts: Vec::new(),
            expanded: false,
            cards: Vec::new(),
            hits: Vec::new(),
            hover: None,
            swipe: None,
            last_frame: None,
            reach: SHADOW * 2.0,
            painted: None,
        }
    }

    fn lay(text: &mut oxide_render::TextSystem, scale: f32, t: &Toast) -> Laid {
        let inner = WIDTH - PAD.3 - ICON - ICON_GAP - PAD.1;
        let title = text.shape_block(
            &t.title,
            &[] as &[(Range<usize>, SpanStyle)],
            theme::UI_TEXT.get(),
            &oxide_render::TextStyle {
                weight: 600.0,
                ..ui_style(13.0)
            },
            scale,
            inner,
        );
        let body = (!t.body.trim().is_empty()).then(|| {
            text.shape_block(
                &t.body,
                &[] as &[(Range<usize>, SpanStyle)],
                theme::UI_TEXT_DIM.get(),
                &ui_style(13.0),
                scale,
                inner,
            )
        });
        let links: Vec<ShapedLine> = t
            .actions
            .iter()
            .map(|a| text.shape_line(a, &[], theme::LINK.get(), &ui_style(13.0), scale))
            .collect();
        let h = PAD.0
            + (title.height / scale).max(16.0)
            + body.as_ref().map_or(0.0, |b| 4.0 + b.height / scale)
            + if links.is_empty() { 0.0 } else { 8.0 + 16.0 }
            + PAD.2;
        Laid {
            title,
            body,
            links,
            h,
        }
    }

    /// Each toast laid out at `scale` (again if the scale changed).
    fn lay_all(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        for t in &mut self.toasts {
            if t.laid.as_ref().is_none_or(|(s, _)| *s != scale) {
                let laid = Self::lay(text, scale, t);
                let first = t.h == 0.0;
                t.h = laid.h;
                t.laid = Some((scale, laid));
                if first {
                    // From just below its place, where it rises from.
                    t.height.value = t.h;
                    t.height.target = t.h;
                    t.lift.value = -t.h;
                }
            }
        }
    }

    /// The newly arrived taken in, and every toast's place, size and
    /// opacity as they should be now.
    fn retarget(&mut self) {
        let mut shared = self.shared.borrow_mut();
        for n in shared.incoming.drain(..) {
            if !self.toasts.iter().any(|t| t.id == n.id) {
                self.toasts.insert(0, Toast::new(n));
            }
        }
        if std::mem::take(&mut shared.dismiss_all) {
            for t in &mut self.toasts {
                t.dismiss();
            }
        }
        let front_h = self.toasts.iter().find(|t| !t.gone).map_or(0.0, |t| t.h);
        let mut below = 0.0;
        let mut shown = 0;
        let mut rest = 0.0;
        for (i, t) in self.toasts.iter_mut().filter(|t| !t.gone).enumerate() {
            let visible = i < VISIBLE;
            if self.expanded {
                t.lift.target = below;
                t.scale.target = 100.0;
                t.height.target = t.h;
                t.content.target = 100.0;
            } else {
                t.lift.target = i as f32 * PEEK;
                t.scale.target = 100.0 * (1.0 - SHRINK * i.min(VISIBLE) as f32);
                t.height.target = if i == 0 { t.h } else { front_h };
                t.content.target = if i == 0 { 100.0 } else { 0.0 };
            }
            t.alpha.target = if visible { 100.0 } else { 0.0 };
            if visible {
                shown += 1;
                rest = if self.expanded {
                    below + t.h
                } else {
                    front_h + i as f32 * PEEK
                };
            }
            below += t.h + GAP;
        }
        shared.size = if shown == 0 {
            (0.0, 0.0)
        } else {
            (WIDTH, rest)
        };
        shared.empty = self.toasts.is_empty();
    }

    /// Time passing: the springs moved, the timers counted down (not
    /// while `paused`), the gone dropped once faded. Whether anything
    /// still moves, and when the next toast is due to go.
    fn step(&mut self, dt: f32, paused: bool) -> (bool, Option<Duration>) {
        // A snapshot draws only the frame it takes: shown settled (but
        // moving when its frames are recorded).
        let instant = theme::motion::instant()
            || (std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_some()
                && std::env::var_os("OXIDE_SNAPSHOT_FRAMES").is_none());
        let mut moving = false;
        let mut due: Option<Duration> = None;
        let spent = Duration::from_secs_f32(dt);
        for (i, t) in self
            .toasts
            .iter_mut()
            .filter(|t| !t.gone)
            .enumerate()
            .collect::<Vec<_>>()
        {
            // Only those showing count down.
            if i < VISIBLE && !paused {
                t.left = t.left.saturating_sub(spent);
                if t.left.is_zero() {
                    t.dismiss();
                    continue;
                }
            }
            if i < VISIBLE {
                due = Some(due.map_or(t.left, |d| d.min(t.left)));
            }
        }
        for t in &mut self.toasts {
            for s in t.springs() {
                if instant {
                    s.value = s.target;
                    s.velocity = 0.0;
                } else {
                    // The spring takes at most 0.1 s a step: a late frame
                    // still moves it all the time that passed.
                    let mut left = dt.min(1.0);
                    loop {
                        if s.step(left.min(0.1)) {
                            moving = true;
                        }
                        left -= 0.1;
                        if left <= 0.0 {
                            break;
                        }
                    }
                }
            }
        }
        let before = self.toasts.len();
        self.toasts
            .retain(|t| !(t.gone && (t.alpha.value < 1.0 || instant)));
        if self.toasts.len() != before {
            moving = true;
        }
        (moving, due)
    }

    /// The toast whose card is at `pos`, front-most first.
    fn toast_at(&self, pos: (f32, f32)) -> Option<u64> {
        // Drawn back to front: the last drawn is in front.
        self.cards
            .iter()
            .rev()
            .find(|(_, r)| contains(r, pos))
            .map(|(id, _)| *id)
    }

    fn hit_at(&self, pos: (f32, f32)) -> Option<(u64, Option<usize>)> {
        let front = self.toast_at(pos)?;
        self.hits
            .iter()
            .find(|(r, id, _)| *id == front && contains(r, pos))
            .map(|(_, id, k)| (*id, *k))
    }

    fn toast_mut(&mut self, id: u64) -> Option<&mut Toast> {
        self.toasts.iter_mut().find(|t| t.id == id)
    }

    fn set_expanded(&mut self, on: bool) -> bool {
        if self.expanded == on {
            return false;
        }
        self.expanded = on;
        true
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        (a.x + a.w).max(b.x + b.w) - x,
        (a.y + a.h).max(b.y + b.h) - y,
    )
}

fn contains(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

impl Widget for Stack {
    fn style(&self) -> Style {
        let (w, h) = self.shared.borrow().size;
        Style {
            size: Size {
                width: Dimension::length(w.max(1.0)),
                height: Dimension::length(h.max(1.0)),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let (w, h) = self.shared.borrow().size;
        (w.max(1.0), h.max(1.0))
    }

    fn overdraw(&self) -> f32 {
        self.reach
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |l| now.duration_since(l).as_secs_f32());
        self.last_frame = Some(now);
        let s = cx.scale;
        self.lay_all(cx.text, s);
        self.retarget();
        // Taken in this frame: laid out before they move.
        self.lay_all(cx.text, s);
        self.retarget();
        let paused = self.expanded || self.swipe.is_some() || !cx.is_window_focused();
        let (moving, due) = self.step(dt, paused);
        self.retarget();

        let b = cx.bounds();
        let snap = |v: f32| (v * s).round() / s;
        let mut painted: Option<Rect> = None;
        self.cards.clear();
        self.hits.clear();
        let hover = self.hover;
        let expanded = self.expanded;
        // Back to front.
        for t in self.toasts.iter().rev() {
            let alpha = (t.alpha.value / 100.0).clamp(0.0, 1.0);
            if alpha <= 0.004 {
                continue;
            }
            let k = (t.scale.value / 100.0).clamp(0.5, 1.0);
            let height = t.height.value.max(1.0);
            let (w, h) = (WIDTH * k, height * k);
            let bottom = b.y + b.h - t.lift.value + t.dy.value - height * (1.0 - k) / 2.0;
            let card = Rect::new(
                snap(b.x + (WIDTH - w) / 2.0 + t.dx.value),
                snap(bottom - h),
                snap(w),
                snap(h),
            );
            let reach = Rect::new(
                card.x - SHADOW,
                card.y - SHADOW,
                card.w + SHADOW * 2.0,
                card.h + SHADOW * 2.0,
            );
            painted = Some(painted.map_or(reach, |p| union(p, reach)));
            if !t.gone {
                self.cards.push((t.id, card));
            }
            cx.scene.quad(
                Quad::fill(
                    Rect::new(card.x, card.y + 4.0, card.w, card.h),
                    theme::SHADOW
                        .get()
                        .with_alpha(theme::SHADOW.get().a * alpha * 0.8),
                )
                .rounded(RADIUS)
                .blur(12.0),
            );
            let bg = theme::POPUP.get();
            let border = theme::POPUP_BORDER.get();
            cx.scene.quad(
                Quad::fill(card, bg.with_alpha(bg.a * alpha))
                    .rounded(RADIUS)
                    .border(1.0, border.with_alpha(border.a * alpha)),
            );
            let inside = (t.content.value / 100.0).clamp(0.0, 1.0) * alpha;
            let Some((_, laid)) = t.laid.as_ref() else {
                continue;
            };
            if inside <= 0.004 {
                continue;
            }
            cx.scene.push_clip(card);
            let x = card.x + PAD.3;
            let top = card.y + PAD.0;
            cx.text
                .paint_icon(cx.scene, t.level.icon(), (x, snap(top + 1.0)), ICON, inside);
            let tx = x + ICON + ICON_GAP;
            cx.text
                .paint_line_with_opacity(cx.scene, &laid.title, (tx, snap(top)), inside);
            let first = (laid.title.height / s).max(16.0);
            if let Some(body) = &laid.body {
                cx.text.paint_line_with_opacity(
                    cx.scene,
                    body,
                    (tx, snap(top + first + 4.0)),
                    inside,
                );
            }
            if !t.gone {
                let ly = card.y + laid.h - PAD.2 - 16.0;
                let mut lx = tx;
                for (k, l) in laid.links.iter().enumerate() {
                    let lw = l.width / s;
                    let r = Rect::new(lx, ly - 2.0, lw, 20.0);
                    cx.text
                        .paint_line_with_opacity(cx.scene, l, (lx, snap(ly)), inside);
                    if hover == Some((t.id, Some(k))) {
                        cx.scene.quad(Quad::fill(
                            Rect::new(lx, snap(ly + 16.0), lw, 1.0),
                            theme::LINK.get().with_alpha(inside),
                        ));
                    }
                    self.hits.push((r, t.id, Some(k)));
                    lx += lw + LINK_GAP;
                }
                // × while the stack is hovered.
                if expanded {
                    let close = Rect::new(card.x + card.w - 8.0 - 20.0, card.y + 8.0, 20.0, 20.0);
                    let on = hover == Some((t.id, None));
                    if on {
                        cx.scene.quad(
                            Quad::fill(close, theme::HOVER_STRONG.get().with_alpha(inside))
                                .rounded(4.0),
                        );
                    }
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::close_small(),
                        (close.x + 2.0, close.y + 2.0),
                        16.0,
                        inside * if on { 1.0 } else { 0.7 },
                    );
                    self.hits.push((close, t.id, None));
                }
            }
            cx.scene.pop_clip();
        }

        // How far past its frame it paints, and the area it left behind.
        let reach = painted.map_or(SHADOW * 2.0, |p| {
            [
                b.x - p.x,
                b.y - p.y,
                p.x + p.w - (b.x + b.w),
                p.y + p.h - (b.y + b.h),
            ]
            .into_iter()
            .fold(SHADOW * 2.0, f32::max)
        });
        let left_behind = match (self.painted, painted) {
            (Some(a), Some(p)) => Some(union(a, p)),
            (a, p) => a.or(p),
        };
        self.reach = reach.ceil();
        self.painted = painted;
        let size_now = self.shared.borrow().size;
        if moving || (size_now.0 - b.w).abs() > 0.5 || (size_now.1 - b.h).abs() > 0.5 {
            if let Some(r) = left_behind {
                cx.set_needs_display_in_at(r, now + FRAME);
            } else {
                cx.set_needs_display_at(now + FRAME);
            }
        } else if let Some(d) = due.filter(|_| !paused) {
            cx.set_needs_display_at(now + d);
        } else if !cx.is_window_focused() {
            // Counting resumes when the window comes back: look again soon.
            cx.set_needs_display_at(now + Duration::from_millis(500));
        }
        if self.toasts.is_empty() {
            // Gone: the workbench closes it, and the area is repainted.
            if let Some(r) = left_behind {
                cx.set_needs_display_in_at(r, now + FRAME);
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                let mut redraw = self.set_expanded(true);
                if let Event::MouseMoved { pos } = event {
                    let h = self.hit_at(*pos);
                    if h != self.hover {
                        self.hover = h;
                        redraw = true;
                    }
                    if let Some(w) = cx.window() {
                        w.set_cursor(if h.is_some_and(|(_, k)| k.is_some()) {
                            winit::window::CursorIcon::Pointer
                        } else {
                            winit::window::CursorIcon::Default
                        });
                    }
                }
                if redraw {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.swipe.is_none() {
                    self.hover = None;
                    if self.set_expanded(false) {
                        cx.set_needs_display();
                    }
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                match self.hit_at(*pos) {
                    Some((id, None)) => {
                        if let Some(t) = self.toast_mut(id) {
                            t.dismiss();
                        }
                        self.hover = None;
                    }
                    Some((id, Some(k))) => {
                        let key = self.toast_mut(id).map(|t| {
                            t.dismiss();
                            t.key.clone()
                        });
                        if let Some(key) = key {
                            self.store.borrow_mut().clicked.push((key, k));
                        }
                        self.hover = None;
                    }
                    None => {
                        if let Some(id) = self.toast_at(*pos) {
                            self.swipe = Some(Swipe {
                                id,
                                from: *pos,
                                at: Instant::now(),
                                across: None,
                                last: *pos,
                            });
                        }
                    }
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } => {
                let Some(sw) = self.swipe.as_mut() else {
                    return true;
                };
                sw.last = *pos;
                let (dx, dy) = (pos.0 - sw.from.0, pos.1 - sw.from.1);
                if sw.across.is_none() && (dx.abs() > 4.0 || dy.abs() > 4.0) {
                    sw.across = Some(dx.abs() >= dy.abs());
                }
                let (id, across) = (sw.id, sw.across);
                // Only right or down; the other ways, held back.
                let follow = |d: f32| if d >= 0.0 { d } else { -(-d).powf(0.5) };
                if let Some(t) = self.toast_mut(id) {
                    match across {
                        Some(true) => {
                            t.dx.value = follow(dx);
                            t.dx.target = t.dx.value;
                            t.dx.velocity = 0.0;
                        }
                        Some(false) => {
                            t.dy.value = follow(dy);
                            t.dy.target = t.dy.value;
                            t.dy.velocity = 0.0;
                        }
                        None => {}
                    }
                }
                cx.set_needs_display();
                true
            }
            Event::MouseUp { pos, .. } => {
                if let Some(sw) = self.swipe.take() {
                    let (dx, dy) = (pos.0 - sw.from.0, pos.1 - sw.from.1);
                    let ms = sw.at.elapsed().as_secs_f32() * 1000.0;
                    if let Some(t) = self.toast_mut(sw.id) {
                        let (d, size) = match sw.across {
                            Some(true) => (dx, WIDTH),
                            Some(false) => (dy, t.h),
                            None => (0.0, 0.0),
                        };
                        let fast = ms > 0.0 && d / ms >= FLICK;
                        if d >= SWIPE || (d > 4.0 && fast) {
                            t.swiped = true;
                            let s = if sw.across == Some(true) {
                                &mut t.dx
                            } else {
                                &mut t.dy
                            };
                            s.stiffness = SWIPE_STIFFNESS;
                            s.target = size + MARGIN + SHADOW;
                            t.alpha.stiffness = SWIPE_STIFFNESS;
                            t.dismiss();
                        } else {
                            t.dx.target = 0.0;
                            t.dy.target = 0.0;
                        }
                    }
                    if !contains(&cx.bounds(), *pos) {
                        self.hover = None;
                        self.set_expanded(false);
                    }
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Alert);
        if let Some(t) = self.toasts.iter().find(|t| !t.gone) {
            let label = if t.body.is_empty() {
                t.title.clone()
            } else {
                format!("{}: {}", t.title, t.body)
            };
            cx.node.set_label(label);
        }
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u64, level: Level, title: &str) -> Notification {
        Notification {
            id,
            level,
            title: title.into(),
            body: String::new(),
            time: 0,
            read: false,
            actions: Vec::new(),
            key: String::new(),
        }
    }

    /// A stack whose toasts are `h` tall, laid out.
    fn stack(notes: Vec<Notification>, h: f32) -> Stack {
        let shared: Rc<RefCell<Shared>> = Rc::default();
        shared.borrow_mut().incoming = notes;
        let mut s = Stack::new(shared, Rc::default());
        s.retarget();
        for t in &mut s.toasts {
            t.h = h;
            t.height = Spring::new(h, STIFFNESS);
            t.lift.value = -h;
        }
        s.retarget();
        s
    }

    fn settle(s: &mut Stack) {
        for _ in 0..200 {
            s.step(0.016, true);
            s.retarget();
        }
    }

    #[test]
    fn they_stack_newest_in_front_and_open_out_when_hovered() {
        let mut s = stack(
            (1..=4)
                .map(|i| note(i, Level::Info, &format!("n{i}")))
                .collect(),
            60.0,
        );
        settle(&mut s);
        let ids: Vec<u64> = s.toasts.iter().map(|t| t.id).collect();
        assert_eq!(ids, [4, 3, 2, 1], "newest first");
        let lifts: Vec<f32> = s.toasts.iter().map(|t| t.lift.value.round()).collect();
        assert_eq!(lifts, [0.0, 14.0, 28.0, 42.0]);
        let scales: Vec<f32> = s.toasts.iter().map(|t| t.scale.value.round()).collect();
        assert_eq!(scales[..3], [100.0, 95.0, 90.0]);
        assert!(s.toasts[3].alpha.value < 1.0, "a fourth waits, unseen");
        assert!(s.toasts[1].content.value < 1.0, "those behind show no text");
        assert_eq!(s.shared.borrow().size, (WIDTH, 60.0 + 2.0 * PEEK));

        s.set_expanded(true);
        s.retarget();
        settle(&mut s);
        let lifts: Vec<f32> = s.toasts.iter().map(|t| t.lift.value.round()).collect();
        assert_eq!(lifts[..3], [0.0, 74.0, 148.0]);
        assert_eq!(s.shared.borrow().size, (WIDTH, 3.0 * 60.0 + 2.0 * GAP));
        assert!(s.toasts[1].content.value > 99.0);
    }

    #[test]
    fn they_go_in_time_unless_paused_and_errors_stay_longer() {
        let mut s = stack(
            vec![
                note(1, Level::Error, "failed"),
                note(2, Level::Info, "done"),
            ],
            50.0,
        );
        // Paused (hovered): nothing goes.
        for _ in 0..600 {
            s.step(0.016, true);
        }
        assert_eq!(s.toasts.len(), 2);
        // 5 s: the info one has gone, the error not.
        for _ in 0..50 {
            s.step(0.1, false);
            s.retarget();
        }
        let ids: Vec<u64> = s.toasts.iter().map(|t| t.id).collect();
        assert_eq!(ids, [1]);
        for _ in 0..40 {
            s.step(0.1, false);
            s.retarget();
        }
        assert!(s.toasts.is_empty());
        assert!(s.shared.borrow().empty);
    }

    #[test]
    fn dismissing_all_and_long_bodies() {
        let mut s = stack(
            vec![note(1, Level::Info, "a"), note(2, Level::Info, "b")],
            50.0,
        );
        s.shared.borrow_mut().dismiss_all = true;
        s.retarget();
        assert!(s.toasts.iter().all(|t| t.gone));
        settle(&mut s);
        assert!(s.toasts.is_empty());
        let long = (0..10)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let cut = shortened(&long);
        assert_eq!(cut.lines().count(), BODY_LINES);
        assert!(cut.ends_with('…'));
        assert_eq!(shortened("short"), "short");
    }

    #[test]
    fn the_workbench_shows_each_notification_once() {
        let store: Rc<RefCell<Store>> = Rc::default();
        let mut t = Toasts::new(store.clone());
        store.borrow_mut().notify(Level::Info, "before", "", 0);
        let mut tree = WidgetTree::new();
        let area = Rect::new(0.0, 0.0, 1000.0, 700.0);
        // Off (tests): seen, not shown.
        t.run(&mut tree, area, false);
        assert!(t.overlay().is_none());
        t.enable();
        store.borrow_mut().notify(Level::Info, "Pushed", "", 0);
        t.run(&mut tree, area, false);
        let o = t.overlay().expect("shown");
        assert_eq!(t.shared.borrow().incoming.len(), 1, "only the new one");
        // While the Notifications window shows: none.
        store.borrow_mut().notify(Level::Info, "Fetched", "", 0);
        t.run(&mut tree, area, true);
        assert!(t.shared.borrow().dismiss_all);
        assert_eq!(t.shared.borrow().incoming.len(), 1);
        assert!(tree.is_overlay(o));
    }
}
