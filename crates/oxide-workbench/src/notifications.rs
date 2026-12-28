//! The Notifications tool window (D-326), as OpenIDEA's: at the top of the
//! right stripe, its bell badged with how many are unread; a list, newest
//! first, of what the IDE told you: each its level's icon, its title (bold)
//! with the time at the right, its text under it, and × to remove it;
//! separated by hairlines; "No notifications" when there are none. Clear
//! All in its header. Opening it marks them all read.
//!
//! What's listed comes from the workbench's notices (the status bar's
//! message, D-076 and on): each new one is kept here as it shows, its
//! level from its words ("failed", "Can't"… an error). They last while the
//! IDE is open (as OpenIDEA's), at most 200.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect, ShapedLine, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, Style};
use oxide_ui::kit::widgets::{Panel, scroll_view, ui_style};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};

use crate::{Anchor, ToolControl, ToolWindow};

/// Its toggle and Clear All.
pub const CLEAR_ALL: Action = Action::new("notifications.clearAll");
pub const ID: &str = "notifications";
const MAX: usize = 200;

const SEPARATOR: oxide_ui::theme::Token = oxide_ui::theme::SEPARATOR;
const TITLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const BODY: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_DIM;
const TIME: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const EMPTY: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER_STRONG;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    fn icon(self) -> &'static Icon {
        match self {
            Level::Info => oxide_ui::icons::status_info(),
            Level::Warning => oxide_ui::icons::status_warning(),
            Level::Error => oxide_ui::icons::status_error(),
        }
    }

    /// A notice's level, from its words.
    pub fn of(text: &str) -> Level {
        let t = text.to_lowercase();
        const ERRORS: [&str; 8] = [
            "failed",
            "can't",
            "cannot",
            "couldn't",
            "could not",
            "error",
            "not found",
            "stopped:",
        ];
        const WARNINGS: [&str; 4] = ["warning", "conflict", "not yet", "isn't"];
        if ERRORS.iter().any(|w| t.contains(w)) {
            Level::Error
        } else if WARNINGS.iter().any(|w| t.contains(w)) {
            Level::Warning
        } else {
            Level::Info
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub id: u64,
    pub level: Level,
    pub title: String,
    pub body: String,
    /// When (seconds since the epoch, local time shown).
    pub time: i64,
    pub read: bool,
    /// Links under its text (S15: Update Project's View Commits), and
    /// what they're for (the workbench's key: which notice it is).
    pub actions: Vec<String>,
    pub key: String,
}

/// The notifications, newest first.
#[derive(Default)]
pub struct Store {
    pub items: Vec<Notification>,
    next: u64,
    /// Bumped on every change (the list redraws).
    pub version: u64,
    /// Links clicked: the notification's key and the link's place.
    pub clicked: Vec<(String, usize)>,
}

impl Store {
    /// Keep `title` (and `body`), unread, first.
    pub fn notify(&mut self, level: Level, title: &str, body: &str, time: i64) {
        self.notify_with(level, title, body, time, "", Vec::new());
    }

    /// [`notify`](Self::notify) with links under the text, clicks on them
    /// queued with `key` (`clicked`).
    pub fn notify_with(
        &mut self,
        level: Level,
        title: &str,
        body: &str,
        time: i64,
        key: &str,
        actions: Vec<String>,
    ) {
        // Its sound (S21), as its level says.
        crate::sounds::event(match level {
            Level::Error => crate::sounds::SoundEvent::NotificationError,
            Level::Warning => crate::sounds::SoundEvent::NotificationWarning,
            Level::Info => crate::sounds::SoundEvent::NotificationInfo,
        });
        self.next += 1;
        self.items.insert(
            0,
            Notification {
                id: self.next,
                level,
                title: title.to_string(),
                body: body.to_string(),
                time,
                read: false,
                actions,
                key: key.to_string(),
            },
        );
        self.items.truncate(MAX);
        self.version += 1;
    }

    pub fn unread(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }

    pub fn mark_all_read(&mut self) -> bool {
        let any = self.items.iter().any(|n| !n.read);
        for n in &mut self.items {
            n.read = true;
        }
        if any {
            self.version += 1;
        }
        any
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|n| n.id != id);
        self.version += 1;
    }

    /// Take away those of `key`: what they asked has its answer.
    pub fn withdraw(&mut self, key: &str) {
        let before = self.items.len();
        self.items.retain(|n| n.key != key);
        if self.items.len() != before {
            self.version += 1;
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.version += 1;
    }
}

/// "14:05", local time (OpenIDEA's `HH:mm`).
fn clock(time: i64) -> String {
    let local = time + i64::from(oxide_ui::local_utc_offset());
    let m = local.div_euclid(60).rem_euclid(60 * 24);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// A notice as a title and its text (OpenIDEA's "Pull failed" over git's
/// message): its first line the title, the rest the text; a long first
/// line split after a short lead ("Pull failed: There is no tracking…").
fn split(n: &str) -> (String, String) {
    let (first, rest) = n.split_once('\n').unwrap_or((n, ""));
    let (first, rest) = (first.trim(), rest.trim());
    if let Some((lead, tail)) = first.split_once(": ")
        && lead.chars().count() <= 40
        && tail.chars().count() >= 24
    {
        let body = if rest.is_empty() {
            tail.trim().to_string()
        } else {
            format!("{}\n{rest}", tail.trim())
        };
        return (lead.trim().to_string(), body);
    }
    (first.to_string(), rest.to_string())
}

/// The list (OpenIDEA's rows).
struct List {
    store: Rc<RefCell<Store>>,
    /// Each row's rect and its × (from the list's top left), for clicks.
    rows: Vec<(u64, Rect, Rect)>,
    /// Each link's rect (from the list's top left), its notification's key
    /// and its place.
    links: Vec<(Rect, String, usize)>,
    hover_close: Option<u64>,
    width: f32,
}

const PAD: (f32, f32, f32, f32) = (14.0, 34.0, 14.0, 14.0); // top, right, bottom, left
const ICON: f32 = 16.0;
const GAP: f32 = 10.0;

struct Laid {
    title: ShapedLine,
    time: ShapedLine,
    body: Option<ShapedLine>,
    links: Vec<ShapedLine>,
    h: f32,
}

/// The gap between links.
const LINK_GAP: f32 = 16.0;

impl List {
    fn lay(
        &self,
        text: &mut oxide_render::TextSystem,
        scale: f32,
        w: f32,
        n: &Notification,
    ) -> Laid {
        let inner = (w - PAD.3 - ICON - GAP - PAD.1).max(60.0);
        let time = text.shape_line(&clock(n.time), &[], TIME.get(), &ui_style(12.0), scale);
        let style = oxide_render::TextStyle {
            weight: 600.0,
            ..ui_style(13.0)
        };
        let title = text.shape_block(
            &n.title,
            &[] as &[(Range<usize>, SpanStyle)],
            TITLE.get(),
            &style,
            scale,
            (inner - time.width / scale - 8.0).max(40.0),
        );
        let body = (!n.body.trim().is_empty()).then(|| {
            text.shape_block(
                &n.body,
                &[] as &[(Range<usize>, SpanStyle)],
                BODY.get(),
                &ui_style(13.0),
                scale,
                inner,
            )
        });
        let links: Vec<ShapedLine> = n
            .actions
            .iter()
            .map(|a| text.shape_line(a, &[], oxide_ui::theme::LINK.get(), &ui_style(13.0), scale))
            .collect();
        let h = PAD.0
            + (title.height / scale).max(16.0)
            + body.as_ref().map_or(0.0, |b| 4.0 + b.height / scale)
            + if links.is_empty() { 0.0 } else { 8.0 + 16.0 }
            + PAD.2;
        Laid {
            title,
            time,
            body,
            links,
            h,
        }
    }
}

impl Widget for List {
    /// The pointing hand over a link.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let (x, y) = (pos.0 - frame.x, pos.1 - frame.y);
        self.links
            .iter()
            .any(|(r, ..)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .then_some(winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut oxide_ui::kit::MeasureCx, w: Option<f32>) -> (f32, f32) {
        let w = w.unwrap_or(320.0);
        self.width = w;
        let store = self.store.borrow();
        if store.items.is_empty() {
            return (w, 120.0);
        }
        let h = store
            .items
            .iter()
            .map(|n| self.lay(cx.text, cx.scale, w, n).h + 1.0)
            .sum();
        (w, h)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let store = self.store.clone();
        let store = store.borrow();
        self.rows.clear();
        self.links.clear();
        if store.items.is_empty() {
            let l = cx
                .text
                .shape_line("No notifications", &[], EMPTY.get(), &ui_style(13.0), s);
            cx.text.paint_line(
                cx.scene,
                &l,
                (
                    b.x + (b.w - l.width / s) / 2.0,
                    b.y + (b.h - l.height / s) / 2.0,
                ),
            );
            return;
        }
        let clip = cx.scene.current_clip();
        let mut y = b.y;
        let snap = |v: f32| (v * s).round() / s;
        for (i, n) in store.items.iter().enumerate() {
            let laid = self.lay(cx.text, s, b.w, n);
            let row = Rect::new(b.x, y, b.w, laid.h);
            let close = Rect::new(b.x + b.w - 8.0 - 20.0, y + 8.0, 20.0, 20.0);
            self.rows.push((
                n.id,
                Rect::new(0.0, y - b.y, b.w, laid.h),
                Rect::new(close.x - b.x, close.y - b.y, 20.0, 20.0),
            ));
            if y + laid.h >= clip.y && y <= clip.y + clip.h {
                let x = b.x + PAD.3;
                cx.text.paint_icon(
                    cx.scene,
                    n.level.icon(),
                    (x, snap(y + PAD.0 + 1.0)),
                    ICON,
                    1.0,
                );
                let tx = x + ICON + GAP;
                cx.text
                    .paint_line(cx.scene, &laid.title, (tx, snap(y + PAD.0)));
                // The time after the title's first line.
                let first = laid.title.height / s;
                let tw = if laid.title.height / s > 20.0 {
                    b.w - PAD.1 - tx + b.x - laid.time.width / s
                } else {
                    laid.title.width / s + 8.0
                };
                cx.text.paint_line(
                    cx.scene,
                    &laid.time,
                    (
                        tx + tw,
                        snap(y + PAD.0 + (first.min(18.0) - laid.time.height / s) / 2.0 + 1.0),
                    ),
                );
                if let Some(body) = &laid.body {
                    cx.text
                        .paint_line(cx.scene, body, (tx, snap(y + PAD.0 + first + 4.0)));
                }
                // Its links on a line of their own.
                let ly = y + laid.h - PAD.2 - 16.0;
                let mut lx = tx;
                for (k, l) in laid.links.iter().enumerate() {
                    cx.text.paint_line(cx.scene, l, (lx, snap(ly)));
                    let w = l.width / s;
                    self.links.push((
                        Rect::new(lx - b.x, ly - b.y - 2.0, w, 20.0),
                        n.key.clone(),
                        k,
                    ));
                    lx += w + LINK_GAP;
                }
                // × to remove it, always shown.
                if self.hover_close == Some(n.id) {
                    cx.scene.quad(Quad::fill(close, HOVER.get()).rounded(4.0));
                }
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::close_small(),
                    (close.x + 2.0, close.y + 2.0),
                    16.0,
                    if self.hover_close == Some(n.id) {
                        1.0
                    } else {
                        0.7
                    },
                );
            }
            let _ = row;
            y += laid.h;
            // A hairline between rows (none after the last).
            if i + 1 < store.items.len() {
                cx.scene.quad(Quad::fill(
                    Rect::new(b.x, snap(y), b.w, 1.0 / s),
                    SEPARATOR.get(),
                ));
            }
            y += 1.0;
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        let at_close = |p: (f32, f32), rows: &[(u64, Rect, Rect)]| {
            let (x, y) = (p.0 - b.x, p.1 - b.y);
            rows.iter()
                .find(|(_, _, c)| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h)
                .map(|(id, _, _)| *id)
        };
        match event {
            Event::MouseMoved { pos } => {
                let h = at_close(*pos, &self.rows);
                if h != self.hover_close {
                    self.hover_close = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover_close.take().is_some() {
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                let (x, y) = (pos.0 - b.x, pos.1 - b.y);
                if let Some((_, key, k)) = self
                    .links
                    .iter()
                    .find(|(r, _, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
                {
                    self.store.borrow_mut().clicked.push((key.clone(), *k));
                    return true;
                }
                if let Some(id) = at_close(*pos, &self.rows) {
                    self.store.borrow_mut().remove(id);
                    self.hover_close = None;
                    cx.set_needs_layout();
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Notifications");
    }

    oxide_ui::impl_as_any!();
}

/// The tool window's state.
#[derive(Default)]
pub struct Notifications {
    pub store: Rc<RefCell<Store>>,
    list: Rc<std::cell::Cell<Option<WidgetId>>>,
    /// The store's version the list was last drawn for.
    shown: u64,
    /// The last notice kept (a notice stays up until the next action).
    last_notice: Option<String>,
}

impl Notifications {
    pub fn tool_window(&self) -> ToolWindow {
        let store = self.store.clone();
        let list = self.list.clone();
        ToolWindow {
            controls: crate::Controls {
                custom: vec![ToolControl {
                    icon: oxide_ui::icons::general_delete().clone(),
                    title: "Clear All".into(),
                    action: CLEAR_ALL,
                }],
                ..Default::default()
            },
            id: ID.into(),
            title: "Notifications".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::tool_window_notifications().clone()),
            stripe_label: "N".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _wb| {
                let root = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let (_, doc) = scroll_view(tree, root, Style::default());
                let id = tree.add_child(
                    doc,
                    List {
                        store: store.clone(),
                        rows: Vec::new(),
                        links: Vec::new(),
                        hover_close: None,
                        width: 0.0,
                    },
                );
                list.set(Some(id));
                root
            }),
        }
    }

    /// `notice` kept with links under it (`key` names it for the clicks):
    /// shown in the status bar too, not kept twice.
    pub fn post(&mut self, notice: &str, now: i64, key: &str, actions: Vec<String>) {
        let n = notice.trim();
        self.last_notice = Some(n.to_string());
        let (title, body) = split(n);
        self.store
            .borrow_mut()
            .notify_with(Level::of(n), &title, &body, now, key, actions);
    }

    /// Take away the notifications of `key`: what they asked has its answer.
    pub fn withdraw(&self, key: &str) {
        self.store.borrow_mut().withdraw(key);
    }

    /// Whether `notice` isn't the one last kept (so it's yet to be kept).
    pub fn is_new(&self, notice: &str) -> bool {
        self.last_notice.as_deref() != Some(notice.trim())
    }

    /// The links clicked since the last call: each notification's key and
    /// the link's place.
    pub fn take_clicked(&self) -> Vec<(String, usize)> {
        std::mem::take(&mut self.store.borrow_mut().clicked)
    }

    /// Keep `notice` if it's new (the status bar's message), at `now`.
    pub fn observe(&mut self, notice: Option<&str>, now: i64) {
        let Some(n) = notice.map(str::trim).filter(|n| !n.is_empty()) else {
            self.last_notice = None;
            return;
        };
        if self.last_notice.as_deref() == Some(n) {
            return;
        }
        self.last_notice = Some(n.to_string());
        let (title, body) = split(n);
        self.store
            .borrow_mut()
            .notify(Level::of(n), &title, &body, now);
    }

    #[cfg(test)]
    pub fn unread(&self) -> usize {
        self.store.borrow().unread()
    }

    /// Each frame: the list redrawn if the notifications changed, and all
    /// read while the window shows. The unread count, for the badge.
    pub fn sync(&mut self, tree: &mut WidgetTree, shown: bool) -> usize {
        if shown {
            self.store.borrow_mut().mark_all_read();
        }
        let version = self.store.borrow().version;
        if version != self.shown {
            self.shown = version;
            if let Some(id) = self.list.get()
                && tree.get_mut::<List>(id).is_some()
            {
                tree.set_needs_layout();
            }
        }
        self.store.borrow().unread()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_are_kept_once_with_their_level() {
        let mut n = Notifications::default();
        n.observe(Some("Checked out main"), 0);
        n.observe(Some("Checked out main"), 1);
        assert_eq!(
            n.store.borrow().items.len(),
            1,
            "a notice still up isn't kept twice"
        );
        n.observe(None, 2);
        n.observe(Some("Checked out main"), 3);
        assert_eq!(
            n.store.borrow().items.len(),
            2,
            "shown again later: kept again"
        );
        n.observe(Some("Push failed: rejected\nUpdates were rejected"), 4);
        let s = n.store.borrow();
        let first = &s.items[0];
        assert_eq!(first.level, Level::Error);
        assert_eq!(
            (first.title.as_str(), first.body.as_str()),
            ("Push failed: rejected", "Updates were rejected")
        );
        assert_eq!(
            split("Pull failed: There is no tracking information for the current branch."),
            (
                "Pull failed".into(),
                "There is no tracking information for the current branch.".into()
            )
        );
        assert_eq!(split("Fetch: done"), ("Fetch: done".into(), String::new()));
        assert_eq!(s.unread(), 3);
        drop(s);
        assert_eq!(Level::of("Merge conflict in a.rs"), Level::Warning);
        assert_eq!(Level::of("Created branch x"), Level::Info);
        let mut s = n.store.borrow_mut();
        assert!(s.mark_all_read());
        assert_eq!(s.unread(), 0);
        let id = s.items[1].id;
        s.remove(id);
        assert_eq!(s.items.len(), 2);
        for i in 0..250 {
            s.notify(Level::Info, &format!("n{i}"), "", 0);
        }
        assert_eq!(s.items.len(), MAX);
        s.clear();
        assert!(s.items.is_empty());
        assert_eq!(
            clock(3600 * 14 + 5 * 60 - i64::from(oxide_ui::local_utc_offset())),
            "14:05"
        );
    }
}
