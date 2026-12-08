//! Toasts (D-1085, D-1086): short messages stacked at the bottom right of
//! an area as they arrive, moving as Sonner's do.
//!
//! - **Arriving:** a toast rises from below its place as it fades in;
//!   those already there move back, each narrower and dimmer than the one
//!   in front, 14 px of its top showing (at most three: more wait behind,
//!   unseen, for their turn).
//! - **Hovered:** the stack opens out into a column, 14 px apart, every
//!   toast whole; it closes again when the mouse leaves.
//! - **Going:** after [`motion::TOAST_LINGER`] (an error
//!   [`motion::TOAST_LINGER_ERROR`]), counted only while the stack isn't
//!   hovered and the window is in front; × (shown while hovered), a link
//!   clicked, or swiped right or down (45 px, or flicked) sends it at
//!   once. It drops back down as it fades; a swiped one carries on the
//!   way it was swiped. The others close up after it.
//!
//! A [`Toaster`] is the owner's side: [`Toaster::push`] a [`Toast`],
//! [`Toaster::run`] it each frame with the area to show over, and read
//! the links clicked with [`Toaster::take_clicked`].
//!
//! One overlay holds them all, sized to where they rest (the mouse goes
//! through everywhere else), anchored at the area's bottom right; they're
//! drawn past it as they move (`overdraw`). Every position, size, scale
//! and opacity is a spring ([`motion::SPRING_TOAST`]), so a change
//! mid-flight (a toast arriving as another goes) carries on without a
//! jump.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_render::{Icon, Quad, Rect, ShapedLine, SpanStyle};
use taffy::{Dimension, Size, Style};

use crate::anim::Spring;
use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, OverlayWindow, Placement, Widget,
    WidgetId, WidgetTree,
};
use crate::theme;
use crate::theme::motion;

/// A toast's width (Sonner's).
pub const WIDTH: f32 = 356.0;
/// From the area's right and bottom edges.
pub const MARGIN: f32 = 16.0;
/// Between toasts, opened out; and how much of each one behind shows.
const GAP: f32 = 14.0;
const PEEK: f32 = 14.0;
/// How many show at once, stacked (opened out, as many as fit).
const VISIBLE: usize = 3;
/// "+2 more" above the stack while some wait: its height, and its gap.
const PILL_H: f32 = 20.0;
const PILL_GAP: f32 = 6.0;
/// Each one behind is this much smaller (of 1) than the one in front.
const SHRINK: f32 = 0.05;
/// A swipe this far, or this fast (px a millisecond), sends it.
const SWIPE: f32 = 45.0;
const FLICK: f32 = 0.11;
/// Its shadow's reach.
const SHADOW: f32 = 16.0;
const RADIUS: f32 = 8.0;
/// Inside: top, right, bottom, left (the right leaves room for ×).
const PAD: (f32, f32, f32, f32) = (14.0, 32.0, 14.0, 16.0);
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 10.0;
const LINK_GAP: f32 = 16.0;
/// A body longer than this is cut (a tool's whole error output).
const BODY_LINES: usize = 6;
const BODY_CHARS: usize = 400;
/// Between frames while anything moves.
const FRAME: Duration = motion::FRAME;

/// How much a toast matters: its icon, and how long it stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Warning,
    Error,
}

impl ToastLevel {
    pub fn icon(self) -> &'static Icon {
        match self {
            ToastLevel::Info => crate::icons::status_info(),
            ToastLevel::Warning => crate::icons::status_warning(),
            ToastLevel::Error => crate::icons::status_error(),
        }
    }

    /// How long it shows (counted while the stack isn't hovered).
    pub fn linger(self) -> Duration {
        match self {
            ToastLevel::Error => motion::TOAST_LINGER_ERROR,
            _ => motion::TOAST_LINGER,
        }
    }
}

/// A toast to show: its id (the owner's, unique among those it shows;
/// a link clicked names it), level, title, text under it and links.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub level: ToastLevel,
    pub title: String,
    pub body: String,
    pub actions: Vec<String>,
}

impl Toast {
    pub fn new(id: u64, level: ToastLevel, title: impl Into<String>) -> Self {
        Self {
            id,
            level,
            title: title.into(),
            body: String::new(),
            actions: Vec::new(),
        }
    }

    /// Text under the title (cut at 6 lines or 400 characters).
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// A link under the text; clicking it sends the toast and is read
    /// with [`Toaster::take_clicked`].
    pub fn action(mut self, title: impl Into<String>) -> Self {
        self.actions.push(title.into());
        self
    }
}

/// What the owner and the stack share.
#[derive(Default)]
struct Shared {
    /// Pushed since the stack last drew, oldest first.
    incoming: Vec<Toast>,
    /// Every toast to go.
    dismiss_all: bool,
    /// Something changed since the owner last ran: repaint.
    dirty: bool,
    /// Links clicked: the toast and the link's place.
    clicked: Vec<(u64, usize)>,
    /// The size the overlay should be: where the toasts rest.
    size: (f32, f32),
    /// The area they show over (window px), drawn within; and how tall
    /// the stack may grow in it (`None`: no limit).
    area: Option<Rect>,
    room: Option<f32>,
    /// Nothing showing or going: the overlay can close.
    empty: bool,
}

/// The owner's side of a stack of toasts: what to show, and the overlay
/// while there's one.
#[derive(Default)]
pub struct Toaster {
    shared: Rc<RefCell<Shared>>,
    overlay: Option<WidgetId>,
}

impl Toaster {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show `toast` (shown on the next [`Toaster::run`]); one with the id
    /// of one showing is left out.
    pub fn push(&self, toast: Toast) {
        let mut s = self.shared.borrow_mut();
        s.incoming.push(toast);
        s.empty = false;
        s.dirty = true;
    }

    /// Send every toast (the place that lists them all opened).
    pub fn dismiss_all(&self) {
        let mut s = self.shared.borrow_mut();
        if self.overlay.is_some() || !s.incoming.is_empty() {
            s.dismiss_all = true;
            s.dirty = true;
        }
    }

    /// The links clicked since last asked: each its toast's id and the
    /// link's place among its actions.
    pub fn take_clicked(&self) -> Vec<(u64, usize)> {
        std::mem::take(&mut self.shared.borrow_mut().clicked)
    }

    /// Pushed but not yet taken in by the stack.
    pub fn pending(&self) -> usize {
        self.shared.borrow().incoming.len()
    }

    /// The overlay, while toasts show.
    pub fn overlay(&self) -> Option<WidgetId> {
        self.overlay
    }

    /// Each frame: the overlay opened for toasts pushed, placed at
    /// `area`'s bottom right ([`MARGIN`] in), and closed once they've all
    /// gone.
    pub fn run(&mut self, tree: &mut WidgetTree, area: Rect) {
        let changed = {
            let mut s = self.shared.borrow_mut();
            s.area = Some(area);
            s.room = Some((area.h - 2.0 * MARGIN).max(0.0));
            std::mem::take(&mut s.dirty)
        };
        if self.overlay.is_none() {
            let mut s = self.shared.borrow_mut();
            if s.incoming.is_empty() {
                s.dismiss_all = false;
                return;
            }
            drop(s);
            let stack = Stack::new(self.shared.clone());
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

/// A toast in the stack, moving.
struct Card {
    toast: Toast,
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

impl Card {
    fn new(mut toast: Toast) -> Self {
        let left = toast.level.linger();
        toast.body = shortened(&toast.body);
        let spring = |v: f32| motion::SPRING_TOAST.spring(v);
        Self {
            toast,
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

    fn id(&self) -> u64 {
        self.toast.id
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

    /// Send it: fading as it moves down `drop` (with the spring the
    /// others close up with, so at their pace).
    fn dismiss(&mut self, drop: f32) {
        if self.gone {
            return;
        }
        self.gone = true;
        self.alpha.target = 0.0;
        self.lift.target -= drop;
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
}

/// The toasts' overlay.
struct Stack {
    shared: Rc<RefCell<Shared>>,
    /// Newest first.
    cards: Vec<Card>,
    expanded: bool,
    /// Each toast's card as last drawn (window px), for the mouse.
    rects: Vec<(u64, Rect)>,
    /// Each × and link as last drawn: its toast, and the link's place
    /// (`None`: the ×).
    hits: Vec<(Rect, u64, Option<usize>)>,
    hover: Option<(u64, Option<usize>)>,
    swipe: Option<Swipe>,
    last_frame: Option<Instant>,
    /// The last frame asked for the next to move things: this one moves
    /// them the time between; else it's the first after a rest (a hover,
    /// a toast arriving) and moves them one frame's worth, not the rest's.
    animating: bool,
    /// "+N more": how many wait, where it rests and its opacity (×100).
    more: usize,
    pill_lift: Spring,
    pill_alpha: Spring,
    /// What it painted last frame, beyond its frame (for `overdraw`), and
    /// where (window px, to repaint as it moves away).
    reach: f32,
    painted: Option<Rect>,
}

impl Stack {
    fn new(shared: Rc<RefCell<Shared>>) -> Self {
        Self {
            shared,
            cards: Vec::new(),
            expanded: false,
            rects: Vec::new(),
            hits: Vec::new(),
            hover: None,
            swipe: None,
            last_frame: None,
            animating: false,
            more: 0,
            pill_lift: motion::SPRING_TOAST.spring(0.0),
            pill_alpha: motion::SPRING_TOAST.spring(0.0),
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
        for c in &mut self.cards {
            if c.laid.as_ref().is_none_or(|(s, _)| *s != scale) {
                let laid = Self::lay(text, scale, &c.toast);
                let first = c.h == 0.0;
                c.h = laid.h;
                c.laid = Some((scale, laid));
                if first {
                    // From just below its place, where it rises from.
                    c.height.value = c.h;
                    c.height.target = c.h;
                    c.lift.value = -c.h;
                }
            }
        }
    }

    /// The newly arrived taken in, and every toast's place, size and
    /// opacity as they should be now.
    fn retarget(&mut self) {
        let (incoming, all, room) = {
            let mut shared = self.shared.borrow_mut();
            (
                std::mem::take(&mut shared.incoming),
                std::mem::take(&mut shared.dismiss_all),
                shared.room,
            )
        };
        for t in incoming {
            if !self.cards.iter().any(|c| c.id() == t.id) {
                self.cards.insert(0, Card::new(t));
            }
        }
        if all {
            // Down out of the area together.
            for c in &mut self.cards {
                let drop = c.lift.target + c.h + MARGIN;
                c.dismiss(drop);
            }
        }
        let heights: Vec<f32> = self.cards.iter().filter(|c| !c.gone).map(|c| c.h).collect();
        let front_h = heights.first().copied().unwrap_or(0.0);
        let shown = if self.expanded {
            fits(&heights, room)
        } else {
            heights.len().min(VISIBLE)
        };
        let hidden = heights.len() - shown;
        // Opened out: where the next one's bottom goes, the last shown
        // one's (those that don't fit wait behind it); the top of those
        // shown.
        let mut below = 0.0;
        let mut last = 0.0;
        let mut top = 0.0;
        for (i, c) in self.cards.iter_mut().filter(|c| !c.gone).enumerate() {
            let visible = i < shown;
            if self.expanded {
                if visible {
                    last = below;
                }
                c.lift.target = last;
                c.scale.target = 100.0;
                c.height.target = c.h;
                c.content.target = 100.0;
                if visible {
                    top = below + c.h;
                    below += c.h + GAP;
                }
            } else {
                // Those waiting, behind the last shown.
                let k = i.min(VISIBLE - 1);
                c.lift.target = k as f32 * PEEK;
                c.scale.target = 100.0 * (1.0 - SHRINK * k as f32);
                c.height.target = if i == 0 { c.h } else { front_h };
                c.content.target = if i == 0 { 100.0 } else { 0.0 };
                if visible {
                    top = front_h + k as f32 * PEEK;
                }
            }
            c.alpha.target = if visible { 100.0 } else { 0.0 };
            // One going to wait fades before it's seen over the others.
            c.alpha.stiffness = if visible {
                motion::SPRING_TOAST.stiffness
            } else {
                motion::SPRING_SWIPE.stiffness
            };
        }
        self.pill_lift.target = top + PILL_GAP;
        self.pill_alpha.target = if hidden > 0 { 100.0 } else { 0.0 };
        if hidden > 0 {
            self.more = hidden;
        }
        let mut shared = self.shared.borrow_mut();
        // Its width while any card is on screen, going ones too: the
        // owner places it by its right edge, so its left (where the cards
        // are drawn from) would jump right with the last one going.
        shared.size = match (shown, hidden) {
            _ if self.cards.is_empty() => (0.0, 0.0),
            (0, _) => (WIDTH, 0.0),
            (_, 0) => (WIDTH, top),
            _ => (WIDTH, top + PILL_GAP + PILL_H),
        };
        shared.empty = self.cards.is_empty();
    }

    /// Send toast `id`, down as the others close up: the front one out
    /// of the area, one behind it as far as those it leaves move.
    fn dismiss(&mut self, id: u64) {
        let front = self.cards.iter().find(|c| !c.gone).map(Card::id);
        let expanded = self.expanded;
        let Some(c) = self.card_mut(id) else { return };
        let drop = if c.swiped {
            0.0
        } else if front == Some(id) {
            c.lift.target + c.h + MARGIN
        } else if expanded {
            c.h + GAP
        } else {
            PEEK
        };
        c.dismiss(drop);
    }

    /// Time passing: the springs moved, the timers counted down (not
    /// while `paused`), the gone dropped once faded. Whether anything
    /// still moves, and when the next toast is due to go.
    /// `dt` is the time that passed, `moved` how far the springs go.
    fn step(&mut self, dt: f32, moved: f32, paused: bool) -> (bool, Option<Duration>) {
        // A snapshot draws only the frame it takes: shown settled (but
        // moving when its frames are recorded).
        let instant = motion::instant()
            || (std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_some()
                && std::env::var_os("OXIDE_SNAPSHOT_FRAMES").is_none());
        let mut moving = false;
        let mut due: Option<Duration> = None;
        let spent = Duration::from_secs_f32(dt);
        let mut expired = Vec::new();
        for (i, c) in self.cards.iter_mut().filter(|c| !c.gone).enumerate() {
            // Only those showing count down.
            if i < VISIBLE && !paused {
                c.left = c.left.saturating_sub(spent);
                if c.left.is_zero() {
                    expired.push(c.id());
                    continue;
                }
            }
            if i < VISIBLE {
                due = Some(due.map_or(c.left, |d| d.min(c.left)));
            }
        }
        for id in expired {
            self.dismiss(id);
        }
        let pill = [&mut self.pill_lift, &mut self.pill_alpha];
        for s in self.cards.iter_mut().flat_map(|c| c.springs()).chain(pill) {
            if instant {
                s.value = s.target;
                s.velocity = 0.0;
            } else {
                // The spring takes at most 0.1 s a step: a late frame
                // still moves it all the time that passed.
                let mut left = moved.min(1.0);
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
        let before = self.cards.len();
        self.cards
            .retain(|c| !(c.gone && (c.alpha.value < 1.0 || instant)));
        if self.cards.len() != before {
            moving = true;
        }
        (moving, due)
    }

    /// The toast whose card is at `pos`, front-most first.
    fn toast_at(&self, pos: (f32, f32)) -> Option<u64> {
        // Drawn back to front: the last drawn is in front.
        self.rects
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

    fn card_mut(&mut self, id: u64) -> Option<&mut Card> {
        self.cards.iter_mut().find(|c| c.id() == id)
    }

    fn set_expanded(&mut self, on: bool) -> bool {
        if self.expanded == on {
            return false;
        }
        self.expanded = on;
        true
    }
}

/// How many toasts of `heights` (front first) fit opened out in `room`:
/// all, or as many as leave room for "+N more" (at least one).
fn fits(heights: &[f32], room: Option<f32>) -> usize {
    let n = heights.len();
    let Some(room) = room else { return n };
    let all: f32 = heights.iter().sum::<f32>() + GAP * n.saturating_sub(1) as f32;
    if all <= room {
        return n;
    }
    let mut used = PILL_H + PILL_GAP - GAP;
    let mut k = 0;
    for h in heights {
        if k > 0 && used + GAP + h > room {
            break;
        }
        used += GAP + h;
        k += 1;
    }
    k.min(n)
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
        let moved = if self.animating {
            dt
        } else {
            dt.min(FRAME.as_secs_f32())
        };
        let (moving, due) = self.step(dt, moved, paused);
        self.animating = moving;
        self.retarget();

        let b = cx.bounds();
        let snap = |v: f32| (v * s).round() / s;
        let mut painted: Option<Rect> = None;
        self.rects.clear();
        self.hits.clear();
        let hover = self.hover;
        let expanded = self.expanded;
        // Within the area: one going leaves it at the bottom.
        let area = self.shared.borrow().area;
        if let Some(a) = area {
            cx.scene.push_clip(a);
        }
        // "+N more", above the stack.
        let pa = (self.pill_alpha.value / 100.0).clamp(0.0, 1.0);
        if pa > 0.004 && self.more > 0 {
            let text = crate::i18n::tr_plural("+{n} more", "+{n} more", self.more as u64);
            let line = cx
                .text
                .shape_line(&text, &[], theme::UI_TEXT_DIM.get(), &ui_style(11.0), s);
            let w = line.width / s + 16.0;
            let pill = Rect::new(
                snap(b.x + (WIDTH - w) / 2.0),
                snap(b.y + b.h - self.pill_lift.value - PILL_H),
                snap(w),
                PILL_H,
            );
            cx.scene.push_group(pill, pa, (0.0, 0.0));
            cx.scene.quad(
                Quad::fill(pill, theme::POPUP.get())
                    .rounded(PILL_H / 2.0)
                    .border(1.0, theme::POPUP_BORDER.get()),
            );
            cx.text.paint_line_with_opacity(
                cx.scene,
                &line,
                (
                    pill.x + 8.0,
                    snap(pill.y + (PILL_H - line.height / s) / 2.0),
                ),
                1.0,
            );
            cx.scene.pop_group();
            painted = Some(pill);
        }
        // Back to front, each over those behind (its own layer: text and
        // all); one fading as one image.
        for c in self.cards.iter().rev() {
            let alpha = (c.alpha.value / 100.0).clamp(0.0, 1.0);
            if alpha <= 0.004 {
                continue;
            }
            let k = (c.scale.value / 100.0).clamp(0.5, 1.0);
            let height = c.height.value.max(1.0);
            let (w, h) = (WIDTH * k, height * k);
            let bottom = b.y + b.h - c.lift.value + c.dy.value - height * (1.0 - k) / 2.0;
            let card = Rect::new(
                snap(b.x + (WIDTH - w) / 2.0 + c.dx.value),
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
            if !c.gone {
                self.rects.push((c.id(), card));
            }
            let grouped = alpha < 0.999;
            if grouped {
                cx.scene.push_group(reach, alpha, (0.0, 0.0));
            } else {
                cx.scene.push_layer();
            }
            'card: {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(card.x, card.y + 4.0, card.w, card.h),
                        theme::SHADOW.get().with_alpha(theme::SHADOW.get().a * 0.8),
                    )
                    .rounded(RADIUS)
                    .blur(12.0),
                );
                let bg = theme::POPUP.get();
                let border = theme::POPUP_BORDER.get();
                cx.scene
                    .quad(Quad::fill(card, bg).rounded(RADIUS).border(1.0, border));
                let inside = (c.content.value / 100.0).clamp(0.0, 1.0);
                let Some((_, laid)) = c.laid.as_ref() else {
                    break 'card;
                };
                if inside <= 0.004 {
                    break 'card;
                }
                cx.scene.push_clip(card);
                let x = card.x + PAD.3;
                let top = card.y + PAD.0;
                cx.text.paint_icon(
                    cx.scene,
                    c.toast.level.icon(),
                    (x, snap(top + 1.0)),
                    ICON,
                    inside,
                );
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
                if !c.gone {
                    let ly = card.y + laid.h - PAD.2 - 16.0;
                    let mut lx = tx;
                    for (k, l) in laid.links.iter().enumerate() {
                        let lw = l.width / s;
                        let r = Rect::new(lx, ly - 2.0, lw, 20.0);
                        cx.text
                            .paint_line_with_opacity(cx.scene, l, (lx, snap(ly)), inside);
                        if hover == Some((c.id(), Some(k))) {
                            cx.scene.quad(Quad::fill(
                                Rect::new(lx, snap(ly + 16.0), lw, 1.0),
                                theme::LINK.get().with_alpha(inside),
                            ));
                        }
                        self.hits.push((r, c.id(), Some(k)));
                        lx += lw + LINK_GAP;
                    }
                    // × while the stack is hovered.
                    if expanded {
                        let close =
                            Rect::new(card.x + card.w - 8.0 - 20.0, card.y + 8.0, 20.0, 20.0);
                        // As a tab's (IntelliJ's `closeSmall`; hovered,
                        // its circled variant), at the button's size.
                        let icon = if hover == Some((c.id(), None)) {
                            crate::icons::close_small_hovered()
                        } else {
                            crate::icons::close_small()
                        };
                        cx.text.paint_icon(
                            cx.scene,
                            icon,
                            (snap(close.x), snap(close.y)),
                            close.w,
                            inside,
                        );
                        self.hits.push((close, c.id(), None));
                    }
                }
                cx.scene.pop_clip();
            }
            if grouped {
                cx.scene.pop_group();
            }
        }
        if area.is_some() {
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
        if self.cards.is_empty() {
            // Gone: the owner closes it, and the area is repainted.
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
                        self.dismiss(id);
                        self.hover = None;
                    }
                    Some((id, Some(k))) => {
                        self.dismiss(id);
                        self.shared.borrow_mut().clicked.push((id, k));
                        self.hover = None;
                    }
                    None => {
                        if let Some(id) = self.toast_at(*pos) {
                            self.swipe = Some(Swipe {
                                id,
                                from: *pos,
                                at: Instant::now(),
                                across: None,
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
                let (dx, dy) = (pos.0 - sw.from.0, pos.1 - sw.from.1);
                if sw.across.is_none() && (dx.abs() > 4.0 || dy.abs() > 4.0) {
                    sw.across = Some(dx.abs() >= dy.abs());
                }
                let (id, across) = (sw.id, sw.across);
                // Only right or down; the other ways, held back.
                let follow = |d: f32| if d >= 0.0 { d } else { -(-d).powf(0.5) };
                if let Some(c) = self.card_mut(id) {
                    match across {
                        Some(true) => {
                            c.dx.value = follow(dx);
                            c.dx.target = c.dx.value;
                            c.dx.velocity = 0.0;
                        }
                        Some(false) => {
                            c.dy.value = follow(dy);
                            c.dy.target = c.dy.value;
                            c.dy.velocity = 0.0;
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
                    if let Some(c) = self.card_mut(sw.id) {
                        let (d, size) = match sw.across {
                            Some(true) => (dx, WIDTH),
                            Some(false) => (dy, c.h),
                            None => (0.0, 0.0),
                        };
                        let fast = ms > 0.0 && d / ms >= FLICK;
                        if d >= SWIPE || (d > 4.0 && fast) {
                            c.swiped = true;
                            let stiffness = motion::SPRING_SWIPE.stiffness;
                            let s = if sw.across == Some(true) {
                                &mut c.dx
                            } else {
                                &mut c.dy
                            };
                            s.stiffness = stiffness;
                            s.target = size + MARGIN + SHADOW;
                            c.alpha.stiffness = stiffness;
                        } else {
                            c.dx.target = 0.0;
                            c.dy.target = 0.0;
                        }
                    }
                    if self.card_mut(sw.id).is_some_and(|c| c.swiped) {
                        self.dismiss(sw.id);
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
        if let Some(c) = self.cards.iter().find(|c| !c.gone) {
            let t = &c.toast;
            let label = if t.body.is_empty() {
                t.title.clone()
            } else {
                format!("{}: {}", t.title, t.body)
            };
            cx.node.set_label(label);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stack of `toasts`, each `h` tall, laid out.
    fn stack(toasts: Vec<Toast>, h: f32) -> Stack {
        let shared: Rc<RefCell<Shared>> = Rc::default();
        shared.borrow_mut().incoming = toasts;
        let mut s = Stack::new(shared);
        s.retarget();
        for c in &mut s.cards {
            c.h = h;
            c.height = motion::SPRING_TOAST.spring(h);
            c.lift.value = -h;
        }
        s.retarget();
        s
    }

    fn settle(s: &mut Stack) {
        for _ in 0..200 {
            s.step(0.016, 0.016, true);
            s.retarget();
        }
    }

    #[test]
    fn they_stack_newest_in_front_and_open_out_when_hovered() {
        let mut s = stack(
            (1..=4)
                .map(|i| Toast::new(i, ToastLevel::Info, format!("n{i}")))
                .collect(),
            60.0,
        );
        settle(&mut s);
        let ids: Vec<u64> = s.cards.iter().map(Card::id).collect();
        assert_eq!(ids, [4, 3, 2, 1], "newest first");
        let lifts: Vec<f32> = s.cards.iter().map(|c| c.lift.value.round()).collect();
        assert_eq!(
            lifts,
            [0.0, 14.0, 28.0, 28.0],
            "a fourth waits behind the third"
        );
        let scales: Vec<f32> = s.cards.iter().map(|c| c.scale.value.round()).collect();
        assert_eq!(scales[..3], [100.0, 95.0, 90.0]);
        assert!(s.cards[3].alpha.value < 1.0, "a fourth waits, unseen");
        assert!(s.cards[1].content.value < 1.0, "those behind show no text");
        // "+1 more" above them.
        assert_eq!(s.more, 1);
        assert!(s.pill_alpha.value > 99.0);
        assert_eq!(s.pill_lift.value.round(), 60.0 + 2.0 * PEEK + PILL_GAP);
        assert_eq!(
            s.shared.borrow().size,
            (WIDTH, 60.0 + 2.0 * PEEK + PILL_GAP + PILL_H)
        );

        // Opened out: all of them, room enough.
        s.set_expanded(true);
        s.retarget();
        settle(&mut s);
        let lifts: Vec<f32> = s.cards.iter().map(|c| c.lift.value.round()).collect();
        assert_eq!(lifts, [0.0, 74.0, 148.0, 222.0]);
        assert_eq!(s.shared.borrow().size, (WIDTH, 4.0 * 60.0 + 3.0 * GAP));
        assert!(s.cards[1].content.value > 99.0);
        assert!(s.pill_alpha.value < 1.0, "none wait");

        // Room for two: two, and "+2 more".
        s.shared.borrow_mut().room = Some(200.0);
        s.retarget();
        settle(&mut s);
        let shown = s.cards.iter().filter(|c| c.alpha.value > 99.0).count();
        assert_eq!(shown, 2);
        assert_eq!(s.more, 2);
        assert_eq!(
            s.shared.borrow().size,
            (WIDTH, 2.0 * 60.0 + GAP + PILL_GAP + PILL_H)
        );
    }

    /// One going moves down with the spring the others close up with:
    /// the front one out of the area, one behind as far as they move.
    #[test]
    fn one_going_moves_down_as_the_others_close_up() {
        let mut s = stack(
            (1..=3)
                .map(|i| Toast::new(i, ToastLevel::Info, format!("n{i}")))
                .collect(),
            60.0,
        );
        s.set_expanded(true);
        s.retarget();
        settle(&mut s);
        // The middle one (lift 74): down 74, as the one above it.
        s.dismiss(2);
        s.retarget();
        let target = |s: &Stack, id| s.cards.iter().find(|c| c.id() == id).unwrap().lift.target;
        assert_eq!(target(&s, 2), 0.0);
        assert_eq!(target(&s, 1), 74.0);
        // The front one: out of the area, below it.
        s.dismiss(3);
        s.retarget();
        assert_eq!(target(&s, 3), -(60.0 + MARGIN));
        assert_eq!(target(&s, 1), 0.0);
        // The last one going: the stack keeps its width while it fades.
        s.dismiss(1);
        s.retarget();
        assert_eq!(s.shared.borrow().size.0, WIDTH);
        settle(&mut s);
        assert!(s.cards.is_empty());
        assert_eq!(s.shared.borrow().size, (0.0, 0.0));
    }

    #[test]
    fn they_go_in_time_unless_paused_and_errors_stay_longer() {
        let mut s = stack(
            vec![
                Toast::new(1, ToastLevel::Error, "failed"),
                Toast::new(2, ToastLevel::Info, "done"),
            ],
            50.0,
        );
        // Paused (hovered): nothing goes.
        for _ in 0..600 {
            s.step(0.016, 0.016, true);
        }
        assert_eq!(s.cards.len(), 2);
        // 5 s: the info one has gone, the error not.
        for _ in 0..50 {
            s.step(0.1, 0.1, false);
            s.retarget();
        }
        let ids: Vec<u64> = s.cards.iter().map(Card::id).collect();
        assert_eq!(ids, [1]);
        for _ in 0..40 {
            s.step(0.1, 0.1, false);
            s.retarget();
        }
        assert!(s.cards.is_empty());
        assert!(s.shared.borrow().empty);
    }

    #[test]
    fn dismissing_all_and_long_bodies() {
        let mut s = stack(
            vec![
                Toast::new(1, ToastLevel::Info, "a"),
                Toast::new(2, ToastLevel::Info, "b"),
            ],
            50.0,
        );
        s.shared.borrow_mut().dismiss_all = true;
        s.retarget();
        assert!(s.cards.iter().all(|c| c.gone));
        settle(&mut s);
        assert!(s.cards.is_empty());
        let long = (0..10)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let cut = shortened(&long);
        assert_eq!(cut.lines().count(), BODY_LINES);
        assert!(cut.ends_with('…'));
        assert_eq!(shortened("short"), "short");
    }

    /// The overlay opens for a toast pushed and closes once they've gone;
    /// one with a showing one's id is left out.
    #[test]
    fn the_overlay_opens_and_closes_with_its_toasts() {
        let mut t = Toaster::new();
        let mut tree = WidgetTree::new();
        let area = Rect::new(0.0, 0.0, 1000.0, 700.0);
        t.run(&mut tree, area);
        assert!(t.overlay().is_none(), "nothing to show");
        t.dismiss_all();
        assert!(!t.shared.borrow().dismiss_all, "nothing to dismiss");
        t.push(Toast::new(1, ToastLevel::Info, "Pushed"));
        t.run(&mut tree, area);
        let o = t.overlay().expect("shown");
        assert!(tree.is_overlay(o));
        // (A stack of its own, drawn without a window.)
        let mut s = Stack::new(t.shared.clone());
        s.retarget();
        t.push(Toast::new(1, ToastLevel::Info, "Pushed again"));
        s.retarget();
        assert_eq!(s.cards.len(), 1, "the same id once");
        // All gone: closed.
        t.shared.borrow_mut().empty = true;
        t.run(&mut tree, area);
        assert!(t.overlay().is_none());
        assert!(!tree.is_overlay(o));
    }
}
