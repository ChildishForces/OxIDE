//! The widget arena: hierarchy, layout, hit-testing, responder-chain
//! dispatch, damage tracking and accessibility.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use accesskit::{NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use oxide_render::{Rect, Scene, TextSystem};
use taffy::{AvailableSpace, TaffyTree};
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

use super::{
    AccessCx, Action, Blit, DrawCx, Event, EventCx, MeasureCx, OVERLAY_INSET, OverlayOptions,
    Placement, Widget, WidgetId,
};

/// Answers for widgets, queued by whatever answered (a panel's
/// completion, after the event that asked) and run at the next `update`.
pub(crate) type Answers = std::rc::Rc<std::cell::RefCell<Vec<(WidgetId, Answer)>>>;
pub(crate) type Answer = Box<dyn FnOnce(&mut dyn Widget, &mut EventCx)>;

struct Node {
    /// `None` only while the widget is borrowed out for a callback.
    widget: Option<Box<dyn Widget>>,
    parent: Option<WidgetId>,
    children: Vec<WidgetId>,
    layout: taffy::NodeId,
    /// Window coordinates, logical px.
    frame: Rect,
    /// `NSView.isHidden`: takes no space, isn't drawn, hit or focusable.
    hidden: bool,
    /// Dropped by its parent for lack of room (D-422): as hidden, but the
    /// layout's to set and clear, never the owner's.
    dropped: bool,
    /// How much it matters in a parent that drops by weight (D-422): the
    /// lowest go first when the children don't fit. `None`: never dropped.
    drop_weight: Option<u32>,
}

impl Node {
    /// Hidden by its owner or dropped by the layout.
    fn gone(&self) -> bool {
        self.hidden || self.dropped
    }
}

struct Overlay {
    id: WidgetId,
    anchor: Rect,
    options: OverlayOptions,
    /// Internal layout node the overlay widget sits in, so leaf overlays
    /// get their intrinsic size (taffy lays out a childless *root* at 0×0).
    host: taffy::NodeId,
    /// The overlay that opened it (a submenu's menu, D-231): a click in it
    /// doesn't dismiss the owner, and closing the owner closes it.
    owner: Option<WidgetId>,
    /// The widget whose event opened it (D-274): told when it closes,
    /// however it does (`Widget::overlay_closed`), and repainted.
    opener: Option<WidgetId>,
    /// Appearing or going (D-1139): scaling from the corner it opens from
    /// as it fades, until it's fully shown (then `None`) or gone.
    appear: Option<Appear>,
    /// It fades out as it closes (`animate_overlay`).
    animated: bool,
    /// What opened it, when that isn't its anchor (a menu placed at a
    /// point worked out from its button, D-1140): the corner it grows
    /// from lines up with it.
    trigger: Option<Rect>,
    /// Lined up with its anchor's right edge rather than its left (the
    /// title bar's right-hand menus, D-1141); at a point, the point is its
    /// top right.
    align_end: bool,
}

/// An overlay's appearance (D-1139): a spring from 0 (gone) to 100 (shown)
/// and when it last stepped (its first step only starts the clock, so a
/// frame after a long idle doesn't skip the animation).
#[derive(Clone, Copy, Debug)]
struct Appear {
    spring: crate::anim::Spring,
    last: Option<Instant>,
}

impl Appear {
    /// 0 (gone) to 1 (shown).
    fn progress(&self) -> f32 {
        (self.spring.value / 100.0).clamp(0.0, 1.0)
    }

    /// Advance to now; whether it's still moving.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = self
            .last
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last = Some(now);
        self.spring.step(dt)
    }
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

pub struct WidgetTree {
    /// Unique among trees (a secondary window's has its own): declarative
    /// views re-render in the tree they were built in (D-324).
    uid: u64,
    slots: Vec<Slot>,
    free: Vec<u32>,
    root: Option<WidgetId>,
    taffy: TaffyTree<WidgetId>,
    /// Layout node for the window itself; the root widget fills it, like an
    /// `NSWindow`'s content view.
    window_node: taffy::NodeId,
    pub(crate) scale: f32,
    pub(crate) modifiers: ModifiersState,
    pub(crate) focus: Option<WidgetId>,
    /// Focus change requested during dispatch, applied afterwards.
    pub(crate) pending_focus: Option<Option<WidgetId>>,
    /// A focus change scrolls the newly focused widget into view (off
    /// during [`set_focus_in_place`](Self::set_focus_in_place)).
    reveal_focus: bool,
    hover: Option<WidgetId>,
    /// Widget receiving drags until the button is released.
    capture: Option<WidgetId>,
    /// Where the mouse is, while it's in the window.
    mouse: Option<(f32, f32)>,
    /// The widget under the press being captured, and where it was: the
    /// drag keeps the mouse cursor of what it started on.
    pressed: Option<(WidgetId, (f32, f32))>,
    /// The mouse cursor last worked out (D-1798054933).
    cursor: CursorIcon,
    /// The files the captured widget drags (`EventCx::set_dragged_files`).
    pub(crate) dragged_files: Option<Vec<std::path::PathBuf>>,
    /// The widget dragged files were last over.
    files_over: Option<WidgetId>,
    /// The widget under the last mouse press, until taken (D-1113).
    last_press: Option<WidgetId>,
    /// A press that closed a dropdown by clicking the button that opened
    /// it was taken (D-1132): its release is taken too.
    swallow_up: bool,
    pub(crate) needs_layout: bool,
    /// Dirty rects since the last paint (logical px), merged when they
    /// overlap, like AppKit's `getRectsBeingDrawn`.
    damage: Vec<Rect>,
    full_redraw: bool,
    pub(crate) timers: Vec<(Instant, WidgetId)>,
    rect_timers: Vec<(Instant, Rect)>,
    /// Blinking carets, and whether the compositor shows them (ADR 0030).
    pub(super) carets: super::caret::Carets,
    /// Pixel moves to apply to the back buffer before this frame's damage.
    blits: Vec<Blit>,
    /// Popups above the main tree, bottom to top.
    overlays: Vec<Overlay>,
    /// Overlays closed but still fading out (D-1139): drawn, never hit,
    /// focused or read out; removed when they've gone.
    closing: Vec<Overlay>,
    /// Overlays (all but window-filling ones) go in native windows of
    /// their own (D-427): placed within `screen`, not drawn in this
    /// tree's window but by `paint_overlay` in theirs.
    overlay_windows: bool,
    /// Where such overlays may go: the screen, in this window's px.
    screen: Option<Rect>,
    /// Windowed overlays whose area was damaged since they last painted.
    overlay_dirty: HashSet<WidgetId>,
    /// Answers that came after the event that asked for them (a folder
    /// chosen in the system's panel, `EventCx::choose_folder`), each run
    /// with its widget at the next `update` (D-782).
    pub(crate) answers: Answers,
    /// Overlays to close after the current dispatch.
    pub(crate) pending_close: Vec<WidgetId>,
    /// Rects widgets asked to be scrolled into view (a list's selected
    /// row), with the widget that asked.
    pub(crate) pending_reveal: Vec<(WidgetId, Rect)>,
    /// A tooltip waiting for the mouse to rest (widget, text, where, when)
    /// or shown (its overlay, widget and text; D-164).
    tooltip_due: Option<(WidgetId, String, (f32, f32), Instant)>,
    tooltip_shown: Option<(WidgetId, WidgetId, String)>,
    /// The trackpad gesture's scroll axis (D-364).
    scroll_lock: ScrollLock,
    /// What the next layout must work out again (D-366): everything, or
    /// only the widgets changed through `get_mut` (and what their sizes
    /// move); the rest keeps its cached layout.
    layout_all: bool,
    layout_dirty: Vec<WidgetId>,
    /// Widgets whose style the next layout sets again (besides
    /// `layout_dirty`'s): hidden or shown, weighted, moved to another
    /// parent, made the root. Only these and the dirty ones are restyled,
    /// not every widget in the window (D-1797295853).
    restyle: Vec<WidgetId>,
    /// A clipped item waiting to be shown in full (owner, item, when) and
    /// the one shown (overlay, owner, key) (D-230).
    expansion_due: Option<(WidgetId, super::widgets::Expansion, Instant)>,
    expansion_shown: Option<(WidgetId, WidgetId, u64)>,
    /// Until when the next tooltip shows at once: the mouse just left
    /// one that was showing (D-169).
    tooltip_warm_until: Option<Instant>,
    /// Actions widgets asked the window to perform through the *whole*
    /// chain (window + delegate included); drained by `KitWindow`.
    pub(crate) pending_actions: Vec<Action>,
    pub(crate) animating: HashSet<WidgetId>,
    pub(crate) a11y_dirty: bool,
    pub(crate) window: Option<Arc<winit::window::Window>>,
    pub(crate) window_focused: bool,
    size: (f32, f32),
    /// Secondary windows (ADR 0013): open ones, the next id, and ones
    /// closed since the host last heard.
    pub(crate) windows: Vec<super::SecondaryWindow>,
    next_window: super::WinId,
    pub(crate) closed_windows: Vec<super::WinId>,
}

impl Default for WidgetTree {
    fn default() -> Self {
        Self::new()
    }
}

/// Beyond this many separate dirty rects, redraw their bounding box.
const MAX_DAMAGE_RECTS: usize = 8;

/// The same once backdrops' uncovered parts are added: a few around each
/// rect that reaches one.
const MAX_BACKDROP_RECTS: usize = 16;

/// A rect in whole device pixels: `x0..x1` by `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PxRect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl PxRect {
    /// The pixels `r` (logical px) touches: what the host's scissors take.
    fn around(r: &Rect, scale: f32) -> Self {
        Self {
            x0: (r.x * scale).floor() as i32,
            y0: (r.y * scale).floor() as i32,
            x1: ((r.x + r.w) * scale).ceil() as i32,
            y1: ((r.y + r.h) * scale).ceil() as i32,
        }
    }

    /// In logical px, such that [`PxRect::around`] gives it back: at a
    /// scale like 1.1 an edge can land a hair past its pixel, and a
    /// hundredth of a pixel inside it doesn't.
    fn logical(self, scale: f32) -> Rect {
        let make = |inset: f32| {
            let at = |v: i32, by: f32| (v as f32 + by) / scale;
            let (x, y) = (at(self.x0, inset), at(self.y0, inset));
            Rect::new(x, y, at(self.x1, -inset) - x, at(self.y1, -inset) - y)
        };
        let exact = make(0.0);
        if Self::around(&exact, scale) == self {
            exact
        } else {
            make(0.01)
        }
    }

    fn intersects(&self, o: &Self) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    fn union(self, o: Self) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    /// What of it none of `others` covers, in rects that don't overlap.
    fn minus(self, others: &[Self]) -> Vec<Self> {
        let mut left = vec![self];
        for o in others {
            left = left
                .into_iter()
                .flat_map(|r| {
                    if !r.intersects(o) {
                        return vec![r];
                    }
                    let (y0, y1) = (r.y0.max(o.y0), r.y1.min(o.y1));
                    [
                        Self { y1: y0, ..r },
                        Self { y0: y1, ..r },
                        Self {
                            y0,
                            y1,
                            x1: o.x0,
                            ..r
                        },
                        Self {
                            y0,
                            y1,
                            x0: o.x1,
                            ..r
                        },
                    ]
                    .into_iter()
                    .filter(|p| p.x0 < p.x1 && p.y0 < p.y1)
                    .collect()
                })
                .collect();
        }
        left
    }
}

fn intersects(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn contains(r: &Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// `OXIDE_TRACE_STALLS`: a widget's `draw` slower than this is reported.
const SLOW_DRAW_MS: f32 = 4.0;

/// Whether `OXIDE_VERIFY_LAYOUT` is set (see `WidgetTree::check_layout`).
fn verify_layout() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_VERIFY_LAYOUT").is_some())
}

/// Predominant-axis scrolling, as `NSScrollView` does it (D-364): a
/// trackpad gesture's first few px decide whether it scrolls across or
/// down, and the other axis is dropped until it (and its momentum) ends,
/// so scroll views inside scroll views don't both move.
#[derive(Default)]
struct ScrollLock {
    last: Option<std::time::Instant>,
    sum: (f32, f32),
    across: Option<bool>,
}

impl ScrollLock {
    /// How long a pause ends a gesture, and how far it moves before its
    /// axis is settled.
    const GAP: std::time::Duration = std::time::Duration::from_millis(150);
    const DECIDE: f32 = 4.0;

    fn reset(&mut self) {
        self.sum = (0.0, 0.0);
        self.across = None;
    }

    fn began(&mut self, now: std::time::Instant) {
        // Momentum starts as the fingers lift: it keeps the axis.
        if self
            .last
            .is_none_or(|t| now.duration_since(t) > std::time::Duration::from_millis(40))
        {
            self.reset();
        }
    }

    fn lock(&mut self, now: std::time::Instant, dx: f32, dy: f32) -> (f32, f32) {
        if self.last.is_none_or(|t| now.duration_since(t) > Self::GAP) {
            self.reset();
        }
        self.last = Some(now);
        self.sum.0 += dx.abs();
        self.sum.1 += dy.abs();
        let across = self.sum.0 > self.sum.1;
        if self.across.is_none() && self.sum.0 + self.sum.1 >= Self::DECIDE {
            self.across = Some(across);
        }
        if self.across.unwrap_or(across) {
            (dx, 0.0)
        } else {
            (0.0, dy)
        }
    }
}

impl WidgetTree {
    pub fn new() -> Self {
        let mut taffy = TaffyTree::new();
        let window_node = taffy
            .new_leaf(taffy::Style::default())
            .expect("taffy window node");
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let uid = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            uid,
            slots: Vec::new(),
            free: Vec::new(),
            root: None,
            taffy,
            window_node,
            scale: 1.0,
            modifiers: ModifiersState::empty(),
            focus: None,
            pending_focus: None,
            reveal_focus: true,
            hover: None,
            capture: None,
            mouse: None,
            pressed: None,
            cursor: CursorIcon::Default,
            dragged_files: None,
            files_over: None,
            last_press: None,
            swallow_up: false,
            needs_layout: true,
            damage: Vec::new(),
            full_redraw: true,
            timers: Vec::new(),
            rect_timers: Vec::new(),
            carets: Default::default(),
            blits: Vec::new(),
            overlays: Vec::new(),
            closing: Vec::new(),
            pending_close: Vec::new(),
            pending_reveal: Vec::new(),
            tooltip_due: None,
            tooltip_shown: None,
            scroll_lock: ScrollLock::default(),
            layout_all: true,
            layout_dirty: Vec::new(),
            restyle: Vec::new(),
            expansion_due: None,
            expansion_shown: None,
            tooltip_warm_until: None,
            pending_actions: Vec::new(),
            windows: Vec::new(),
            next_window: 1,
            closed_windows: Vec::new(),
            animating: HashSet::new(),
            a11y_dirty: true,
            window: None,
            window_focused: true,
            size: (0.0, 0.0),
            overlay_windows: false,
            screen: None,
            overlay_dirty: HashSet::new(),
            answers: Answers::default(),
        }
    }

    // ── Hierarchy ───────────────────────────────────────────────────────

    /// Whether `id` is (still) in the tree.
    pub fn contains(&self, id: WidgetId) -> bool {
        self.node(id).is_some()
    }

    fn node(&self, id: WidgetId) -> Option<&Node> {
        let slot = self.slots.get(id.index as usize)?;
        (slot.generation == id.generation).then_some(slot.node.as_ref()?)
    }

    fn node_mut(&mut self, id: WidgetId) -> Option<&mut Node> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_mut()
    }

    /// Add a widget with no parent yet.
    pub fn add(&mut self, widget: impl Widget) -> WidgetId {
        let style = widget.style();
        let index = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                node: None,
            });
            self.slots.len() as u32 - 1
        });
        let slot = &mut self.slots[index as usize];
        slot.generation = slot.generation.wrapping_add(1);
        let id = WidgetId {
            index,
            generation: slot.generation,
        };
        let layout = self
            .taffy
            .new_leaf_with_context(style, id)
            .expect("taffy leaf");
        self.slots[index as usize].node = Some(Node {
            widget: Some(Box::new(widget)),
            parent: None,
            children: Vec::new(),
            layout,
            frame: Rect::default(),
            hidden: false,
            dropped: false,
            drop_weight: None,
        });
        self.needs_layout = true;
        self.a11y_dirty = true;
        id
    }

    /// Add `widget` as the last child of `parent`.
    pub fn add_child(&mut self, parent: WidgetId, widget: impl Widget) -> WidgetId {
        let id = self.add(widget);
        self.append(parent, id);
        id
    }

    pub fn append(&mut self, parent: WidgetId, child: WidgetId) {
        let (Some(p), Some(c)) = (
            self.node(parent).map(|n| n.layout),
            self.node(child).map(|n| n.layout),
        ) else {
            return;
        };
        self.taffy.add_child(p, c).expect("taffy add_child");
        self.node_mut(child).unwrap().parent = Some(parent);
        self.node_mut(parent).unwrap().children.push(child);
        self.needs_layout = true;
        // Its style depends on its parent's (dropping by weight).
        self.restyle_later(child);
        self.a11y_dirty = true;
    }

    /// Take `id` (and its subtree) out of its parent without destroying it
    /// (`removeFromSuperview`, keeping the view), to attach elsewhere.
    pub fn detach(&mut self, id: WidgetId) {
        let Some(node) = self.node(id) else { return };
        let (layout, frame) = (node.layout, node.frame);
        let Some(parent) = node.parent else { return };
        if let Some(p) = self.node_mut(parent) {
            p.children.retain(|&c| c != id);
            let pl = p.layout;
            let _ = self.taffy.remove_child(pl, layout);
        }
        self.node_mut(id).unwrap().parent = None;
        self.invalidate(frame);
        self.needs_layout = true;
        self.a11y_dirty = true;
    }

    /// Insert `child` (which has no parent) as `parent`'s `index`th child.
    pub fn insert_at(&mut self, parent: WidgetId, index: usize, child: WidgetId) {
        let (Some(p), Some(c)) = (
            self.node(parent).map(|n| n.layout),
            self.node(child).map(|n| n.layout),
        ) else {
            return;
        };
        let index = index.min(self.children(parent).len());
        self.taffy
            .insert_child_at_index(p, index, c)
            .expect("taffy insert_child_at_index");
        self.node_mut(child).unwrap().parent = Some(parent);
        self.node_mut(parent).unwrap().children.insert(index, child);
        self.needs_layout = true;
        self.restyle_later(child);
        self.a11y_dirty = true;
    }

    /// Call `id`'s `update` every frame until it returns false (an
    /// animation started from outside an event).
    pub fn start_animation(&mut self, id: WidgetId) {
        self.animating.insert(id);
    }

    /// Whether a widget is animating: the host must keep drawing frames,
    /// even for one started after this frame's update (D-486).
    pub fn wants_frame(&self) -> bool {
        !self.animating.is_empty() || self.overlays_moving()
    }

    /// Whether the next paint lays anything out: for tests that a frame
    /// with nothing new doesn't.
    pub fn needs_layout(&self) -> bool {
        self.needs_layout
    }

    /// Re-run layout before the next paint.
    pub fn set_needs_layout(&mut self) {
        self.needs_layout = true;
        // Whose size changed isn't said: all of it.
        self.layout_all = true;
    }

    /// Hide or show a widget and its subtree (`NSView.isHidden`). A hidden
    /// widget takes no space in layout, isn't drawn or hit-tested, is
    /// skipped by the key-view loop and accessibility, and gives up focus.
    pub fn set_hidden(&mut self, id: WidgetId, hidden: bool) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        if node.hidden == hidden {
            return;
        }
        node.hidden = hidden;
        let frame = node.frame;
        // Its area repaints whichever way it goes; layout moves the rest.
        self.invalidate(frame);
        self.needs_layout = true;
        self.restyle_later(id);
        self.a11y_dirty = true;
        if hidden
            && let Some(f) = self.focus
            && self.is_descendant_or_self(f, id)
        {
            self.set_focus(None);
        }
    }

    pub fn is_hidden(&self, id: WidgetId) -> bool {
        self.node(id).is_some_and(|n| n.hidden)
    }

    /// Whether `id` is `ancestor` or inside it.
    pub fn is_descendant_or_self(&self, mut id: WidgetId, ancestor: WidgetId) -> bool {
        loop {
            if id == ancestor {
                return true;
            }
            match self.parent(id) {
                Some(p) => id = p,
                None => return false,
            }
        }
    }

    pub fn set_root(&mut self, root: WidgetId) {
        if let Some(layout) = self.node(root).map(|n| n.layout) {
            let _ = self.taffy.set_children(self.window_node, &[layout]);
        }
        // The root's style fills the window; the old root's no longer.
        if let Some(old) = self.root {
            self.restyle_later(old);
        }
        self.restyle_later(root);
        self.root = Some(root);
        self.full_redraw = true;
        self.needs_layout = true;
    }

    pub fn root(&self) -> Option<WidgetId> {
        self.root
    }

    /// Remove a widget and its descendants.
    pub fn remove(&mut self, id: WidgetId) {
        if let Some(i) = self.overlays.iter().position(|o| o.id == id) {
            let o = self.overlays.remove(i);
            let r = self.overdraw_rect(id);
            self.invalidate(r);
            let _ = self.taffy.remove(o.host);
            // Its opener (a pop-up button showing it's open) told, and
            // repainted.
            if let Some(opener) = o.opener.filter(|&w| self.contains(w)) {
                if let Some(w) = self.widget_mut(opener) {
                    w.overlay_closed(id);
                }
                let r = self.overdraw_rect(opener);
                self.invalidate(r);
            }
        }
        let Some(node) = self.node(id) else { return };
        let children = node.children.clone();
        let parent = node.parent;
        let frame = node.frame;
        for c in children {
            self.remove(c);
        }
        if let Some(p) = parent.and_then(|p| self.node_mut(p)) {
            p.children.retain(|&c| c != id);
        }
        let node = self.slots[id.index as usize].node.take().unwrap();
        let _ = self.taffy.remove(node.layout);
        self.free.push(id.index);
        for slot in [&mut self.focus, &mut self.hover, &mut self.capture] {
            if *slot == Some(id) {
                *slot = None;
            }
        }
        self.animating.remove(&id);
        self.invalidate(frame);
        self.needs_layout = true;
        self.a11y_dirty = true;
    }

    pub fn parent(&self, id: WidgetId) -> Option<WidgetId> {
        self.node(id)?.parent
    }

    pub fn children(&self, id: WidgetId) -> &[WidgetId] {
        self.node(id).map_or(&[], |n| &n.children)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.node_mut(id)?.widget.as_deref_mut()
    }

    /// Typed access without marking anything dirty: for widgets that work
    /// out their own damage (e.g. the editor, which repaints only the lines
    /// whose diagnostics changed). Call `invalidate` with what changed.
    pub fn get_mut_quiet<T: Widget>(&mut self, id: WidgetId) -> Option<&mut T> {
        self.widget_mut(id)?.as_any_mut().downcast_mut::<T>()
    }

    /// Measure `id` again at the next layout (its size may have changed),
    /// as `get_mut` does, without repainting it.
    pub(crate) fn measure_again(&mut self, id: WidgetId) {
        self.needs_layout = true;
        if !self.layout_all && !self.layout_dirty.contains(&id) {
            self.layout_dirty.push(id);
        }
    }

    /// Set `id`'s style again at the next layout (what it's derived from
    /// changed: hidden, weight, parent, root).
    fn restyle_later(&mut self, id: WidgetId) {
        if !self.layout_all {
            self.restyle.push(id);
        }
    }

    /// Typed access to a widget. Marks it as needing layout and display,
    /// since the caller is presumably about to change it.
    pub fn get_mut<T: Widget>(&mut self, id: WidgetId) -> Option<&mut T> {
        // All it draws, its overdraw too (D-266: a fading row drawn lower).
        let area = self.drawn_area(id);
        self.invalidate(area);
        self.needs_layout = true;
        if !self.layout_all && !self.layout_dirty.contains(&id) {
            self.layout_dirty.push(id);
        }
        self.widget_mut(id)?.as_any_mut().downcast_mut::<T>()
    }

    /// The native layers to show (D-347): each visible widget's, clipped
    /// by its ancestors and with the popups above it cut out.
    pub fn native_layers(&self) -> Vec<super::PlacedLayer> {
        let mut found = Vec::new();
        if let Some(root) = self.root() {
            self.collect_native(root, Rect::UNCLIPPED, &mut found);
        }
        if found.is_empty() {
            return Vec::new();
        }
        let holes: Vec<Rect> = self
            .overlays
            .iter()
            .filter(|o| !self.is_hidden(o.id))
            .map(|o| self.drawn_area(o.id))
            .collect();
        found
            .into_iter()
            .map(|(layer, visible)| super::PlacedLayer {
                layer,
                pieces: super::native::pieces(visible, &holes),
            })
            .collect()
    }

    fn collect_native(&self, id: WidgetId, clip: Rect, out: &mut Vec<(super::NativeLayer, Rect)>) {
        let Some(n) = self.node(id) else { return };
        if n.gone() {
            return;
        }
        let w = n.widget.as_ref();
        let clip = if w.is_none_or(|w| w.clips_to_bounds()) {
            let r = clip.intersect(&self.drawn_area(id));
            if r.w <= 0.0 || r.h <= 0.0 {
                return;
            }
            r
        } else {
            clip
        };
        if let Some(layer) = w.and_then(|w| w.native_layer(n.frame, self.scale)) {
            let visible = clip.intersect(&layer.rect);
            if visible.w > 0.0 && visible.h > 0.0 {
                out.push((layer, visible));
            }
        }
        for c in &n.children {
            self.collect_native(*c, clip, out);
        }
    }

    /// A widget's frame with what it draws outside it (`overdraw`).
    pub(crate) fn drawn_area(&self, id: WidgetId) -> Rect {
        let f = self.frame(id);
        let m = self
            .node(id)
            .and_then(|n| n.widget.as_ref())
            .map_or(0.0, |w| w.overdraw());
        Rect::new(f.x - m, f.y - m, f.w + 2.0 * m, f.h + 2.0 * m)
    }

    pub fn frame(&self, id: WidgetId) -> Rect {
        self.node(id).map_or(Rect::default(), |n| n.frame)
    }

    /// The part of `id`'s frame in sight: within every ancestor that clips
    /// it (a scroll view). `None` when it's hidden, scrolled out of sight,
    /// or not in the window (a tab not shown).
    pub fn visible_frame(&self, id: WidgetId) -> Option<Rect> {
        let mut seen = self.node(id)?.frame;
        let mut cur = id;
        loop {
            let n = self.node(cur)?;
            if n.gone() {
                return None;
            }
            if n.widget.as_ref().is_some_and(|w| w.clips_to_bounds()) {
                seen = seen.intersect(&n.frame);
            }
            match n.parent {
                Some(p) => cur = p,
                None => break,
            }
        }
        let shown = self.root == Some(cur) || self.is_overlay(cur);
        (shown && seen.w > 0.0 && seen.h > 0.0).then_some(seen)
    }

    pub fn focused(&self) -> Option<WidgetId> {
        self.focus
    }

    /// Keyboard modifiers currently held.
    pub fn modifiers(&self) -> ModifiersState {
        self.modifiers
    }

    /// The widget under the mouse, if any.
    pub fn hovered(&self) -> Option<WidgetId> {
        self.hover
    }

    /// Set the held modifiers (the window does this; tests and verifiers
    /// simulate ⌘-hover and the like).
    pub fn set_modifiers(&mut self, m: ModifiersState) {
        self.modifiers = m;
    }

    // ── Damage ──────────────────────────────────────────────────────────

    /// Mark a region (logical px) for redraw.
    pub fn invalidate(&mut self, rect: Rect) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        self.caret_back();
        self.push_damage(rect);
    }

    /// Something in the window changes: the caret is drawn here again
    /// (ADR 0030), and before the change, so its place is still right.
    fn caret_back(&mut self) {
        self.carets.changed = true;
        if let Some(n) = self.carets.native.take() {
            for (r, _) in n.carets {
                self.push_damage(r);
            }
        }
    }

    /// The carets the compositor should show now, once a window that's
    /// seen has allowed it.
    pub(crate) fn sync_native_caret(&mut self) {
        if self.carets.native != self.carets.applied
            && let Some(w) = &self.window
        {
            if crate::host::trace_frames()
                && self.carets.native.is_some() != self.carets.applied.is_some()
            {
                let to = self
                    .carets
                    .native
                    .as_ref()
                    .map_or("us", |_| "the compositor");
                eprintln!("caret: to {to}");
            }
            crate::platform::sync_caret(w, self.carets.native.as_ref());
            self.carets.taken_back = self.carets.native.is_none();
            self.carets.applied = self.carets.native.clone();
        }
    }

    /// Whether the frame just painted took the caret back (once).
    pub(crate) fn caret_taken_back(&mut self) -> bool {
        std::mem::take(&mut self.carets.taken_back)
    }

    pub(crate) fn allow_native_caret(&mut self) {
        self.carets.allowed = super::caret::supported();
    }

    fn push_damage(&mut self, rect: Rect) {
        // Merge with every rect it overlaps (repeatedly, since the merged
        // rect may now overlap others).
        let mut rect = rect;
        while let Some(i) = self.damage.iter().position(|d| intersects(d, &rect)) {
            rect = union(self.damage.swap_remove(i), rect);
        }
        self.damage.push(rect);
        // Many small rects cost more in draw passes than they save.
        if self.damage.len() > MAX_DAMAGE_RECTS {
            let all = self.damage.drain(..).reduce(union).unwrap();
            self.damage.push(all);
        }
    }

    /// The native window this tree draws in, once there is one (the
    /// title bar gear's Full Screen; D-327).
    pub fn native_window(&self) -> Option<&winit::window::Window> {
        self.window.as_deref()
    }

    /// This tree's id, unique among trees.
    pub fn uid(&self) -> u64 {
        self.uid
    }

    // ── Secondary windows (ADR 0013) ────────────────────────────────────

    /// A new window id (for a window that isn't a secondary window's
    /// tree: an overlay's, D-427).
    pub(crate) fn next_window_id(&mut self) -> super::WinId {
        let id = self.next_window;
        self.next_window += 1;
        id
    }

    /// Whether overlays go in windows of their own (D-427).
    pub fn overlay_windows(&self) -> bool {
        self.overlay_windows
    }

    /// Open a secondary window with `root` as its tree's root. The host
    /// makes the native window before the next frame.
    pub fn open_window(&mut self, spec: super::WindowSpec, root: impl Widget) -> super::WinId {
        let id = self.next_window;
        self.next_window += 1;
        let mut w = super::SecondaryWindow::new(id, spec);
        let r = w.tree.add(root);
        w.tree.set_root(r);
        self.windows.push(w);
        id
    }

    /// Close a secondary window (its tree goes with it).
    pub fn close_window(&mut self, id: super::WinId) {
        if let Some(i) = self.windows.iter().position(|w| w.id == id) {
            self.windows.remove(i);
            self.closed_windows.push(id);
        }
    }

    pub fn window(&self, id: super::WinId) -> Option<&super::SecondaryWindow> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn window_mut(&mut self, id: super::WinId) -> Option<&mut super::SecondaryWindow> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    /// A secondary window's tree.
    pub fn window_tree(&mut self, id: super::WinId) -> Option<&mut WidgetTree> {
        self.window_mut(id).map(|w| &mut w.tree)
    }

    /// The open secondary windows' ids.
    pub fn window_ids(&self) -> Vec<super::WinId> {
        self.windows.iter().map(|w| w.id).collect()
    }

    /// Where this tree's window's content starts on screen, in UI units
    /// (the OS's points divided by the zoom, as windows' frames are), to
    /// place secondary windows relative to it ((0, 0) without one).
    pub fn screen_origin(&self) -> (f32, f32) {
        let Some(w) = &self.window else {
            return (0.0, 0.0);
        };
        let s = w.scale_factor();
        w.inner_position().map_or((0.0, 0.0), |p| {
            let p = p.to_logical::<f64>(s);
            (crate::zoom::from_os(p.x), crate::zoom::from_os(p.y))
        })
    }

    /// Whether this tree's window has keyboard focus (the OS's key
    /// window).
    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// Whether the window is the key window (the host sets it as it
    /// changes; tests too). Repaints nothing by itself.
    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    pub fn invalidate_all(&mut self) {
        self.full_redraw = true;
    }

    /// After `theme::set_current` (D-339): tell every widget, overlays and
    /// secondary windows included, match the window's appearance (title bar,
    /// traffic lights) to the theme, and repaint everything.
    pub fn theme_changed(&mut self) {
        for slot in &mut self.slots {
            if let Some(w) = slot.node.as_mut().and_then(|n| n.widget.as_mut()) {
                w.theme_changed();
            }
        }
        let appearance = Some(if crate::theme::is_dark() {
            winit::window::Theme::Dark
        } else {
            winit::window::Theme::Light
        });
        if let Some(w) = &self.window {
            w.set_theme(appearance);
        }
        for win in &mut self.windows {
            win.tree.theme_changed();
            if let Some(w) = &win.native {
                w.set_theme(appearance);
            }
        }
        self.full_redraw = true;
    }

    // ── Overlays ────────────────────────────────────────────────────────

    /// Show `widget` as a popup next to `anchor` (window px). It's laid out
    /// at its intrinsic size, drawn above everything and hit-tested first.
    pub fn show_overlay(
        &mut self,
        widget: impl Widget,
        anchor: Rect,
        options: OverlayOptions,
    ) -> WidgetId {
        let id = self.add(widget);
        let host = self
            .taffy
            .new_leaf(taffy::Style::default())
            .expect("taffy overlay host");
        let layout = self.node(id).unwrap().layout;
        let _ = self.taffy.set_children(host, &[layout]);
        self.overlays.push(Overlay {
            id,
            anchor,
            options,
            host,
            owner: None,
            opener: None,
            appear: None,
            animated: false,
            trigger: None,
            align_end: false,
        });
        self.needs_layout = true;
        self.a11y_dirty = true;
        if self.widget_mut(id).is_some_and(|w| w.animates_as_overlay()) {
            self.animate_overlay(id);
        }
        id
    }

    /// An overlay opened by another (a submenu, D-231): clicking in it
    /// doesn't dismiss `owner`, and closing `owner` closes it.
    pub fn show_overlay_from(
        &mut self,
        owner: WidgetId,
        widget: impl Widget,
        anchor: Rect,
        options: OverlayOptions,
    ) -> WidgetId {
        let id = self.show_overlay(widget, anchor, options);
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id) {
            o.owner = Some(owner);
        }
        id
    }

    /// Make overlay `owner` the owner of overlay `id` (S23: a menu a popup
    /// opened): clicking in `id` doesn't dismiss `owner`, and closing
    /// `owner` closes it.
    pub fn set_overlay_owner(&mut self, id: WidgetId, owner: WidgetId) {
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id) {
            o.owner = Some(owner);
        }
    }

    /// Move an overlay to a new anchor (e.g. the caret moved).
    /// Record `opener` as the widget that opened overlay `id` (D-274).
    /// An opener inside another overlay (a pop-up button in a popover)
    /// makes that one its owner (D-572): choosing in it doesn't dismiss
    /// the popover, and closing the popover closes it. A dropdown's opener
    /// is its button: a click on it only closes it (D-1132).
    pub(crate) fn set_overlay_opener(&mut self, id: WidgetId, opener: WidgetId) {
        let within = self.overlay_of(opener).filter(|&o| o != id);
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id) {
            o.opener = Some(opener);
            if o.owner.is_none() {
                o.owner = within;
            }
        }
    }

    pub fn move_overlay(&mut self, id: WidgetId, anchor: Rect) {
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id)
            && o.anchor != anchor
        {
            o.anchor = anchor;
            self.needs_layout = true;
        }
    }

    pub fn close_overlay(&mut self, id: WidgetId) {
        // Its submenus first (D-231).
        let owned: Vec<WidgetId> = self
            .overlays
            .iter()
            .filter(|o| o.owner == Some(id))
            .map(|o| o.id)
            .collect();
        for o in owned {
            self.close_overlay(o);
        }
        let fades = self.overlays.iter().any(|o| o.id == id && o.animated);
        if fades && !crate::theme::motion::instant() {
            self.start_closing(id);
        } else if self.is_overlay(id) {
            self.remove(id);
        }
    }

    // ── Overlays appearing and going (D-1139) ───────────────────────────

    /// Have overlay `id` (just shown) scale in from the corner it opens
    /// from as it fades in, and out again as it closes, on
    /// `motion::SPRING_POPUP`: menus and dropdowns. Nothing when motion is
    /// instant.
    pub fn animate_overlay(&mut self, id: WidgetId) {
        if crate::theme::motion::instant() {
            return;
        }
        let Some(o) = self.overlays.iter_mut().find(|o| o.id == id) else {
            return;
        };
        let mut spring = crate::theme::motion::SPRING_POPUP.spring(0.0);
        spring.target = 100.0;
        o.appear = Some(Appear { spring, last: None });
        o.animated = true;
    }

    /// Overlay `id` closed but fading out: out of the overlays (never hit,
    /// focused or read out again), its opener told now, drawn until it's
    /// gone.
    fn start_closing(&mut self, id: WidgetId) {
        let Some(i) = self.overlays.iter().position(|o| o.id == id) else {
            return;
        };
        let mut o = self.overlays.remove(i);
        let mut appear = o.appear.unwrap_or(Appear {
            spring: crate::theme::motion::SPRING_POPUP.spring(100.0),
            last: None,
        });
        appear.spring.target = 0.0;
        o.appear = Some(appear);
        if let Some(opener) = o.opener.filter(|&w| self.contains(w)) {
            if let Some(w) = self.widget_mut(opener) {
                w.overlay_closed(id);
            }
            let r = self.overdraw_rect(opener);
            self.invalidate(r);
        }
        o.opener = None;
        for slot in [&mut self.focus, &mut self.hover, &mut self.capture] {
            if let Some(w) = *slot
                && Self::within(&self.slots, w, id)
            {
                *slot = None;
            }
        }
        if let Some(Some(f)) = self.pending_focus
            && Self::within(&self.slots, f, id)
        {
            self.pending_focus = None;
        }
        self.closing.push(o);
        self.redraw_overlay(id);
        self.a11y_dirty = true;
    }

    /// Whether `w` is `ancestor` or inside it (for borrowing `slots` only).
    fn within(slots: &[Slot], mut w: WidgetId, ancestor: WidgetId) -> bool {
        loop {
            if w == ancestor {
                return true;
            }
            let Some(n) = slots
                .get(w.index as usize)
                .filter(|s| s.generation == w.generation)
                .and_then(|s| s.node.as_ref())
            else {
                return false;
            };
            match n.parent {
                Some(p) => w = p,
                None => return false,
            }
        }
    }

    /// Whether any overlay is appearing or going.
    fn overlays_moving(&self) -> bool {
        !self.closing.is_empty() || self.overlays.iter().any(|o| o.appear.is_some())
    }

    /// Repaint overlay `id` whole: in its window, or in this one.
    fn redraw_overlay(&mut self, id: WidgetId) {
        let windowed = self
            .overlays
            .iter()
            .chain(&self.closing)
            .find(|o| o.id == id)
            .is_some_and(|o| self.windowed(&o.options));
        if windowed {
            self.overlay_dirty.insert(id);
        } else {
            let r = self.overdraw_rect(id);
            self.invalidate(r);
        }
    }

    /// Step overlays appearing and going; remove those gone. Whether any
    /// still move.
    fn step_overlays(&mut self) -> bool {
        // The last 2% of a spring's way can't be seen, and only makes it
        // feel slow: it ends there.
        const NEAR: f32 = 2.0;
        let mut moved = Vec::new();
        for o in &mut self.overlays {
            if let Some(a) = &mut o.appear {
                moved.push(o.id);
                if !a.step() || a.spring.value >= 100.0 - NEAR {
                    o.appear = None;
                }
            }
        }
        let mut gone = Vec::new();
        for o in &mut self.closing {
            if let Some(a) = &mut o.appear {
                if a.step() && a.spring.value > NEAR {
                    moved.push(o.id);
                } else {
                    gone.push(o.id);
                }
            }
        }
        for id in moved {
            self.redraw_overlay(id);
        }
        for id in gone {
            self.redraw_overlay(id);
            if let Some(i) = self.closing.iter().position(|o| o.id == id) {
                let o = self.closing.remove(i);
                let _ = self.taffy.remove(o.host);
            }
            self.remove(id);
        }
        self.overlays_moving()
    }

    /// Line overlay `id` up with its anchor's right edge rather than its
    /// left (D-1141): a dropdown under a button at the window's right
    /// ends level with it; one shown at a point has its top right there.
    /// Kept in the window as ever.
    pub fn align_overlay_end(&mut self, id: WidgetId) {
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id)
            && !o.align_end
        {
            o.align_end = true;
            self.needs_layout = true;
        }
    }

    /// What opened overlay `id` (`trigger`), when that isn't its anchor
    /// (D-1140): a menu placed at a point worked out from its button (its
    /// right edge with the button's) grows from the corner lined up with
    /// the button.
    pub fn set_overlay_trigger(&mut self, id: WidgetId, trigger: Rect) {
        if let Some(o) = self.overlays.iter_mut().find(|o| o.id == id) {
            o.trigger = Some(trigger);
        }
    }

    /// How overlay `id` is drawn while appearing or going: its opacity, its
    /// scale and the corner it scales from. That's the corner lined up
    /// with what opened it (its trigger, else its anchor; D-1140): on the
    /// side whose edge is nearer the trigger's same edge (a dropdown
    /// aligned with its button's right edge grows from its right; a menu
    /// at a click from its left, unless the window's edge pushed it back
    /// to end there), at the top below it and the bottom above it. `None`
    /// when fully shown.
    fn appearance(&self, id: WidgetId) -> Option<(f32, f32, (f32, f32))> {
        let o = self
            .overlays
            .iter()
            .chain(&self.closing)
            .find(|o| o.id == id)?;
        let p = o.appear?.progress();
        let f = self.node(id)?.frame;
        let a = o.trigger.unwrap_or(o.anchor);
        let x = if ((f.x + f.w) - (a.x + a.w)).abs() < (f.x - a.x).abs() {
            f.x + f.w
        } else {
            f.x
        };
        let y = if f.y + f.h / 2.0 >= a.y + a.h / 2.0 {
            f.y
        } else {
            f.y + f.h
        };
        let k = crate::theme::motion::POPUP_SCALE;
        Some((p, k + (1.0 - k) * p, (x, y)))
    }

    /// A windowed overlay's opacity (D-1139): its window is faded as a
    /// whole, the system's shadow too.
    pub fn overlay_alpha(&self, id: WidgetId) -> f32 {
        self.appearance(id).map_or(1.0, |a| a.0)
    }

    /// Whether windowed overlay `id` is scaling (its window's shadow must
    /// follow its shape).
    pub fn overlay_scaling(&self, id: WidgetId) -> bool {
        self.appearance(id).is_some()
    }

    /// The corner squares of every shown island (D-108).
    fn island_corners(&self) -> Vec<Rect> {
        let mut out = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(node) = &slot.node else { continue };
            let r = node.widget.as_ref().map_or(0.0, |w| w.island_radius());
            if r <= 0.0 {
                continue;
            }
            let id = WidgetId {
                index: i as u32,
                generation: slot.generation,
            };
            if !self.is_shown(id) {
                continue;
            }
            let f = node.frame;
            for (x, y) in [
                (f.x, f.y),
                (f.x + f.w - r, f.y),
                (f.x, f.y + f.h - r),
                (f.x + f.w - r, f.y + f.h - r),
            ] {
                out.push(Rect::new(x, y, r, r));
            }
        }
        out
    }

    /// The frames of every shown widget that blurs what's under it (D-138).
    fn backdrop_frames(&self) -> Vec<Rect> {
        let mut out = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(node) = &slot.node else { continue };
            let Some(area) = node
                .widget
                .as_ref()
                .and_then(|w| w.backdrop_area(node.frame))
            else {
                continue;
            };
            let id = WidgetId {
                index: i as u32,
                generation: slot.generation,
            };
            if self.is_shown(id) {
                out.push(area);
            }
        }
        out
    }

    /// A backdrop blurs everything under it, so damage anywhere under one
    /// repaints all of it (else the blur would read a mix of fresh and
    /// already-blurred pixels).
    ///
    /// Only the parts of it not damaged yet are added, never merged with
    /// what they touch: a button's glass between a scrolled strip and its
    /// scroll bar would otherwise make them one rect, the whole page
    /// (D-1798335386). The rects stay apart to the device pixel, or what's
    /// translucent would be drawn twice where they meet.
    fn widen_damage_for_backdrops(&mut self) {
        if self.damage.is_empty() {
            return;
        }
        let frames: Vec<PxRect> = self
            .backdrop_frames()
            .iter()
            .map(|f| PxRect::around(f, self.scale))
            .collect();
        let reached = |damage: &[PxRect], f: &PxRect| {
            damage.iter().any(|d| d.intersects(f)) && !f.minus(damage).is_empty()
        };
        let mut damage: Vec<PxRect> = Vec::new();
        for d in &self.damage {
            let rest = PxRect::around(d, self.scale).minus(&damage);
            damage.extend(rest);
        }
        if !frames.iter().any(|f| reached(&damage, f)) {
            return;
        }
        while let Some(f) = frames.iter().find(|f| reached(&damage, f)) {
            let rest = f.minus(&damage);
            damage.extend(rest);
            // Many small rects cost more in draw passes than they save.
            if damage.len() > MAX_BACKDROP_RECTS {
                let all = damage.drain(..).reduce(PxRect::union).unwrap();
                damage.push(all);
            }
        }
        self.damage = damage.iter().map(|d| d.logical(self.scale)).collect();
    }

    /// Neither it nor an ancestor is hidden.
    fn is_shown(&self, mut id: WidgetId) -> bool {
        loop {
            let Some(n) = self.node(id) else { return false };
            if n.gone() {
                return false;
            }
            match n.parent {
                Some(p) => id = p,
                None => return true,
            }
        }
    }

    /// Actions queued with `EventCx::dispatch_action`, in order.
    pub fn take_pending_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.pending_actions)
    }

    pub fn is_overlay(&self, id: WidgetId) -> bool {
        self.overlays.iter().any(|o| o.id == id)
    }

    pub fn overlays(&self) -> Vec<WidgetId> {
        self.overlays.iter().map(|o| o.id).collect()
    }

    fn apply_pending_close(&mut self) {
        for id in std::mem::take(&mut self.pending_close) {
            self.close_overlay(id);
        }
        for (id, rect) in std::mem::take(&mut self.pending_reveal) {
            self.reveal_rect(id, rect);
        }
    }

    // ── Overlays in windows of their own (D-427) ─────────────────────────

    /// Put overlays in native windows of their own (the host's popup
    /// windows), so they can reach past this window's edges; window-filling
    /// ones (`Placement::Fill`: dialogs) stay in it.
    pub fn set_overlay_windows(&mut self, on: bool) {
        if on != self.overlay_windows {
            self.overlay_windows = on;
            self.needs_layout = true;
            self.full_redraw = true;
        }
    }

    /// The screen around this window, in its px (overlays in windows keep
    /// within it).
    pub fn set_screen(&mut self, screen: Option<Rect>) {
        if screen != self.screen {
            self.screen = screen;
            self.needs_layout = true;
        }
    }

    fn windowed(&self, options: &OverlayOptions) -> bool {
        self.overlay_windows
            && options.placement != Placement::Fill
            && options.window != super::OverlayWindow::InWindow
    }

    /// Where an overlay may go (this window's px): the window, or the
    /// screen for one in its own window; anywhere for a detached one
    /// (another screen, D-917).
    fn overlay_area(&self, options: &OverlayOptions) -> Rect {
        let window = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        if self.windowed(options) && options.window == super::OverlayWindow::Detached {
            Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6)
        } else if self.windowed(options) {
            self.screen.unwrap_or(window)
        } else {
            window
        }
    }

    /// The overlays drawn in windows of their own: each one's frame (this
    /// window's px), whether the mouse can hit it, and whether its window
    /// is detached from the IDE's (D-917).
    pub fn windowed_overlays(&self) -> Vec<(WidgetId, Rect, bool, bool)> {
        self.overlays
            .iter()
            .chain(&self.closing)
            .filter(|o| self.windowed(&o.options))
            .filter_map(|o| {
                let n = self.node(o.id)?;
                // One fading out (D-1139) lets clicks through.
                let open = self.is_overlay(o.id);
                let hit = open && n.widget.as_ref().is_some_and(|w| w.hit_testable());
                let detached = o.options.window == super::OverlayWindow::Detached;
                Some((o.id, n.frame, hit, detached))
            })
            .collect()
    }

    /// Whether windowed overlay `id` needs painting again.
    pub fn overlay_dirty(&self, id: WidgetId) -> bool {
        self.overlay_dirty.contains(&id)
    }

    /// Paint windowed overlay `id` whole into `scene`, its frame's top
    /// left at the scene's (its window's) origin.
    pub fn paint_overlay(&mut self, id: WidgetId, scene: &mut Scene, text: &mut TextSystem) {
        self.overlay_dirty.remove(&id);
        let Some(frame) = self.node(id).map(|n| n.frame) else {
            return;
        };
        let s = scene.scale.max(0.5);
        let origin = (-(frame.x * s).round() / s, -(frame.y * s).round() / s);
        scene.set_origin(origin);
        let area = self.overdraw_rect(id);
        let mut timers = std::mem::take(&mut self.timers);
        let mut rect_timers = std::mem::take(&mut self.rect_timers);
        // Appearing or going (D-1139): scaled here; faded by its window's
        // alpha where the platform has it (the system's shadow fades too),
        // else here.
        let look = self.appearance(id);
        if let Some((opacity, k, from)) = look {
            let opacity = if cfg!(target_os = "macos") {
                1.0
            } else {
                opacity
            };
            scene.push_group_scaled(area, opacity, (0.0, 0.0), k, from);
        }
        self.draw_node(id, &[area], scene, text, &mut timers, &mut rect_timers);
        if look.is_some() {
            scene.pop_group();
        }
        timers.append(&mut self.timers);
        self.timers = timers;
        rect_timers.append(&mut self.rect_timers);
        self.rect_timers = rect_timers;
        scene.set_origin((0.0, 0.0));
    }

    /// A widget's frame grown by what it draws outside it.
    fn overdraw_rect(&self, id: WidgetId) -> Rect {
        let Some(n) = self.node(id) else {
            return Rect::default();
        };
        let m = n.widget.as_ref().map_or(0.0, |w| w.overdraw());
        let f = n.frame;
        Rect::new(f.x - m, f.y - m, f.w + 2.0 * m, f.h + 2.0 * m)
    }

    /// Lay out overlays at their intrinsic size and place them at their
    /// anchors. Changed overlays repaint their old and new areas.
    fn layout_overlays(&mut self, text: &mut TextSystem, scale: f32) {
        for i in 0..self.overlays.len() {
            let (id, anchor, options, host, end) = {
                let o = &self.overlays[i];
                (o.id, o.anchor, o.options, o.host, o.align_end)
            };
            // Where it may go (window px): the window, or for an overlay
            // in its own native window the screen around it (D-427).
            let area = self.overlay_area(&options);
            let (ax, ay) = (area.x, area.y);
            let (ww, wh) = (area.x + area.w, area.y + area.h);
            let Some(layout) = self.node(id).map(|n| n.layout) else {
                continue;
            };
            // Beside another overlay: as wide as the larger side's room, and
            // no taller than the room below the other's top (it must not
            // rise over what the other is for, e.g. the line being typed).
            let room = match options.placement {
                Placement::Beside(other) => {
                    let f = self.frame(other);
                    if let Ok(mut style) = self.taffy.style(layout).cloned() {
                        style.max_size.height =
                            taffy::style_helpers::length((wh - OVERLAY_INSET - f.y).max(120.0));
                        let _ = self.taffy.set_style(layout, style);
                    }
                    // Whole px: sizes round up, and must still fit.
                    let right = ww - OVERLAY_INSET - (f.x + f.w);
                    let left = f.x - ax - OVERLAY_INSET;
                    Some((right.max(left) - options.gap).floor())
                }
                Placement::Fill => {
                    if let Ok(mut style) = self.taffy.style(layout).cloned() {
                        style.size = taffy::Size {
                            width: taffy::style_helpers::length(area.w),
                            height: taffy::style_helpers::length(area.h),
                        };
                        let _ = self.taffy.set_style(layout, style);
                    }
                    None
                }
                _ => None,
            };
            let fills = options.placement == Placement::Fill;
            let slots = &mut self.slots;
            let _ = self.taffy.compute_layout_with_measure(
                host,
                taffy::Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                |input, _node, ctx, _style| {
                    let zero = taffy::LayoutOutput::from_outer_size(taffy::Size::ZERO);
                    let Some(id) = ctx.copied() else { return zero };
                    let Some(widget) = slots
                        .get_mut(id.index as usize)
                        .and_then(|s| s.node.as_mut())
                        .and_then(|n| n.widget.as_mut())
                    else {
                        return zero;
                    };
                    let known = input.known_dimensions;
                    // One that fills the window (a dialog) has a width to
                    // wrap text in; others are as wide as their content.
                    let width = match input.available_space.width {
                        AvailableSpace::Definite(w) if fills => Some(w),
                        _ => room,
                    };
                    let (w, h) =
                        widget.measure(&mut MeasureCx { text, scale }, known.width.or(width));
                    taffy::LayoutOutput::from_outer_size(taffy::Size {
                        width: known.width.unwrap_or(w),
                        height: known.height.unwrap_or(h),
                    })
                },
            );
            let size = self
                .taffy
                .layout(layout)
                .map(|l| l.size)
                .unwrap_or(taffy::Size::ZERO);
            let (w, h) = (size.width.min(area.w), size.height.min(area.h));
            // The area's edges, inset: overlays keep clear of them.
            let (x0, y0) = (ax + OVERLAY_INSET, ay + OVERLAY_INSET);
            let (x1, y1) = (ww - OVERLAY_INSET, wh - OVERLAY_INSET);
            let clamp_x = |x: f32| x.min(x1 - w).max(x0.min(x1 - w).max(ax));
            let clamp_y = |y: f32| y.min(y1 - h).max(y0.min(y1 - h).max(ay));
            if let Placement::Beside(other) = options.placement {
                // Overlays lay out in order, so `other` (shown first) is
                // already placed.
                let f = self.frame(other);
                let g = options.gap;
                let (right, left) = (f.x + f.w + g, f.x - g - w);
                let (below, above) = (f.y + f.h + g, f.y - g - h);
                let (side_y, flush_x) = (clamp_y(f.y), clamp_x(f.x));
                // To the right, else the left, else below, else above;
                // overlapping it only if nothing fits.
                let (x, y) = if right + w <= x1 {
                    (right, side_y)
                } else if left >= x0 {
                    (left, side_y)
                } else if below + h <= y1 {
                    (flush_x, below)
                } else if above >= y0 {
                    (flush_x, above)
                } else {
                    (clamp_x(left), side_y)
                };
                let old = self.overdraw_rect(id);
                if self.place_subtree(id, x, y) {
                    let new = self.overdraw_rect(id);
                    self.invalidate(old);
                    self.invalidate(new);
                    self.a11y_dirty = true;
                }
                continue;
            }
            if matches!(
                options.placement,
                Placement::At | Placement::Fill | Placement::Side | Placement::Cascade
            ) {
                let (x, y) = if options.placement == Placement::Fill {
                    (ax, ay)
                } else if options.placement == Placement::Cascade {
                    let right = anchor.x + anchor.w + options.gap;
                    let left = anchor.x - options.gap - w;
                    // The right if it fits, else the left if that does,
                    // else whichever side has more room, kept inside.
                    let x = if right + w <= ww {
                        right
                    } else if left >= ax || anchor.x - ax > ww - (anchor.x + anchor.w) {
                        left.max(ax)
                    } else {
                        right.min(ww - w).max(ax)
                    };
                    (x, anchor.y.min(wh - h).max(ay))
                } else if options.placement == Placement::Side {
                    let right = anchor.x + anchor.w + options.gap;
                    let left = anchor.x - options.gap - w;
                    let x = if right + w <= ww || left < ax {
                        right.min(ww - w).max(ax)
                    } else {
                        left
                    };
                    (
                        x,
                        (anchor.y + (anchor.h - h) / 2.0)
                            .round()
                            .clamp(ay, (wh - h).max(ay)),
                    )
                } else {
                    // Its top right at the point when aligned to the end
                    // (D-1141).
                    let left = if end {
                        anchor.x + anchor.w - w
                    } else {
                        anchor.x
                    };
                    (left.min(ww - w).max(ax), anchor.y.min(wh - h).max(ay))
                };
                let old = self.overdraw_rect(id);
                if self.place_subtree(id, x, y) {
                    let new = self.overdraw_rect(id);
                    self.invalidate(old);
                    self.invalidate(new);
                    self.a11y_dirty = true;
                }
                continue;
            }
            let below = anchor.y + anchor.h + options.gap;
            let above = anchor.y - options.gap - h;
            let fits_below = below + h <= y1;
            let fits_above = above >= y0;
            let y = match options.placement {
                Placement::Below if fits_below || !fits_above => clamp_y(below),
                Placement::Above if fits_above || !fits_below => clamp_y(above),
                Placement::Below => clamp_y(above),
                Placement::Above => clamp_y(below),
                Placement::Beside(_)
                | Placement::At
                | Placement::Fill
                | Placement::Side
                | Placement::Cascade => {
                    unreachable!()
                }
            };
            // Under its button's right edge when aligned to the end
            // (D-1141), else its left.
            let x = clamp_x(if end {
                anchor.x + anchor.w - w
            } else {
                anchor.x
            });
            let old = self.overdraw_rect(id);
            let moved = self.place_subtree(id, x, y);
            if moved {
                let new = self.overdraw_rect(id);
                self.invalidate(old);
                self.invalidate(new);
                self.a11y_dirty = true;
            }
        }
    }

    /// Set absolute frames for a subtree whose root goes at `(x, y)`.
    /// Returns whether anything moved.
    /// Tell `id` its laid-out size and its first child's (D-260).
    fn tell_laid_out(&mut self, id: WidgetId, size: (f32, f32), children: &[WidgetId]) {
        let content = children
            .first()
            .and_then(|&c| self.node(c))
            .and_then(|c| self.taffy.layout(c.layout).ok())
            .map_or((0.0, 0.0), |l| (l.size.width, l.size.height));
        if let Some(w) = self.node_mut(id).and_then(|n| n.widget.as_mut()) {
            w.content_laid_out(size, content);
        }
    }

    fn place_subtree(&mut self, root: WidgetId, x: f32, y: f32) -> bool {
        let mut changed = false;
        // As in `layout`: nothing hidden is told it was laid out.
        let gone = self.node(root).is_some_and(Node::gone);
        let mut stack = vec![(root, x, y, true, gone)];
        while let Some((id, ox, oy, is_root, gone)) = stack.pop() {
            let Some(node) = self.node(id) else { continue };
            let gone = gone || node.gone();
            let l = self.taffy.layout(node.layout).unwrap();
            let (lx, ly) = if is_root {
                (0.0, 0.0)
            } else {
                (l.location.x, l.location.y)
            };
            let frame = Rect::new(ox + lx, oy + ly, l.size.width, l.size.height);
            let children = node.children.clone();
            if !gone {
                self.tell_laid_out(id, (frame.w, frame.h), &children);
            }
            let node = self.node(id).unwrap();
            let off = node
                .widget
                .as_ref()
                .map_or((0.0, 0.0), |w| w.content_offset());
            let node = self.node_mut(id).unwrap();
            if node.frame != frame {
                node.frame = frame;
                changed = true;
            }
            for c in children {
                stack.push((c, frame.x - off.0, frame.y - off.1, false, gone));
            }
        }
        changed
    }

    /// Move the frames of every descendant of `id` (not `id` itself) by
    /// `(dx, dy)`: a scroll container's content moved.
    pub fn shift_descendants(&mut self, id: WidgetId, dx: f32, dy: f32) {
        let mut stack: Vec<WidgetId> = self.children(id).to_vec();
        while let Some(c) = stack.pop() {
            if let Some(n) = self.node_mut(c) {
                n.frame.x += dx;
                n.frame.y += dy;
                stack.extend(n.children.iter().copied());
            }
        }
        self.a11y_dirty = true;
    }

    /// See [`EventCx::scroll_rect`].
    pub fn scroll_rect(&mut self, rect: Rect, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.caret_back();
        if self.full_redraw || dx.abs() >= rect.w || dy.abs() >= rect.h {
            self.invalidate(rect);
            return;
        }
        // Damage already queued inside the rect moves with the pixels.
        let moved: Vec<Rect> = self
            .damage
            .iter()
            .filter(|d| intersects(d, &rect))
            .map(|d| {
                let r = d.intersect(&rect);
                Rect::new(r.x + dx, r.y + dy, r.w, r.h).intersect(&rect)
            })
            .collect();
        self.blits.push(Blit { rect, dx, dy });
        for r in moved {
            self.invalidate(r);
        }
        // Backdrops (D-138) are fixed and show blurred pixels: repaint the
        // strip, and wherever the blit lays its pixels.
        for strip in self.backdrop_frames() {
            for c in [
                strip,
                Rect::new(strip.x + dx, strip.y + dy, strip.w, strip.h),
            ] {
                let r = c.intersect(&rect);
                if r.w > 0.0 && r.h > 0.0 {
                    self.invalidate(r);
                }
            }
        }
        // Islands' rounded corners (D-108) are fixed: where the blit takes
        // one or lays pixels over one, repaint it.
        for corner in self.island_corners() {
            for c in [
                corner,
                Rect::new(corner.x + dx, corner.y + dy, corner.w, corner.h),
            ] {
                let r = c.intersect(&rect);
                if r.w > 0.0 && r.h > 0.0 {
                    self.invalidate(r);
                }
            }
        }
        // The strips the move exposes.
        if dy > 0.0 {
            self.invalidate(Rect::new(rect.x, rect.y, rect.w, dy));
        } else if dy < 0.0 {
            self.invalidate(Rect::new(rect.x, rect.y + rect.h + dy, rect.w, -dy));
        }
        if dx > 0.0 {
            self.invalidate(Rect::new(rect.x, rect.y, dx, rect.h));
        } else if dx < 0.0 {
            self.invalidate(Rect::new(rect.x + rect.w + dx, rect.y, -dx, rect.h));
        }
    }

    /// Pixel moves for this frame, in order. Empty after a full redraw.
    pub fn take_blits(&mut self) -> Vec<Blit> {
        std::mem::take(&mut self.blits)
    }

    /// Redraw `rect` at `at` (used by the flash-repaint debug overlay).
    pub fn invalidate_at(&mut self, rect: Rect, at: Instant) {
        self.rect_timers.push((at, rect));
    }

    pub fn has_damage(&self) -> bool {
        self.full_redraw || !self.damage.is_empty() || self.needs_layout
    }

    /// Earliest pending timer, for the host's timed wake-up.
    pub fn next_timer(&self) -> Option<Instant> {
        let a = self.timers.iter().map(|t| t.0).min();
        let b = self.rect_timers.iter().map(|t| t.0).min();
        let c = self.carets.next(Instant::now());
        [a, b, c].into_iter().flatten().min()
    }

    // ── Layout ──────────────────────────────────────────────────────────

    fn compute_layout(&mut self, size: (f32, f32), scale: f32, text: &mut TextSystem) {
        let slots = &mut self.slots;
        let _ = self.taffy.compute_layout_with_measure(
            self.window_node,
            taffy::Size {
                width: AvailableSpace::Definite(size.0),
                height: AvailableSpace::Definite(size.1),
            },
            |input, _node, ctx, _style| {
                let zero = taffy::LayoutOutput::from_outer_size(taffy::Size::ZERO);
                let Some(id) = ctx.copied() else { return zero };
                let Some(widget) = slots
                    .get_mut(id.index as usize)
                    .and_then(|s| s.node.as_mut())
                    .and_then(|n| n.widget.as_mut())
                else {
                    return zero;
                };
                let known = input.known_dimensions;
                let width = known.width.or(match input.available_space.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let (w, h) = widget.measure(&mut MeasureCx { text, scale }, width);
                taffy::LayoutOutput::from_outer_size(taffy::Size {
                    width: known.width.unwrap_or(w),
                    height: known.height.unwrap_or(h),
                })
            },
        );
    }

    /// `OXIDE_VERIFY_LAYOUT`: lay everything out again from nothing and
    /// compare with the incremental layout just made. A difference is a
    /// widget whose size changed without the tree being told (`get_mut`
    /// or `set_needs_layout`): it's reported, and with `=panic` it panics.
    fn check_layout(&mut self, size: (f32, f32), scale: f32, text: &mut TextSystem) {
        let layouts = |me: &Self| -> Vec<Option<(f32, f32, f32, f32)>> {
            me.slots
                .iter()
                .map(|s| {
                    let l = me.taffy.layout(s.node.as_ref()?.layout).ok()?;
                    Some((l.location.x, l.location.y, l.size.width, l.size.height))
                })
                .collect()
        };
        let quick = layouts(self);
        for slot in &self.slots {
            if let Some(node) = &slot.node {
                let _ = self.taffy.mark_dirty(node.layout);
            }
        }
        self.compute_layout(size, scale, text);
        let full = layouts(self);
        for (i, (q, f)) in quick.iter().zip(&full).enumerate() {
            if q != f {
                let name = self.slots[i]
                    .node
                    .as_ref()
                    .and_then(|n| n.widget.as_ref())
                    .map_or("?", |w| w.type_name());
                let message = format!("layout mismatch: {name}: incremental {q:?}, full {f:?}");
                if std::env::var("OXIDE_VERIFY_LAYOUT").is_ok_and(|v| v == "panic") {
                    panic!("{message}");
                }
                eprintln!("{message}");
            }
        }
    }

    /// Slot `index`'s style as laid out: the widget's, `display: none`
    /// when hidden or dropped, a weighted child never shrinking in a
    /// parent that drops by weight (it's shown whole or not at all, D-422;
    /// an unweighted one keeps its own, so it can give up room before
    /// anything's dropped, D-423), and the root filling the window.
    fn effective_style(
        &self,
        index: usize,
        root: WidgetId,
    ) -> Option<(taffy::NodeId, taffy::Style)> {
        let node = self.slots.get(index)?.node.as_ref()?;
        let mut style = node.widget.as_ref()?.style();
        if node.gone() {
            style.display = taffy::Display::None;
        }
        if node.drop_weight.is_some()
            && node
                .parent
                .and_then(|p| self.node(p))
                .and_then(|p| p.widget.as_ref())
                .is_some_and(|w| w.drops_by_weight())
        {
            style.flex_shrink = 0.0;
        }
        // The root fills the window node, whatever its own size says.
        if index == root.index as usize {
            style.size = taffy::Size {
                width: taffy::Dimension::percent(1.0),
                height: taffy::Dimension::percent(1.0),
            };
        }
        Some((node.layout, style))
    }

    /// Set `ids`' styles as they now are (hidden or dropped changed).
    fn restyle(&mut self, ids: &[WidgetId]) {
        let Some(root) = self.root else { return };
        for &id in ids {
            if let Some((layout, style)) = self.effective_style(id.index as usize, root) {
                let _ = self.taffy.set_style(layout, style);
            }
        }
    }

    /// Rows and columns that drop by weight (D-422): with every child
    /// shown at its natural size, drop the lowest-weight ones (the last
    /// first among equals) until the rest fit, then lay out again. A
    /// child with no weight is never dropped. Costs nothing without such
    /// a container; with one, a pass to see them all and, if any must
    /// go, one more.
    fn drop_by_weight(&mut self, size: (f32, f32), scale: f32, text: &mut TextSystem) {
        let containers: Vec<WidgetId> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let n = s.node.as_ref()?;
                n.widget.as_ref()?.drops_by_weight().then_some(WidgetId {
                    index: i as u32,
                    generation: s.generation,
                })
            })
            .collect();
        if containers.is_empty() {
            return;
        }
        // Everything back, to measure it all.
        let mut was: Vec<WidgetId> = Vec::new();
        for &c in &containers {
            for child in self.children(c).to_vec() {
                if let Some(n) = self.node_mut(child)
                    && n.dropped
                {
                    n.dropped = false;
                    was.push(child);
                }
            }
        }
        if !was.is_empty() {
            self.restyle(&was);
            self.compute_layout(size, scale, text);
        }
        let mut now: Vec<WidgetId> = Vec::new();
        for &c in &containers {
            if !self.is_shown(c) {
                continue;
            }
            let Some(node) = self.node(c) else { continue };
            let Ok(l) = self.taffy.layout(node.layout) else {
                continue;
            };
            let Ok(style) = self.taffy.style(node.layout) else {
                continue;
            };
            let across = matches!(
                style.flex_direction,
                taffy::FlexDirection::Row | taffy::FlexDirection::RowReverse
            );
            let (room, gap) = if across {
                (
                    l.size.width
                        - l.padding.left
                        - l.padding.right
                        - l.border.left
                        - l.border.right,
                    style.gap.width,
                )
            } else {
                (
                    l.size.height
                        - l.padding.top
                        - l.padding.bottom
                        - l.border.top
                        - l.border.bottom,
                    style.gap.height,
                )
            };
            let gap = match gap.expand() {
                taffy::style::ExpandedLengthPercentage::Length(g) => g,
                taffy::style::ExpandedLengthPercentage::Percent(p) => p * room,
                #[allow(unreachable_patterns)]
                _ => 0.0,
            };
            // Each shown child: its index, weight and length with margins.
            let mut kids: Vec<(usize, WidgetId, Option<u32>, f32)> = Vec::new();
            for (i, &child) in node.children.iter().enumerate() {
                let Some(n) = self.node(child) else { continue };
                if n.gone() {
                    continue;
                }
                let Ok(cl) = self.taffy.layout(n.layout) else {
                    continue;
                };
                let len = if across {
                    cl.size.width + cl.margin.left + cl.margin.right
                } else {
                    cl.size.height + cl.margin.top + cl.margin.bottom
                };
                kids.push((i, child, n.drop_weight, len));
            }
            let mut need: f32 =
                kids.iter().map(|k| k.3).sum::<f32>() + gap * kids.len().saturating_sub(1) as f32;
            if need <= room + 0.01 {
                continue;
            }
            let mut order: Vec<_> = kids.iter().filter(|k| k.2.is_some()).collect();
            order.sort_by(|a, b| a.2.cmp(&b.2).then(b.0.cmp(&a.0)));
            for k in order {
                if need <= room + 0.01 {
                    break;
                }
                need -= k.3 + gap;
                now.push(k.1);
            }
        }
        for &id in &now {
            if let Some(n) = self.node_mut(id) {
                n.dropped = true;
            }
        }
        // Back as they were: nothing to do again.
        let mut a = was.clone();
        let mut b = now.clone();
        a.sort_by_key(|i| (i.index, i.generation));
        b.sort_by_key(|i| (i.index, i.generation));
        if a != b {
            self.a11y_dirty = true;
            if let Some(f) = self.focus
                && now.iter().any(|&d| self.is_descendant_or_self(f, d))
            {
                self.set_focus(None);
            }
        }
        if !now.is_empty() {
            self.restyle(&now);
            self.compute_layout(size, scale, text);
        }
    }

    /// Whether the layout dropped `id` for lack of room (D-422).
    pub fn is_dropped(&self, id: WidgetId) -> bool {
        self.node(id).is_some_and(|n| n.dropped)
    }

    /// How much `id` matters in a parent that drops by weight (D-422):
    /// when the children don't fit, the lowest weights go first (the last
    /// among equals). `None` (the default): never dropped.
    pub fn set_drop_weight(&mut self, id: WidgetId, weight: Option<u32>) {
        if let Some(n) = self.node_mut(id)
            && n.drop_weight != weight
        {
            n.drop_weight = weight;
            self.needs_layout = true;
            self.restyle_later(id);
        }
    }

    /// Lay out the tree for a window of `size` logical px, if needed.
    pub fn layout(&mut self, size: (f32, f32), scale: f32, text: &mut TextSystem) {
        if size != self.size || scale != self.scale {
            // Sizes are measured at the scale.
            self.layout_all |= scale != self.scale;
            self.size = size;
            self.scale = scale;
            self.needs_layout = true;
            self.full_redraw = true;
        }
        if !self.needs_layout {
            return;
        }
        self.needs_layout = false;
        let Some(root) = self.root else { return };

        // Refresh styles. Only a style that changed is set (setting one
        // marks its node and its ancestors for layout again), and only
        // widgets changed through `get_mut` are measured again: the rest
        // of the tree keeps taffy's cached layout (D-366). Before, every
        // pass set every style, so every pass laid out everything. A
        // widget's style is read again only when it's marked (`get_mut`,
        // `set_needs_measure`) or what the tree adds to it changed
        // (`restyle`), so a style changed any other way waits for a full
        // layout, as a size does.
        let all = std::mem::replace(&mut self.layout_all, false);
        let dirty = std::mem::take(&mut self.layout_dirty);
        let restyle = std::mem::take(&mut self.restyle);
        if all {
            for index in 0..self.slots.len() {
                if let Some((layout, style)) = self.effective_style(index, root) {
                    let _ = self.taffy.set_style(layout, style);
                }
            }
        } else {
            // Only what can have changed: walking every widget's style
            // here cost a big window ~1 ms a layout (D-1797295853).
            for &id in dirty.iter().chain(&restyle) {
                if self.node(id).is_some()
                    && let Some((layout, style)) = self.effective_style(id.index as usize, root)
                    && self.taffy.style(layout).ok() != Some(&style)
                {
                    let _ = self.taffy.set_style(layout, style);
                }
            }
        }
        for id in dirty {
            if let Some(layout) = self.node(id).map(|n| n.layout) {
                let _ = self.taffy.mark_dirty(layout);
            }
        }
        let window_style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::length(size.0),
                height: taffy::Dimension::length(size.1),
            },
            ..Default::default()
        };
        if self.taffy.style(self.window_node).ok() != Some(&window_style) {
            let _ = self.taffy.set_style(self.window_node, window_style);
        }

        self.compute_layout(size, scale, text);
        self.drop_by_weight(size, scale, text);
        if verify_layout() {
            self.check_layout(size, scale, text);
        }

        // Absolute frames. A widget that moved or resized repaints its old
        // and new areas (plus overdraw), so a label growing by a few px
        // doesn't repaint the window (ADR 0003).
        let mut changed = false;
        let mut moved: Vec<Rect> = Vec::new();
        let mut stack = vec![(root, 0.0f32, 0.0f32, false)];
        while let Some((id, ox, oy, gone)) = stack.pop() {
            let node = self.node(id).unwrap();
            // Hidden (or inside something hidden): laid out at no size,
            // which a scroll view mustn't take for its own, or it comes
            // back scrolled to the top (a tab switched away from and back,
            // D-1797942566).
            let gone = gone || node.gone();
            let l = self.taffy.layout(node.layout).unwrap();
            let frame = Rect::new(
                ox + l.location.x,
                oy + l.location.y,
                l.size.width,
                l.size.height,
            );
            let children = node.children.clone();
            if !gone {
                self.tell_laid_out(id, (frame.w, frame.h), &children);
            }
            let node = self.node(id).unwrap();
            let off = node
                .widget
                .as_ref()
                .map_or((0.0, 0.0), |w| w.content_offset());
            let m = node.widget.as_ref().map_or(0.0, |w| w.overdraw());
            let node = self.node_mut(id).unwrap();
            if node.frame != frame {
                let grow = |r: Rect| Rect::new(r.x - m, r.y - m, r.w + 2.0 * m, r.h + 2.0 * m);
                moved.push(grow(node.frame));
                moved.push(grow(frame));
                node.frame = frame;
                changed = true;
            }
            for c in children {
                stack.push((c, frame.x - off.0, frame.y - off.1, gone));
            }
        }
        if changed {
            if !self.full_redraw {
                for r in moved {
                    self.invalidate(r);
                }
            }
            self.a11y_dirty = true;
        }
        self.layout_overlays(text, scale);
    }

    // ── Hit testing & dispatch ──────────────────────────────────────────

    /// Deepest widget under `pos`.
    pub fn hit_test(&mut self, pos: (f32, f32)) -> Option<WidgetId> {
        for id in self.overlays().into_iter().rev() {
            // A picture of what's under it lets the mouse through (D-230).
            if self
                .node(id)
                .and_then(|n| n.widget.as_ref())
                .is_some_and(|w| !w.hit_testable())
            {
                continue;
            }
            if let Some(hit) = self.hit_node(id, pos) {
                return Some(hit);
            }
        }
        let root = self.root?;
        self.hit_node(root, pos)
    }

    /// The overlay containing `id`, if any.
    pub(crate) fn overlay_of(&self, mut id: WidgetId) -> Option<WidgetId> {
        loop {
            if self.is_overlay(id) {
                return Some(id);
            }
            id = self.parent(id)?;
        }
    }

    fn hit_node(&mut self, id: WidgetId, pos: (f32, f32)) -> Option<WidgetId> {
        let node = self.node(id)?;
        if node.gone() {
            return None;
        }
        let frame = node.frame;
        let clips = node.widget.as_ref().is_none_or(|w| w.clips_to_bounds());
        if clips && !contains(&frame, pos) {
            return None;
        }
        let children = node.children.clone();
        // A widget may take points over its children (its scrollbars).
        if contains(&frame, pos) && node.widget.as_ref().is_some_and(|w| w.claims(pos)) {
            return Some(id);
        }
        // Widgets with hit slop (dividers) win within their slop.
        for &c in children.iter().rev() {
            let Some(n) = self.node(c) else { continue };
            let slop = n.widget.as_ref().map_or(0.0, |w| w.hit_slop());
            if slop > 0.0 {
                let f = n.frame;
                let grown = Rect::new(f.x - slop, f.y - slop, f.w + 2.0 * slop, f.h + 2.0 * slop);
                if contains(&grown, pos) {
                    return Some(c);
                }
            }
        }
        for &c in children.iter().rev() {
            if let Some(hit) = self.hit_node(c, pos) {
                return Some(hit);
            }
        }
        // One the mouse goes through (D-468): only its children are hit.
        let through = self
            .node(id)
            .and_then(|n| n.widget.as_ref())
            .is_some_and(|w| !w.hit_testable());
        (contains(&frame, pos) && !through).then_some(id)
    }

    /// Run `f` with the widget borrowed out of the arena, so the context can
    /// reach other widgets.
    pub(crate) fn call<R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(&mut dyn Widget, &mut EventCx) -> R,
    ) -> Option<(R, bool)> {
        let mut widget = self.node_mut(id)?.widget.take()?;
        let mut cx = EventCx {
            tree: self,
            id,
            handled: false,
        };
        let r = f(&mut *widget, &mut cx);
        let handled = cx.handled;
        if let Some(node) = self.node_mut(id) {
            node.widget = Some(widget);
        }
        Some((r, handled))
    }

    /// Deliver `event` to `start`, then its ancestors, until handled.
    /// Returns the widget that handled it.
    fn bubble(&mut self, start: WidgetId, event: &Event) -> Option<WidgetId> {
        let mut cur = Some(start);
        while let Some(id) = cur {
            if let Some((handled, flagged)) = self.call(id, |w, cx| w.event(cx, event))
                && (handled || flagged)
            {
                return Some(id);
            }
            cur = self.parent(id);
        }
        None
    }

    /// Deliver `event` inside a subtree, deepest widgets first, then up to
    /// `id` (the overlay's own responder chain): a popup's list handles
    /// arrows even though the popup container is the overlay root.
    fn send_into(&mut self, id: WidgetId, event: &Event) -> bool {
        for c in self.children(id).to_vec() {
            if self.send_into(c, event) {
                return true;
            }
        }
        self.send(id, event)
    }

    fn send(&mut self, id: WidgetId, event: &Event) -> bool {
        self.call(id, |w, cx| w.event(cx, event))
            .is_some_and(|(h, f)| h || f)
    }

    pub fn mouse_down(&mut self, pos: (f32, f32), button: MouseButton, click_count: u8) -> bool {
        // ⌥-click while a tooltip shows: its text copied, the click taken
        // (IntelliJ's Copy tooltip text, S19).
        if self.modifiers.alt_key()
            && let Some((_, _, text)) = &self.tooltip_shown
        {
            crate::clipboard::set(text);
            self.hide_tooltip();
            return true;
        }
        self.hide_tooltip();
        self.hide_expansion();
        // Clicking outside a dismissable overlay closes it (and the click
        // still goes to whatever is underneath, as in IntelliJ).
        let hit_overlay = self.hit_test(pos).and_then(|h| self.overlay_of(h));
        // The overlay clicked and the ones that opened it (a submenu's
        // menus, D-231) stay.
        let mut keep = Vec::new();
        let mut cur = hit_overlay;
        while let Some(id) = cur {
            keep.push(id);
            cur = self
                .overlays
                .iter()
                .find(|o| o.id == id)
                .and_then(|o| o.owner);
        }
        let dismiss: Vec<WidgetId> = self
            .overlays
            .iter()
            .filter(|o| o.options.dismiss_on_outside_click && !keep.contains(&o.id))
            .map(|o| o.id)
            .collect();
        // A click on the button that opened a dropdown only closes it
        // (D-1132): delivered, it would open it again at once.
        let toggled = self
            .hit_test(pos)
            .is_some_and(|h| dismiss.iter().any(|&o| self.toggles_overlay(h, o, pos)));
        for id in dismiss {
            self.close_overlay(id);
        }
        if toggled {
            self.capture = None;
            self.swallow_up = true;
            return true;
        }
        let hit = self.hit_test(pos);
        self.last_press = hit;
        let Some(hit) = hit else {
            // Outside every widget: nothing has focus (D-282).
            if self.focus.is_some() {
                self.pending_focus = Some(None);
                self.apply_focus();
            }
            return false;
        };
        // Clicking a focusable widget focuses it, like AppKit's
        // acceptsFirstResponder + mouseDown.
        let mut cur = Some(hit);
        let mut focusable = false;
        while let Some(id) = cur {
            if self
                .node(id)
                .and_then(|n| n.widget.as_ref())
                .is_some_and(|w| w.accepts_focus())
            {
                self.pending_focus = Some(Some(id));
                focusable = true;
                break;
            }
            cur = self.parent(id);
        }
        self.capture = self.bubble(
            hit,
            &Event::MouseDown {
                pos,
                button,
                click_count,
            },
        );
        self.pressed = self.capture.is_some().then_some((hit, pos));
        // A click on nothing focusable that nothing acted on (the
        // background, text) resigns focus (D-282). A button that acts on
        // it (send, +, a picker) keeps it where it was, as does a click
        // in a popup.
        if !focusable
            && self.capture.is_none()
            && self.pending_focus.is_none()
            && hit_overlay.is_none()
            && self.focus.is_some()
        {
            self.pending_focus = Some(None);
        }
        self.apply_focus();
        self.refresh_cursor();
        self.capture.is_some()
    }

    /// The mouse cursor for what's under the mouse now (D-1798054933).
    pub fn mouse_cursor(&self) -> CursorIcon {
        self.cursor
    }

    /// Ask what's under the mouse for its cursor: the widget hit, then its
    /// ancestors; the arrow when none has one.
    fn cursor_now(&mut self) -> CursorIcon {
        let pressed = self
            .capture
            .and(self.pressed)
            .filter(|(id, _)| self.contains(*id));
        let (start, pos) = match (pressed, self.mouse) {
            (Some((id, pos)), _) => (Some(id), pos),
            (None, Some(pos)) => (self.hit_test(pos), pos),
            (None, None) => return CursorIcon::Default,
        };
        let mut cur = start;
        while let Some(id) = cur {
            let Some(node) = self.node(id) else { break };
            if let Some(icon) = node
                .widget
                .as_ref()
                .and_then(|w| w.mouse_cursor(node.frame, pos))
            {
                return icon;
            }
            cur = node.parent;
        }
        CursorIcon::Default
    }

    /// Something may have changed under a still mouse (a scroll, a popup
    /// closing, a widget gone): the cursor set again if it's another now.
    fn refresh_cursor(&mut self) {
        let icon = self.cursor_now();
        if icon != self.cursor {
            self.set_cursor(icon);
        }
    }

    fn set_cursor(&mut self, icon: CursorIcon) {
        self.cursor = icon;
        if let Some(w) = &self.window {
            w.set_cursor(icon);
            // The window's own applies only while it has the keys and the
            // mouse is in it: a popup's window (D-427) never has them.
            if self.mouse.is_some() {
                crate::platform::show_cursor(icon);
            }
        }
    }

    /// Whether a press on `hit` is a press on the button that opened
    /// dropdown `overlay` (D-1132): `hit` is in the widget that opened it,
    /// or in the one it hangs below or above (its anchor is that widget's
    /// frame), or on a part of one that says it's the button
    /// (`Widget::is_dropdown_button`), and isn't in a text field (a click
    /// there places the caret).
    fn toggles_overlay(&self, hit: WidgetId, overlay: WidgetId, pos: (f32, f32)) -> bool {
        let Some(o) = self.overlays.iter().find(|o| o.id == overlay) else {
            return false;
        };
        let a = o.anchor;
        // Only a dropdown: a context menu at a point stays out of it, though
        // the list it was opened from is its opener.
        if !matches!(o.options.placement, Placement::Below | Placement::Above) {
            return false;
        }
        let same = |f: Rect| a.w > 0.0 && a.h > 0.0 && super::same_rect(f, a);
        let on_anchor = (a.x..a.x + a.w).contains(&pos.0) && (a.y..a.y + a.h).contains(&pos.1);
        let mut cur = Some(hit);
        while let Some(id) = cur {
            let Some(w) = self.node(id).and_then(|n| n.widget.as_ref()) else {
                break;
            };
            let frame = self.frame(id);
            if on_anchor && w.is_dropdown_button(frame, a) {
                return true;
            }
            if w.accepts_text_input() {
                return false;
            }
            if o.opener == Some(id) || same(frame) {
                return true;
            }
            cur = self.parent(id);
        }
        false
    }

    /// The widget under the last mouse press since the last call (D-1113):
    /// where the user last interacted, whether or not it took the focus
    /// (a preview, a viewer, a header).
    pub fn take_last_press(&mut self) -> Option<WidgetId> {
        self.last_press.take()
    }

    /// Files dragged are over `pos`, or nowhere in the window (`None`):
    /// the widget under them is told, and the one they left.
    pub fn files_over(&mut self, pos: Option<(f32, f32)>, drag: &Rc<super::FileDrag>) -> bool {
        let over = pos.and_then(|pos| {
            let w = self.takes_files_at(pos)?;
            let drag = drag.clone();
            self.send(w, &Event::FilesOver { pos, drag });
            Some(w)
        });
        if over != self.files_over
            && let Some(old) = std::mem::replace(&mut self.files_over, over)
        {
            self.send(old, &Event::FilesLeft);
        }
        over.is_some()
    }

    /// Files let go at `pos`: whether a widget there took them.
    pub fn files_dropped(&mut self, pos: (f32, f32), drag: &Rc<super::FileDrag>) -> bool {
        if let Some(old) = self.files_over.take() {
            self.send(old, &Event::FilesLeft);
        }
        let Some(w) = self.takes_files_at(pos) else {
            return false;
        };
        let drag = drag.clone();
        self.send(w, &Event::FilesDropped { pos, drag });
        true
    }

    /// The innermost widget at `pos` that takes files.
    fn takes_files_at(&mut self, pos: (f32, f32)) -> Option<WidgetId> {
        let mut at = self.hit_test(pos);
        while let Some(id) = at {
            let widget = self.node(id).and_then(|n| n.widget.as_ref());
            if widget.is_some_and(|w| w.takes_files()) {
                return Some(id);
            }
            at = self.parent(id);
        }
        None
    }

    /// The system took over the drag the pressed widget began.
    pub(crate) fn drag_taken(&mut self) {
        self.dragged_files = None;
        if let Some(w) = self.capture.take() {
            self.send(w, &Event::DragTaken);
            self.apply_focus();
        }
        // The mouse cursor is the system's until the mouse moves here again.
        self.pressed = None;
        self.mouse = None;
        self.refresh_cursor();
    }

    pub fn mouse_up(&mut self, pos: (f32, f32), button: MouseButton) -> bool {
        self.dragged_files = None;
        if std::mem::take(&mut self.swallow_up) {
            return true;
        }
        let target = self.capture.take().or_else(|| self.hit_test(pos));
        self.pressed = None;
        let handled = target.is_some_and(|t| self.send(t, &Event::MouseUp { pos, button }));
        self.apply_focus();
        self.refresh_cursor();
        handled
    }

    /// Mouse moved. With a captured widget this is a drag.
    pub fn mouse_moved(&mut self, pos: (f32, f32)) -> bool {
        self.mouse = Some(pos);
        let handled = self.mouse_moved_to(pos);
        // Set on every move, changed or not: another window (or AppKit)
        // may have set its own since.
        let icon = self.cursor_now();
        self.set_cursor(icon);
        handled
    }

    fn mouse_moved_to(&mut self, pos: (f32, f32)) -> bool {
        if let Some(target) = self.capture {
            let h = self.send(target, &Event::MouseDragged { pos });
            self.apply_focus();
            return h;
        }
        let hit = self.hit_test(pos);
        let mut handled = false;
        if hit != self.hover {
            if let Some(old) = self.hover {
                handled |= self.send(old, &Event::MouseExited);
            }
            if let Some(new) = hit {
                handled |= self.send(new, &Event::MouseEntered);
            }
            self.hover = hit;
        }
        if let Some(h) = hit {
            handled |= self.bubble(h, &Event::MouseMoved { pos }).is_some();
        }
        self.track_tooltip(hit, pos);
        self.track_expansion(hit, pos);
        handled
    }

    /// How long the mouse rests on a clipped item before it shows in full:
    /// not at all (D-239; D-230 waited a second).
    const EXPANSION_DELAY: std::time::Duration = std::time::Duration::ZERO;

    /// The mouse moved over `hit`: keep the expansion shown or pending for
    /// the same item, or wait for a new one.
    fn track_expansion(&mut self, hit: Option<WidgetId>, pos: (f32, f32)) {
        let e = hit.and_then(|h| {
            self.node(h)
                .and_then(|n| n.widget.as_ref())
                .and_then(|w| w.expansion(pos))
        });
        let same = |owner: WidgetId, key: u64| {
            hit == Some(owner) && e.as_ref().is_some_and(|e| e.key == key)
        };
        if let Some((_, owner, key)) = self.expansion_shown
            && same(owner, key)
        {
            return;
        }
        if let Some((owner, pending, _)) = &self.expansion_due
            && same(*owner, pending.key)
        {
            return;
        }
        self.hide_expansion();
        if let (Some(h), Some(e)) = (hit, e) {
            let due = Instant::now() + Self::EXPANSION_DELAY;
            self.expansion_due = Some((h, e, due));
            self.rect_timers
                .push((due, Rect::new(pos.0, pos.1, 1.0, 1.0)));
        }
    }

    /// Whether a clipped item is showing in full (D-230).
    pub fn showing_expansion(&self) -> bool {
        self.expansion_shown.is_some()
    }

    /// Close the expansion (and forget a pending one).
    pub fn hide_expansion(&mut self) {
        self.expansion_due = None;
        if let Some((overlay, ..)) = self.expansion_shown.take() {
            self.close_overlay(overlay);
        }
    }

    /// The pending expansion, once the mouse has rested long enough.
    fn show_due_expansion(&mut self) {
        let Some((owner, _, due)) = &self.expansion_due else {
            return;
        };
        if Instant::now() < *due || self.hover != Some(*owner) {
            return;
        }
        let Some((owner, e, _)) = self.expansion_due.take() else {
            return;
        };
        let key = e.key;
        let anchor = e.rect;
        let overlay = self.show_overlay(
            super::widgets::ExpansionView::new(e),
            anchor,
            super::OverlayOptions {
                placement: super::Placement::At,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        self.expansion_shown = Some((overlay, owner, key));
    }

    /// How long the mouse rests before a tooltip shows.
    const TOOLTIP_DELAY: std::time::Duration = crate::theme::motion::TOOLTIP_DELAY;
    /// After leaving a shown tooltip's trigger, how long another trigger
    /// shows its tooltip straight away.
    const TOOLTIP_GRACE: std::time::Duration = crate::theme::motion::TOOLTIP_GRACE;

    /// The mouse moved over `hit`: keep a tooltip that still applies, or
    /// start waiting for the new one (a timer brings a frame then).
    fn track_tooltip(&mut self, hit: Option<WidgetId>, pos: (f32, f32)) {
        // None with screen reader support on (D-916), as IntelliJ's.
        let hit = hit.filter(|_| !crate::accessibility::screen_reader_support());
        let text = hit.and_then(|h| {
            self.node(h)
                .and_then(|n| n.widget.as_ref())
                .and_then(|w| w.tooltip(pos))
        });
        let same_shown = matches!((&self.tooltip_shown, hit, &text),
            (Some((_, id, t)), Some(h), Some(new)) if *id == h && t == new);
        if same_shown {
            return;
        }
        let now = Instant::now();
        let warm_until = if self.tooltip_shown.is_some() {
            Some(now + Self::TOOLTIP_GRACE)
        } else {
            self.tooltip_warm_until.filter(|&until| now < until)
        };
        let warm = warm_until.is_some();
        self.hide_tooltip();
        self.tooltip_warm_until = warm_until;
        match (hit, text) {
            (Some(h), Some(t)) if warm => {
                // Moving from one tooltip to the next: no wait.
                self.tooltip_due = Some((h, t, pos, Instant::now()));
                self.show_due_tooltip();
            }
            (Some(h), Some(t)) => {
                if self
                    .tooltip_due
                    .as_ref()
                    .is_some_and(|(id, old, _, _)| *id == h && *old == t)
                {
                    return;
                }
                let due = Instant::now() + Self::TOOLTIP_DELAY;
                self.tooltip_due = Some((h, t, pos, due));
                self.rect_timers
                    .push((due, Rect::new(pos.0, pos.1, 1.0, 1.0)));
            }
            _ => self.tooltip_due = None,
        }
    }

    /// Close the tooltip (and forget a pending one).
    pub fn hide_tooltip(&mut self) {
        self.tooltip_due = None;
        self.tooltip_warm_until = None;
        if let Some((overlay, ..)) = self.tooltip_shown.take() {
            self.close_overlay(overlay);
        }
    }

    /// The pending tooltip, once the mouse has rested long enough.
    fn show_due_tooltip(&mut self) {
        let Some((id, _, _, due)) = &self.tooltip_due else {
            return;
        };
        if Instant::now() < *due || self.hover != Some(*id) {
            return;
        }
        let Some((id, text, pos, _)) = self.tooltip_due.take() else {
            return;
        };
        // A rail's: larger, beside its button (D-240).
        let rail = self
            .node(id)
            .and_then(|n| n.widget.as_ref())
            .is_some_and(|w| w.rail_tooltip());
        let overlay = if rail {
            let f = self.frame(id);
            self.show_overlay(
                super::widgets::RailTooltip::new(&text),
                f,
                super::OverlayOptions {
                    placement: super::Placement::Side,
                    gap: 6.0,
                    takes_keys_first: false,
                    dismiss_on_outside_click: true,
                    window: Default::default(),
                },
            )
        } else {
            self.show_overlay(
                super::widgets::Tooltip::new(text.clone()),
                Rect::new(pos.0 + 4.0, pos.1 + 4.0, 1.0, 14.0),
                super::OverlayOptions {
                    placement: super::Placement::Below,
                    gap: 2.0,
                    takes_keys_first: false,
                    dismiss_on_outside_click: true,
                    window: Default::default(),
                },
            )
        };
        self.tooltip_shown = Some((overlay, id, text));
    }

    pub fn mouse_left_window(&mut self) {
        self.hide_tooltip();
        self.hide_expansion();
        if let Some(old) = self.hover.take() {
            self.send(old, &Event::MouseExited);
        }
        self.mouse = None;
        self.refresh_cursor();
    }

    /// A trackpad gesture began (its fingers went down): its axis is
    /// decided afresh, unless it's the momentum of the one just ended.
    pub fn scroll_began(&mut self) {
        self.scroll_lock.began(std::time::Instant::now());
    }

    /// A new gesture, whatever the time since the last one: verifiers'
    /// and tests' steps come faster than fingers, and the axis one
    /// settled would drop the next one's other axis (D-364).
    pub fn new_scroll_gesture(&mut self) {
        self.scroll_lock = ScrollLock::default();
    }

    pub fn scroll(&mut self, pos: (f32, f32), dx: f32, dy: f32, precise: bool) -> bool {
        // One axis per gesture (D-364): a code block in a chat message
        // scrolls sideways or the chat scrolls down, never both.
        let (dx, dy) = if precise {
            self.scroll_lock.lock(std::time::Instant::now(), dx, dy)
        } else {
            (dx, dy)
        };
        if dx == 0.0 && dy == 0.0 {
            return true;
        }
        // The rows move from under it.
        self.hide_expansion();
        let Some(hit) = self.hit_test(pos) else {
            return false;
        };
        self.bubble(hit, &Event::Scroll { dx, dy, precise })
            .is_some()
    }

    /// A trackpad's pinch at `pos` (D-542): to the widget under it, then
    /// its ancestors until one takes it.
    pub fn magnify(&mut self, pos: (f32, f32), delta: f32) -> bool {
        if delta == 0.0 {
            return true;
        }
        self.hide_expansion();
        let Some(hit) = self.hit_test(pos) else {
            return false;
        };
        self.bubble(hit, &Event::Magnify { pos, delta }).is_some()
    }

    /// Send an action along the responder chain (ADR 0002): key-taking
    /// overlays (deepest-first), then the first responder and its
    /// ancestors. Returns the widget that handled it. The window and its
    /// delegate come after this (see `KitWindow`).
    /// Offer the focused widget a keystroke the menu bar took
    /// ([`Widget::record_keystroke`]): whether it took it.
    pub fn record_keystroke(&mut self, keystroke: &super::Keystroke) -> bool {
        let Some(id) = self.focus else {
            return false;
        };
        let taken = self
            .call(id, |w, cx| w.record_keystroke(cx, keystroke))
            .is_some_and(|(h, _)| h);
        self.apply_focus();
        taken
    }

    pub fn perform_action(&mut self, action: &Action) -> Option<WidgetId> {
        let firsts: Vec<WidgetId> = self
            .overlays
            .iter()
            .rev()
            .filter(|o| o.options.takes_keys_first)
            .map(|o| o.id)
            .collect();
        for id in firsts {
            if self.focus.and_then(|f| self.overlay_of(f)) == Some(id) {
                continue;
            }
            if let Some(h) = self.perform_into(id, action) {
                self.apply_focus();
                return Some(h);
            }
        }
        let mut cur = self.focus.or(self.root);
        while let Some(id) = cur {
            if self.perform_on(id, action) {
                self.apply_focus();
                return Some(id);
            }
            cur = self.parent(id);
        }
        self.apply_focus();
        None
    }

    fn perform_into(&mut self, id: WidgetId, action: &Action) -> Option<WidgetId> {
        for c in self.children(id).to_vec() {
            if let Some(h) = self.perform_into(c, action) {
                return Some(h);
            }
        }
        self.perform_on(id, action).then_some(id)
    }

    /// `id` performs `action`; whether it handled it. A selection it moved
    /// is shown in the scroll views above it (D-1141).
    fn perform_on(&mut self, id: WidgetId, action: &Action) -> bool {
        let before = self.selection_of(id);
        let handled = self
            .call(id, |w, cx| w.perform(cx, action))
            .is_some_and(|(h, f)| h || f);
        if handled {
            self.reveal_moved_selection(id, before);
        }
        handled
    }

    /// A widget's selection (`Widget::selection_rect`), from its frame's
    /// top left.
    fn selection_of(&self, id: WidgetId) -> Option<Rect> {
        self.node(id)
            .and_then(|n| n.widget.as_ref())
            .and_then(|w| w.selection_rect())
    }

    /// After `id` handled an action or key: if its selection moved (it was
    /// `before`), every scroll view above it shows it (D-1141). Only when
    /// it moved, so a command on a selection scrolled away (Copy) leaves
    /// the view where it is.
    fn reveal_moved_selection(&mut self, id: WidgetId, before: Option<Rect>) {
        if let Some(r) = self.selection_of(id)
            && Some(r) != before
        {
            let f = self.frame(id);
            self.reveal_rect(id, Rect::new(f.x + r.x, f.y + r.y, r.w, r.h));
        }
    }

    /// Who would handle `action` right now, walking the same chain
    /// (`validateMenuItem:`). `None` = nothing in the widget tree.
    pub fn validate_action(&self, action: &Action) -> Option<WidgetId> {
        let valid = |id: WidgetId| {
            self.node(id)
                .and_then(|n| n.widget.as_ref())
                .is_some_and(|w| w.validate(action))
        };
        fn deepest(
            tree: &WidgetTree,
            id: WidgetId,
            valid: &dyn Fn(WidgetId) -> bool,
        ) -> Option<WidgetId> {
            for &c in tree.children(id) {
                if let Some(h) = deepest(tree, c, valid) {
                    return Some(h);
                }
            }
            valid(id).then_some(id)
        }
        for o in self
            .overlays
            .iter()
            .rev()
            .filter(|o| o.options.takes_keys_first)
        {
            if let Some(h) = deepest(self, o.id, &valid) {
                return Some(h);
            }
        }
        let mut cur = self.focus.or(self.root);
        while let Some(id) = cur {
            if valid(id) {
                return Some(id);
            }
            cur = self.parent(id);
        }
        None
    }

    /// Key and IME events go to the first responder, then up the chain.
    pub fn key_event(&mut self, event: &Event) -> bool {
        self.hide_tooltip();
        self.hide_expansion();
        // Overlays that take keys first (topmost first), e.g. a completion
        // lookup; an overlay containing the focus already gets it below.
        let firsts: Vec<WidgetId> = self
            .overlays
            .iter()
            .rev()
            .filter(|o| o.options.takes_keys_first)
            .map(|o| o.id)
            .collect();
        for id in firsts {
            if self.focus.and_then(|f| self.overlay_of(f)) == Some(id) {
                continue;
            }
            if self.send_into(id, event) {
                self.apply_focus();
                self.apply_pending_close();
                return true;
            }
        }
        let Some(focus) = self.focus.or(self.root) else {
            return false;
        };
        // A key that moves the selection (a speed search's match, D-1141):
        // shown in the scroll views above.
        let before = self.selection_of(focus);
        let by = self.bubble(focus, event);
        if by == Some(focus) {
            self.reveal_moved_selection(focus, before);
        }
        let handled = by.is_some();
        self.apply_focus();
        self.apply_pending_close();
        handled
    }

    /// A key let go: to the first responder, no further. It isn't typing or
    /// a command, so it leaves tooltips and overlays be.
    pub fn key_released(&mut self, key: &winit::keyboard::Key) -> bool {
        let Some(focus) = self.focus else {
            return false;
        };
        let handled = self.send(focus, &Event::KeyUp(key.clone()));
        self.apply_focus();
        self.apply_pending_close();
        handled
    }

    /// Move focus to the next (or previous) focusable widget in tree order,
    /// AppKit's key view loop.
    pub fn focus_next(&mut self, reverse: bool) {
        let mut order = Vec::new();
        if let Some(root) = self.root {
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                let node = self.node(id).unwrap();
                if node.gone() {
                    continue;
                }
                if node.widget.as_ref().is_some_and(|w| w.accepts_focus()) {
                    order.push(id);
                }
                stack.extend(node.children.iter().rev());
            }
        }
        if order.is_empty() {
            return;
        }
        let pos = self.focus.and_then(|f| order.iter().position(|&o| o == f));
        let next = match (pos, reverse) {
            (Some(p), false) => order[(p + 1) % order.len()],
            (Some(p), true) => order[(p + order.len() - 1) % order.len()],
            (None, false) => order[0],
            (None, true) => *order.last().unwrap(),
        };
        self.pending_focus = Some(Some(next));
        self.apply_focus();
    }

    pub fn set_focus(&mut self, id: Option<WidgetId>) {
        self.pending_focus = Some(id);
        self.apply_focus();
    }

    /// [`set_focus`](Self::set_focus) without scrolling to the widget:
    /// for focus handed to a widget that stands in for the focused one
    /// (a chat row rebuilt, D-1160), which may not be laid out yet.
    pub fn set_focus_in_place(&mut self, id: Option<WidgetId>) {
        self.reveal_focus = false;
        self.set_focus(id);
        self.reveal_focus = true;
    }

    /// Apply a focus change requested during dispatch.
    pub(crate) fn apply_focus(&mut self) {
        // Overlays closed during dispatch (Escape, accept) go away now,
        // and rects asked to be shown are (an action's too, not just an
        // event's; D-1140).
        if !self.pending_close.is_empty() || !self.pending_reveal.is_empty() {
            self.apply_pending_close();
        }
        let Some(new) = self.pending_focus.take() else {
            return;
        };
        if new == self.focus {
            return;
        }
        // The current first responder may refuse to resign.
        if let Some(old) = self.focus
            && self
                .node(old)
                .and_then(|n| n.widget.as_ref())
                .is_some_and(|w| !w.can_resign_focus())
        {
            return;
        }
        let new = new.filter(|&id| {
            self.node(id)
                .and_then(|n| n.widget.as_ref())
                .is_some_and(|w| w.accepts_focus())
        });
        // Widgets redraw their own focus indication on FocusGained/Lost
        // (like AppKit's focus ring invalidation), so a focus change in a
        // big list only repaints the selected row, not the whole list.
        if let Some(old) = self.focus.take() {
            self.send(old, &Event::FocusLost);
        }
        self.focus = new;
        if let Some(new) = new {
            self.send(new, &Event::FocusGained);
            if self.reveal_focus {
                self.reveal(new);
            }
        }
        self.a11y_dirty = true;
    }

    /// Scroll every scroll container above `id` so `rect` (window px, a
    /// part of `id`) is visible.
    pub fn reveal_rect(&mut self, id: WidgetId, rect: Rect) {
        let mut cur = self.parent(id);
        let mut rect = rect;
        while let Some(anc) = cur {
            let before = self.frame(id);
            self.call(anc, |w, cx| w.scroll_to_reveal(cx, rect));
            // The scroll moved `id`'s frame: move the rect with it.
            let after = self.frame(id);
            rect = Rect::new(
                rect.x + after.x - before.x,
                rect.y + after.y - before.y,
                rect.w,
                rect.h,
            );
            cur = self.parent(anc);
        }
    }

    /// Scroll every scroll container above `id` so it's visible
    /// (`scrollRectToVisible:` up the hierarchy).
    pub fn reveal(&mut self, id: WidgetId) {
        let mut cur = self.parent(id);
        while let Some(anc) = cur {
            let rect = self.frame(id);
            self.call(anc, |w, cx| w.scroll_to_reveal(cx, rect));
            cur = self.parent(anc);
        }
    }

    /// The first responder takes `keystroke` (mapped to `actions`) as a
    /// key event instead ([`Widget::claims_keystroke`]).
    pub fn focus_claims_keystroke(
        &self,
        keystroke: &super::Keystroke,
        actions: &[super::Action],
    ) -> bool {
        self.focus
            .and_then(|f| self.node(f))
            .and_then(|n| n.widget.as_ref())
            .is_some_and(|w| w.claims_keystroke(keystroke, actions))
    }

    /// The first responder accepts text input (so IME should be enabled).
    pub fn focus_accepts_text(&self) -> bool {
        self.focus
            .and_then(|f| self.node(f))
            .and_then(|n| n.widget.as_ref())
            .is_some_and(|w| w.accepts_text_input())
    }

    pub fn focus_ime_rect(&self) -> Option<Rect> {
        self.focus
            .and_then(|f| self.node(f))
            .and_then(|n| n.widget.as_ref())
            .and_then(|w| w.ime_cursor_rect())
    }

    // ── Frames ──────────────────────────────────────────────────────────

    /// Fire due timers and advance animating widgets. Returns true while
    /// any widget is still animating.
    pub fn update(&mut self, dt: f32) -> bool {
        // Answers that arrived (D-782): a widget gone since is skipped.
        let answers = std::mem::take(&mut *self.answers.borrow_mut());
        for (id, answer) in answers {
            self.call(id, answer);
        }
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) = self.timers.drain(..).partition(|t| t.0 <= now);
        self.timers = later;
        for (_, id) in due {
            // With what it draws outside its frame (D-266: a row rising
            // into place draws below it).
            let area = self.drawn_area(id);
            self.invalidate(area);
        }
        let (due, later): (Vec<_>, Vec<_>) = self.rect_timers.drain(..).partition(|t| t.0 <= now);
        self.rect_timers = later;
        for (_, r) in due {
            self.invalidate(r);
        }
        for r in self.carets.due(now) {
            self.push_damage(r);
        }
        self.show_due_tooltip();
        self.show_due_expansion();
        for id in self.animating.clone() {
            let still = self
                .call(id, |w, cx| w.update(cx, dt))
                .is_some_and(|(a, _)| a);
            if !still {
                self.animating.remove(&id);
            }
        }
        let popups = self.step_overlays();
        self.apply_focus();
        !self.animating.is_empty() || popups
    }

    /// Draw everything that intersects the damaged rects. Returns what was
    /// drawn: `None` = the whole window; `Some(rects)` = only those rects
    /// (logical px; empty = nothing changed, so no frame is needed).
    pub fn paint(&mut self, scene: &mut Scene, text: &mut TextSystem) -> Option<Vec<Rect>> {
        if self.full_redraw {
            self.caret_back();
        }
        let only_carets = !std::mem::take(&mut self.carets.changed);
        let drawing = self.has_damage();
        let regions = self.paint_damage(scene, text);
        if drawing {
            self.carets.after_frame(Instant::now(), only_carets, scene);
        }
        // After drawing: many widgets place their links as they draw.
        if self.mouse.is_some() && regions.as_ref().is_none_or(|r| !r.is_empty()) {
            self.refresh_cursor();
        }
        regions
    }

    fn paint_damage(&mut self, scene: &mut Scene, text: &mut TextSystem) -> Option<Vec<Rect>> {
        let full = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        // Windowed overlays (D-427) that this damage reaches (anywhere:
        // they may be past this window's edges) paint again in theirs.
        if self.overlay_windows {
            let marks: Vec<WidgetId> = self
                .overlays
                .iter()
                .chain(&self.closing)
                .filter(|o| self.windowed(&o.options))
                .map(|o| o.id)
                .filter(|&id| {
                    let r = self.overdraw_rect(id);
                    self.full_redraw || self.damage.iter().any(|d| intersects(d, &r))
                })
                .collect();
            self.overlay_dirty.extend(marks);
        }
        if !self.full_redraw {
            self.widen_damage_for_backdrops();
        }
        let regions = if self.full_redraw {
            self.blits.clear();
            None
        } else {
            let rects: Vec<Rect> = self
                .damage
                .iter()
                .map(|d| d.intersect(&full))
                .filter(|r| r.w > 0.0 && r.h > 0.0)
                .collect();
            if rects.is_empty() {
                self.damage.clear();
                return Some(rects);
            }
            Some(rects)
        };
        self.full_redraw = false;
        self.damage.clear();
        let Some(root) = self.root else {
            return regions;
        };
        let rects = regions.clone().unwrap_or_else(|| vec![full]);
        // The clip stack holds one rect: use the bounding box. The host's
        // per-rect scissors keep pixels outside the rects untouched.
        let bbox = rects.iter().copied().reduce(union).unwrap();
        scene.push_clip(bbox);
        // A partial repaint: what's drawn outside the rects is dropped as
        // it's submitted (D-366).
        if regions.is_some() {
            scene.set_damage(&rects);
        }
        let mut timers = std::mem::take(&mut self.timers);
        let mut rect_timers = std::mem::take(&mut self.rect_timers);
        self.draw_node(root, &rects, scene, text, &mut timers, &mut rect_timers);
        // Overlays paint above everything, each on its own layer; those in
        // windows of their own paint there (D-427).
        // Those closing (D-1139) under those open, as they were.
        let shown: Vec<WidgetId> = self
            .closing
            .iter()
            .chain(&self.overlays)
            .filter(|o| !self.windowed(&o.options))
            .map(|o| o.id)
            .collect();
        for id in shown {
            let area = self.overdraw_rect(id);
            if rects.iter().any(|r| intersects(r, &area)) {
                scene.push_layer();
                // Appearing or going (D-1139): faded and scaled as one.
                let look = self.appearance(id);
                if let Some((opacity, k, from)) = look {
                    scene.push_group_scaled(area, opacity, (0.0, 0.0), k, from);
                }
                self.draw_node(id, &rects, scene, text, &mut timers, &mut rect_timers);
                if look.is_some() {
                    scene.pop_group();
                }
            }
        }
        timers.append(&mut self.timers);
        self.timers = timers;
        rect_timers.append(&mut self.rect_timers);
        self.rect_timers = rect_timers;
        scene.pop_clip();
        regions
    }

    fn child_frames(&self, id: WidgetId) -> Vec<Rect> {
        self.node(id)
            .map(|n| {
                n.children
                    .iter()
                    .filter_map(|&c| self.node(c).map(|n| n.frame))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn draw_node(
        &mut self,
        id: WidgetId,
        regions: &[Rect],
        scene: &mut Scene,
        text: &mut TextSystem,
        timers: &mut Vec<(Instant, WidgetId)>,
        rect_timers: &mut Vec<(Instant, Rect)>,
    ) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        if node.gone() {
            return;
        }
        let frame = node.frame;
        let Some(mut widget) = node.widget.take() else {
            return;
        };
        let clips = widget.clips_to_bounds();
        // A widget may draw `overdraw` px outside its frame (focus rings,
        // shadows): cull and clip to that, not the bare frame.
        let m = widget.overdraw();
        let area = Rect::new(
            frame.x - m,
            frame.y - m,
            frame.w + 2.0 * m,
            frame.h + 2.0 * m,
        );
        if clips && !regions.iter().any(|r| intersects(&area, r)) {
            self.node_mut(id).unwrap().widget = Some(widget);
            return;
        }
        if clips {
            scene.push_clip(area);
        }
        // Drawn as one image (D-266): it and its children into a texture,
        // composited at its opacity and offset.
        let composite = widget.composite();
        if let Some(c) = composite {
            scene.push_group(area, c.opacity, c.offset);
        }
        let child_frames = self.child_frames(id);
        let mut carets = std::mem::take(&mut self.carets.drawn);
        let mut cx = DrawCx {
            scene,
            text,
            scale: self.scale,
            bounds: frame,
            focused: self.focus == Some(id),
            hovered: self.hover == Some(id),
            window_focused: self.window_focused,
            id,
            timers,
            rect_timers,
            carets: &mut carets,
            child_frames,
            remeasure: false,
        };
        let started = crate::host::trace_stalls().then(std::time::Instant::now);
        widget.draw(&mut cx);
        let remeasure = cx.remeasure;
        self.carets.drawn = carets;
        if let Some(t) = started {
            let ms = t.elapsed().as_secs_f32() * 1000.0;
            if ms > SLOW_DRAW_MS {
                eprintln!(
                    "slow draw: {} took {ms:.1} ms ({:.0}x{:.0})",
                    widget.type_name(),
                    frame.w,
                    frame.h
                );
            }
        }
        let children = {
            let node = self.node_mut(id).unwrap();
            node.widget = Some(widget);
            node.children.clone()
        };
        if remeasure {
            self.measure_again(id);
        }
        for c in children {
            self.draw_node(c, regions, scene, text, timers, rect_timers);
        }
        // Above the children (overlay scrollbars).
        if let Some(mut widget) = self.node_mut(id).and_then(|n| n.widget.take()) {
            let child_frames = self.child_frames(id);
            let mut carets = std::mem::take(&mut self.carets.drawn);
            let mut cx = DrawCx {
                scene,
                text,
                scale: self.scale,
                bounds: frame,
                focused: self.focus == Some(id),
                hovered: self.hover == Some(id),
                window_focused: self.window_focused,
                id,
                timers,
                rect_timers,
                carets: &mut carets,
                child_frames,
                remeasure: false,
            };
            widget.draw_over(&mut cx);
            self.carets.drawn = carets;
            self.node_mut(id).unwrap().widget = Some(widget);
        }
        if composite.is_some() {
            scene.pop_group();
        }
        if clips {
            scene.pop_clip();
        }
    }

    // ── Accessibility ───────────────────────────────────────────────────

    pub fn take_accessibility_dirty(&mut self) -> bool {
        std::mem::take(&mut self.a11y_dirty)
    }

    /// Build the full accessibility tree from the widget tree.
    pub fn accessibility(&mut self, window_label: &str) -> TreeUpdate {
        let window_id = NodeId(u64::MAX - 1);
        let mut nodes = Vec::new();
        let mut focus = window_id;
        let mut window = accesskit::Node::new(Role::Window);
        window.set_label(window_label);
        if let Some(root) = self.root {
            let mut children = vec![root.node_id()];
            self.access_node(root, &mut nodes, &mut focus);
            for id in self.overlays() {
                children.push(id.node_id());
                self.access_node(id, &mut nodes, &mut focus);
            }
            window.set_children(children);
        }
        nodes.push((window_id, window));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(window_id)),
            tree_id: TreeId::ROOT,
            focus,
        }
    }

    fn access_node(
        &mut self,
        id: WidgetId,
        out: &mut Vec<(NodeId, accesskit::Node)>,
        focus: &mut NodeId,
    ) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        let frame = node.frame;
        let children = node.children.clone();
        let Some(mut widget) = node.widget.take() else {
            return;
        };
        let children: Vec<WidgetId> = children
            .into_iter()
            .filter(|&c| !self.is_hidden(c))
            .collect();
        let mut ak = accesskit::Node::new(Role::GenericContainer);
        let mut cx = AccessCx {
            node: &mut ak,
            scale: self.scale,
            bounds: frame,
            id,
            virtual_children: Vec::new(),
            focus_virtual: None,
        };
        let bounds = cx.rect(frame);
        widget.accessibility(&mut cx);
        let virtuals = std::mem::take(&mut cx.virtual_children);
        let focus_virtual = cx.focus_virtual;
        self.node_mut(id).unwrap().widget = Some(widget);
        if ak.bounds().is_none() {
            ak.set_bounds(bounds);
        }
        let mut child_ids: Vec<NodeId> = children.iter().map(|c| c.node_id()).collect();
        // A virtual child another names as its child (a toolbar's button,
        // a list's row in a widget holding both, D-782) is that one's,
        // not the widget's.
        let nested: HashSet<NodeId> = virtuals
            .iter()
            .flat_map(|(_, n)| n.children().iter().copied())
            .collect();
        for (local, vnode) in virtuals {
            let vid = id.virtual_node_id(local);
            if !nested.contains(&vid) {
                child_ids.push(vid);
            }
            out.push((vid, vnode));
        }
        ak.set_children(child_ids);
        if self.focus == Some(id) {
            *focus = match focus_virtual {
                Some(local) => id.virtual_node_id(local),
                None => id.node_id(),
            };
        }
        out.push((id.node_id(), ak));
        for c in children {
            self.access_node(c, out, focus);
        }
    }

    /// What a widget tells assistive technology it is called (its
    /// `accessibility()` label), as a keyboard focus that stands in for it
    /// says (D-915).
    pub fn accessibility_label(&mut self, id: WidgetId) -> Option<String> {
        let node = self.node_mut(id)?;
        let frame = node.frame;
        let mut widget = node.widget.take()?;
        let mut ak = accesskit::Node::new(Role::GenericContainer);
        let mut cx = AccessCx {
            node: &mut ak,
            scale: self.scale,
            bounds: frame,
            id,
            virtual_children: Vec::new(),
            focus_virtual: None,
        };
        widget.accessibility(&mut cx);
        self.node_mut(id).unwrap().widget = Some(widget);
        ak.label().map(str::to_string)
    }

    /// Route an assistive-technology action to its widget.
    pub fn accessibility_action(&mut self, request: &accesskit::ActionRequest) -> bool {
        let raw = request.target_node.0;
        let (index, virtual_child) = if raw & (1 << 63) != 0 {
            (((raw >> 32) & 0x7fff_ffff) as u32, Some(raw as u32))
        } else {
            (raw as u32, None)
        };
        let Some(slot) = self.slots.get(index as usize) else {
            return false;
        };
        let id = WidgetId {
            index,
            generation: slot.generation,
        };
        if request.action == accesskit::Action::Focus && virtual_child.is_none() {
            self.set_focus(Some(id));
        }
        let handled = self
            .call(id, |w, cx| {
                w.accessibility_action(cx, request.action, virtual_child)
            })
            .is_some_and(|(h, _)| h);
        self.apply_focus();
        self.a11y_dirty = true;
        handled
    }
}

#[cfg(test)]
mod tests {

    /// Overlays in windows of their own (D-427): placed within the screen,
    /// past the window's edge; not drawn in the window; marked to paint
    /// again when damaged; painted at their window's origin. Window-filling
    /// ones stay in the window.
    #[test]
    fn windowed_overlays_reach_past_the_window_and_paint_apart() {
        use crate::kit::widgets::{ContextMenu, MenuRow, Panel};
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style::default()));
        tree.set_root(root);
        tree.set_overlay_windows(true);
        // The screen reaches 600 px right of the 400 px window.
        tree.set_screen(Some(Rect::new(-100.0, -50.0, 1100.0, 800.0)));
        let rows = (0..3)
            .map(|i| MenuRow::new(format!("Row {i}"), i).into())
            .collect();
        let menu = ContextMenu::show(&mut tree, rows, (380.0, 20.0), Default::default());
        let mut text = TextSystem::new();
        tree.layout((400.0, 300.0), 2.0, &mut text);
        let f = tree.frame(menu);
        assert_eq!(f.x, 380.0, "past the window's right edge, not pulled in");
        assert_eq!(tree.windowed_overlays().len(), 1);
        // The window's paint leaves it out, and marks it to paint.
        let mut scene = Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        assert!(tree.overlay_dirty(menu));
        assert_eq!(scene.quads().count(), 0, "not drawn in the window");
        // Its own paint: at its window's origin.
        let mut own = Scene::new(2.0);
        tree.paint_overlay(menu, &mut own, &mut text);
        assert!(!tree.overlay_dirty(menu));
        // Its body (past its shadow): the frame's size, at 0, 0.
        assert!(
            own.quads().any(|q| q.bounds.x.abs() < 0.5
                && q.bounds.y.abs() < 0.5
                && (q.bounds.w - f.w).abs() < 0.5
                && (q.bounds.h - f.h).abs() < 0.5),
            "drawn at its window's origin"
        );
        // Damage over it marks it again.
        tree.invalidate(Rect::new(f.x + 5.0, f.y + 5.0, 4.0, 4.0));
        tree.paint(&mut scene, &mut text);
        assert!(tree.overlay_dirty(menu));
        // In the window again (as headless): clamped inside it.
        tree.set_overlay_windows(false);
        tree.layout((400.0, 300.0), 2.0, &mut text);
        let g = tree.frame(menu);
        assert!(g.x + g.w <= 400.0, "kept inside: {g:?}");
        assert!(tree.windowed_overlays().is_empty());
    }

    /// What's in sight of a widget: its frame within what clips it; nothing
    /// when it's past that, hidden, or not in the window.
    #[test]
    fn a_widgets_visible_frame() {
        use crate::kit::widgets::Panel;
        let sized = |h: f32| taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::length(100.0),
                height: taffy::Dimension::length(h),
            },
            flex_direction: taffy::FlexDirection::Column,
            flex_shrink: 0.0,
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style::default()));
        tree.set_root(root);
        let clip = tree.add_child(root, Panel::new(sized(50.0)).clipping());
        let rows: Vec<_> = (0..3)
            .map(|_| tree.add_child(clip, Panel::new(sized(30.0))))
            .collect();
        tree.layout((400.0, 300.0), 1.0, &mut TextSystem::new());
        let seen = |tree: &WidgetTree, k: usize| tree.visible_frame(rows[k]).map(|r| (r.y, r.h));
        assert_eq!(seen(&tree, 0), Some((0.0, 30.0)));
        assert_eq!(seen(&tree, 1), Some((30.0, 20.0)), "cut at the clip");
        assert_eq!(seen(&tree, 2), None, "past it");
        tree.set_hidden(clip, true);
        assert_eq!(seen(&tree, 0), None, "in something hidden");
        tree.set_hidden(clip, false);
        tree.detach(clip);
        assert_eq!(seen(&tree, 0), None, "not in the window");
    }

    #[test]
    fn a_gesture_scrolls_one_axis() {
        use std::time::{Duration, Instant};
        let ms = |n| Duration::from_millis(n);
        let t = Instant::now();
        let mut l = ScrollLock::default();
        // Mostly down: the sideways drift is dropped, even when a later
        // event leans sideways.
        assert_eq!(l.lock(t, 1.0, 3.0), (0.0, 3.0));
        assert_eq!(l.lock(t + ms(16), 2.0, 2.0), (0.0, 2.0));
        assert_eq!(l.lock(t + ms(32), 6.0, 1.0), (0.0, 1.0));
        // Momentum (a "began" as the fingers lift) keeps it.
        l.began(t + ms(40));
        assert_eq!(l.lock(t + ms(48), 5.0, 1.0), (0.0, 1.0));
        // A new gesture after a pause decides again: across.
        let t2 = t + ms(400);
        l.began(t2);
        assert_eq!(l.lock(t2, 3.0, 1.0), (3.0, 0.0));
        assert_eq!(l.lock(t2 + ms(16), 1.0, 4.0), (1.0, 0.0));
        // So does one after a pause with no "began" (a mouse's wheel).
        assert_eq!(l.lock(t2 + ms(400), 0.0, 5.0), (0.0, 5.0));
    }
    use std::cell::RefCell;
    use std::rc::Rc;

    use taffy::{Dimension, FlexDirection, Style};

    use super::*;

    /// One widget resized in a big window: the layout restyles it (and
    /// what the tree changed), not all 20,000 (D-1797295853).
    /// `cargo test --release -p oxide-ui --lib bench_one_change_in_a_big_window -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_one_change_in_a_big_window() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let probe = |size| Probe {
            name: "p",
            size,
            focusable: false,
            handles: false,
            log: log.clone(),
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(Probe {
            name: "root",
            size: None,
            focusable: false,
            handles: false,
            log: log.clone(),
        });
        tree.set_root(root);
        let mut leaves = Vec::new();
        for _ in 0..2_000 {
            let row = tree.add_child(root, probe(None));
            for _ in 0..10 {
                leaves.push(tree.add_child(row, probe(Some((4.0, 4.0)))));
            }
        }
        let mut text = TextSystem::new();
        tree.layout((1200.0, 800.0), 2.0, &mut text);
        let mut times = Vec::new();
        for step in 0..200 {
            let leaf = leaves[step * 97 % leaves.len()];
            tree.get_mut::<Probe>(leaf).unwrap().size = Some((4.0 + (step % 3) as f32, 4.0));
            let t = std::time::Instant::now();
            tree.layout((1200.0, 800.0), 2.0, &mut text);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "one change in {} widgets: layout median {:.3} ms (max {:.3})",
            leaves.len() + 2_001,
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }

    /// A box of fixed size that records events it sees.
    struct Probe {
        name: &'static str,
        size: Option<(f32, f32)>,
        focusable: bool,
        handles: bool,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Widget for Probe {
        fn style(&self) -> Style {
            match self.size {
                Some((w, h)) => Style {
                    size: taffy::Size {
                        width: Dimension::length(w),
                        height: Dimension::length(h),
                    },
                    ..Default::default()
                },
                None => Style {
                    flex_direction: FlexDirection::Row,
                    ..Default::default()
                },
            }
        }
        fn draw(&mut self, _cx: &mut DrawCx) {
            self.log.borrow_mut().push(format!("draw {}", self.name));
        }
        fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
            let kind = match event {
                Event::MouseDown { .. } => "down",
                Event::KeyDown(_) => "key",
                Event::FocusGained => "focus+",
                Event::FocusLost => "focus-",
                Event::MouseEntered => "enter",
                Event::MouseExited => "exit",
                _ => return false,
            };
            self.log.borrow_mut().push(format!("{kind} {}", self.name));
            self.handles
        }
        fn accepts_focus(&self) -> bool {
            self.focusable
        }
        fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
            self.log
                .borrow_mut()
                .push(format!("{action} {}", self.name));
            self.handles
        }
        fn validate(&self, _action: &Action) -> bool {
            self.handles
        }
        crate::impl_as_any!();
    }

    struct Fixture {
        tree: WidgetTree,
        root: WidgetId,
        a: WidgetId,
        b: WidgetId,
        b1: WidgetId,
        log: Rc<RefCell<Vec<String>>>,
        text: TextSystem,
    }

    /// root (row) = [a 100x50, b (row) = [b1 40x40]]
    fn fixture() -> Fixture {
        let log = Rc::new(RefCell::new(Vec::new()));
        let probe = |name, size, focusable, handles| Probe {
            name,
            size,
            focusable,
            handles,
            log: log.clone(),
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(probe("root", None, false, true));
        tree.set_root(root);
        let a = tree.add_child(root, probe("a", Some((100.0, 50.0)), true, true));
        let b = tree.add_child(root, probe("b", None, false, false));
        let b1 = tree.add_child(b, probe("b1", Some((40.0, 40.0)), true, false));
        let mut text = TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        Fixture {
            tree,
            root,
            a,
            b,
            b1,
            log,
            text,
        }
    }

    /// A widget showing a native layer over all its frame (D-347).
    struct Layered;

    impl Widget for Layered {
        fn style(&self) -> Style {
            Style {
                size: taffy::Size {
                    width: Dimension::length(40.0),
                    height: Dimension::length(40.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }
        }
        fn draw(&mut self, _cx: &mut DrawCx) {}
        fn native_layer(&self, frame: Rect, _scale: f32) -> Option<crate::kit::NativeLayer> {
            Some(crate::kit::NativeLayer {
                id: 9,
                rect: frame,
                size: (40.0, 40.0),
                opacity: 1.0,
                corner_radius: 0.0,
            })
        }
        crate::impl_as_any!();
    }

    /// Native layers show where their widgets are, clipped by their
    /// ancestors, around popups, and not at all when hidden (D-347).
    #[test]
    fn native_layers_are_clipped_and_cut_around_popups() {
        use crate::kit::OverlayOptions;
        let mut f = fixture();
        assert!(f.tree.native_layers().is_empty());
        // In b, after a (100 px wide): all of it shows.
        let l = f.tree.add_child(f.b, Layered);
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        let r = f.tree.frame(l);
        let placed = f.tree.native_layers();
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].layer.rect, r);
        assert_eq!(placed[0].pieces, vec![r]);
        // A popup over its top left corner: the rest shows, around it.
        let popup = f.tree.show_overlay(
            Probe {
                name: "popup",
                size: Some((10.0, 10.0)),
                focusable: false,
                handles: false,
                log: f.log.clone(),
            },
            Rect::new(r.x, r.y, 1.0, 1.0),
            OverlayOptions::default(),
        );
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        let hole = f.tree.frame(popup);
        let pieces = &f.tree.native_layers()[0].pieces;
        let area: f32 = pieces.iter().map(|p| p.w * p.h).sum();
        let covered = r.intersect(&hole);
        assert!(covered.w > 0.0 && covered.h > 0.0, "{hole:?} {r:?}");
        assert_eq!(area, r.w * r.h - covered.w * covered.h);
        assert!(
            pieces
                .iter()
                .all(|p| p.intersect(&hole).w * p.intersect(&hole).h == 0.0)
        );
        f.tree.close_overlay(popup);
        // Hidden with its parent: nothing.
        f.tree.set_hidden(f.b, true);
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert!(f.tree.native_layers().is_empty());
    }

    /// A click on nothing focusable that nothing acts on resigns focus;
    /// one on a button that acts on it keeps it (D-282).
    #[test]
    fn a_click_on_nothing_focusable_resigns_focus() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let probe = |name, size, focusable, handles| Probe {
            name,
            size,
            focusable,
            handles,
            log: log.clone(),
        };
        let mut tree = WidgetTree::new();
        // The background (row) acts on no clicks.
        let root = tree.add(probe("root", None, false, false));
        tree.set_root(root);
        let field = tree.add_child(root, probe("field", Some((100.0, 50.0)), true, false));
        let button = tree.add_child(root, probe("button", Some((40.0, 40.0)), false, true));
        tree.layout((400.0, 300.0), 1.0, &mut TextSystem::new());
        let at = |tree: &WidgetTree, w| {
            let f = tree.frame(w);
            (f.x + 5.0, f.y + 5.0)
        };
        tree.mouse_down(at(&tree, field), MouseButton::Left, 1);
        tree.mouse_up(at(&tree, field), MouseButton::Left);
        assert_eq!(tree.focused(), Some(field));
        tree.mouse_down(at(&tree, button), MouseButton::Left, 1);
        tree.mouse_up(at(&tree, button), MouseButton::Left);
        assert_eq!(tree.focused(), Some(field), "a button keeps it");
        log.borrow_mut().clear();
        tree.mouse_down((300.0, 250.0), MouseButton::Left, 1);
        tree.mouse_up((300.0, 250.0), MouseButton::Left);
        assert_eq!(tree.focused(), None, "the background takes it away");
        assert!(
            log.borrow().iter().any(|l| l == "focus- field"),
            "{:?}",
            log.borrow()
        );
    }

    #[test]
    fn tooltips_show_after_a_rest_and_close_on_moving_or_keys() {
        struct Tipped;
        impl Widget for Tipped {
            fn style(&self) -> Style {
                Style {
                    size: taffy::Size {
                        width: Dimension::length(40.0),
                        height: Dimension::length(40.0),
                    },
                    ..Default::default()
                }
            }
            fn draw(&mut self, _cx: &mut DrawCx) {}
            fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
                Some("Project  ⌘1".into())
            }
            crate::impl_as_any!();
        }
        let mut tree = WidgetTree::new();
        let root = tree.add(Tipped);
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((200.0, 200.0), 1.0, &mut text);
        tree.mouse_moved((10.0, 10.0));
        tree.update(0.0);
        assert!(tree.overlays().is_empty(), "not straight away");
        assert!(tree.next_timer().is_some(), "a frame is due for it");
        std::thread::sleep(WidgetTree::TOOLTIP_DELAY + std::time::Duration::from_millis(30));
        tree.update(0.0);
        assert_eq!(tree.overlays().len(), 1, "after resting");
        // Moving within the widget keeps it; a key closes it.
        tree.mouse_moved((12.0, 10.0));
        assert_eq!(tree.overlays().len(), 1);
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("x".into())));
        assert!(tree.overlays().is_empty());
        // Resting on after the key: it stays closed until the mouse moves.
        std::thread::sleep(WidgetTree::TOOLTIP_DELAY + std::time::Duration::from_millis(30));
        tree.update(0.0);
        assert!(tree.overlays().is_empty());
    }

    /// At the window's foot a tooltip shows above the cursor, reaching
    /// 2 px below it, and a long one is pushed left over it. Moving over
    /// the same widget, onto the tooltip too, keeps it, the same overlay
    /// where it was (D-278), until the mouse is on something else.
    #[test]
    fn a_tooltip_over_the_cursor_stays_put_as_the_mouse_moves() {
        struct Tipped;
        impl Widget for Tipped {
            fn style(&self) -> Style {
                Style {
                    size: taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }
            }
            fn draw(&mut self, _cx: &mut DrawCx) {}
            fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
                Some("5-hour limit: 46% used, resets in 3h 12m, a long tooltip".into())
            }
            crate::impl_as_any!();
        }
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style {
            flex_direction: FlexDirection::Row,
            justify_content: taffy::JustifyContent::FLEX_END,
            align_items: taffy::AlignItems::FLEX_END,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }));
        let corner = tree.add_child(
            root,
            crate::kit::widgets::Panel::new(Style {
                size: taffy::Size {
                    width: Dimension::length(40.0),
                    height: Dimension::length(20.0),
                },
                ..Default::default()
            }),
        );
        let tipped = tree.add_child(corner, Tipped);
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 200.0), 1.0, &mut text);
        tree.mouse_moved((280.0, 190.0));
        std::thread::sleep(WidgetTree::TOOLTIP_DELAY + std::time::Duration::from_millis(30));
        tree.update(0.0);
        tree.layout((300.0, 200.0), 1.0, &mut text);
        let shown = tree.overlays();
        assert_eq!(shown.len(), 1);
        let f = tree.frame(shown[0]);
        for k in 1..=6 {
            // Up and right over the widget, into the tooltip's rect.
            let pos = (280.0 + k as f32, 190.0 - k as f32);
            let inside =
                |(x, y): (f32, f32)| x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h;
            assert!(k < 3 || inside(pos), "over the tooltip: {f:?}");
            tree.mouse_moved(pos);
            tree.layout((300.0, 200.0), 1.0, &mut text);
            assert_eq!(tree.hovered(), Some(tipped), "the mouse goes through it");
            assert_eq!(tree.overlays(), shown, "the same tooltip");
            assert_eq!(tree.frame(shown[0]), f, "where it was");
        }
        tree.mouse_moved((10.0, 10.0));
        assert!(tree.overlays().is_empty(), "off it: closed");
    }

    #[test]
    fn the_next_tooltip_shows_at_once_soon_after_one_was_showing() {
        // Two buttons side by side with a gap between them.
        struct Tipped(&'static str);
        impl Widget for Tipped {
            fn style(&self) -> Style {
                Style {
                    size: taffy::Size {
                        width: Dimension::length(40.0),
                        height: Dimension::length(40.0),
                    },
                    margin: taffy::Rect {
                        left: taffy::LengthPercentageAuto::length(0.0),
                        right: taffy::LengthPercentageAuto::length(20.0),
                        top: taffy::LengthPercentageAuto::length(0.0),
                        bottom: taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }
            }
            fn draw(&mut self, _cx: &mut DrawCx) {}
            fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
                Some(self.0.into())
            }
            crate::impl_as_any!();
        }
        let tip = |tree: &WidgetTree| -> Vec<String> {
            tree.tooltip_shown.iter().map(|t| t.2.clone()).collect()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style {
            flex_direction: FlexDirection::Row,
            ..Default::default()
        }));
        tree.add_child(root, Tipped("Project"));
        tree.add_child(root, Tipped("Commit"));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((200.0, 200.0), 1.0, &mut text);
        tree.mouse_moved((10.0, 10.0));
        std::thread::sleep(WidgetTree::TOOLTIP_DELAY + std::time::Duration::from_millis(30));
        tree.update(0.0);
        assert_eq!(tip(&tree), ["Project"]);
        // Across the gap (no tooltip there) and onto the next: at once.
        tree.mouse_moved((50.0, 10.0));
        assert!(tip(&tree).is_empty(), "closed over the gap");
        tree.mouse_moved((70.0, 10.0));
        assert_eq!(tip(&tree), ["Commit"], "no wait");
        assert_eq!(tree.overlays().len(), 1, "the old one closed");
        // Off it, and back after the grace period: the full wait again.
        tree.mouse_moved((50.0, 10.0));
        std::thread::sleep(WidgetTree::TOOLTIP_GRACE + std::time::Duration::from_millis(30));
        tree.mouse_moved((10.0, 10.0));
        assert!(tip(&tree).is_empty(), "waits again");
        // A click ends the grace too.
        std::thread::sleep(WidgetTree::TOOLTIP_DELAY + std::time::Duration::from_millis(30));
        tree.update(0.0);
        assert_eq!(tip(&tree), ["Project"]);
        tree.mouse_down((10.0, 10.0), MouseButton::Left, 1);
        tree.mouse_moved((70.0, 10.0));
        assert!(tip(&tree).is_empty(), "no grace after a click");
    }

    #[test]
    fn overlays_place_flip_hit_test_and_dismiss() {
        use crate::kit::OverlayOptions;
        let mut f = fixture();
        let log = f.log.clone();
        let popup = |log| Probe {
            name: "popup",
            size: Some((120.0, 80.0)),
            focusable: false,
            handles: true,
            log,
        };
        // Below the anchor.
        let p = f.tree.show_overlay(
            popup(log.clone()),
            Rect::new(50.0, 100.0, 10.0, 20.0),
            OverlayOptions::default(),
        );
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert_eq!(f.tree.frame(p), Rect::new(50.0, 122.0, 120.0, 80.0));
        // Hit-tested before the main tree.
        assert_eq!(f.tree.hit_test((60.0, 130.0)), Some(p));
        // Near the bottom it flips above the anchor.
        f.tree.move_overlay(p, Rect::new(350.0, 250.0, 10.0, 20.0));
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert_eq!(
            f.tree.frame(p),
            Rect::new(268.0, 168.0, 120.0, 80.0),
            "flipped above, kept 12 px from the right edge"
        );
        // A click outside dismisses it.
        f.tree.mouse_down((10.0, 10.0), MouseButton::Left, 1);
        assert!(f.tree.overlays().is_empty());
        assert!(f.tree.widget_mut(p).is_none());
    }

    #[test]
    fn menus_scale_in_from_their_corner_and_fade_out_before_going() {
        use crate::kit::OverlayOptions;
        use crate::theme::motion::POPUP_SCALE;
        let mut f = fixture();
        let log = f.log.clone();
        let p = f.tree.show_overlay(
            Probe {
                name: "menu",
                size: Some((120.0, 80.0)),
                focusable: false,
                handles: true,
                log,
            },
            Rect::new(350.0, 250.0, 10.0, 20.0),
            OverlayOptions::default(),
        );
        f.tree.animate_overlay(p);
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert_eq!(f.tree.frame(p), Rect::new(268.0, 168.0, 120.0, 80.0));
        // Flipped above its anchor and pushed left by the window's edge:
        // it grows from its bottom right, the corner nearest the anchor,
        // from nothing.
        assert_eq!(
            f.tree.appearance(p),
            Some((0.0, POPUP_SCALE, (388.0, 248.0)))
        );
        assert!(f.tree.wants_frame());
        let settle = |f: &mut Fixture, done: &dyn Fn(&WidgetTree) -> bool| {
            let start = Instant::now();
            while !done(&f.tree) {
                assert!(start.elapsed().as_secs() < 2, "it settles");
                f.tree.update(0.0);
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            start.elapsed()
        };
        let took = settle(&mut f, &|t| t.appearance(p).is_none());
        assert!(took.as_millis() < 400, "about 150 ms: {took:?}");
        assert!(!f.tree.wants_frame(), "nothing moves once it's shown");
        assert_eq!(f.tree.hit_test((300.0, 200.0)), Some(p));
        // Closed: no longer an overlay (never hit or read out), but drawn
        // as it fades and shrinks back towards its corner, then gone.
        f.tree.close_overlay(p);
        assert!(!f.tree.is_overlay(p));
        assert!(f.tree.contains(p), "still fading");
        assert_ne!(f.tree.hit_test((300.0, 200.0)), Some(p));
        assert!(f.tree.wants_frame());
        f.tree.update(0.0);
        std::thread::sleep(std::time::Duration::from_millis(30));
        f.tree.update(0.0);
        let (o, k, _) = f.tree.appearance(p).expect("going");
        assert!(o < 1.0 && k < 1.0, "fading and shrinking: {o} {k}");
        settle(&mut f, &|t| !t.contains(p));
        assert!(!f.tree.wants_frame());
    }

    /// A menu grows from the corner lined up with what opened it
    /// (D-1140): placed so its right edge is its button's, from its top
    /// right; at a point, from its top left.
    #[test]
    fn menus_grow_from_the_corner_lined_up_with_their_trigger() {
        use crate::kit::{OverlayOptions, Placement};
        let mut f = fixture();
        let menu = |log| Probe {
            name: "menu",
            size: Some((120.0, 80.0)),
            focusable: false,
            handles: true,
            log,
        };
        let at = OverlayOptions {
            placement: Placement::At,
            gap: 0.0,
            ..Default::default()
        };
        // A button at 180..220: the menu under it, right edges level.
        let button = Rect::new(180.0, 20.0, 40.0, 24.0);
        let p = f
            .tree
            .show_overlay(menu(f.log.clone()), Rect::new(100.0, 48.0, 1.0, 1.0), at);
        f.tree.animate_overlay(p);
        f.tree.set_overlay_trigger(p, button);
        let q = f
            .tree
            .show_overlay(menu(f.log.clone()), Rect::new(30.0, 150.0, 1.0, 1.0), at);
        f.tree.animate_overlay(q);
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert_eq!(f.tree.frame(p), Rect::new(100.0, 48.0, 120.0, 80.0));
        assert_eq!(f.tree.appearance(p).unwrap().2, (220.0, 48.0), "top right");
        assert_eq!(f.tree.appearance(q).unwrap().2, (30.0, 150.0), "top left");
    }

    #[test]
    fn beside_follows_the_other_overlay_and_switches_sides() {
        use crate::kit::{OverlayOptions, Placement};
        let mut f = fixture();
        let probe = |name, size| Probe {
            name,
            size: Some(size),
            focusable: false,
            handles: true,
            log: f.log.clone(),
        };
        let (lookup, doc) = (probe("lookup", (100.0, 60.0)), probe("doc", (120.0, 200.0)));
        let lookup = f.tree.show_overlay(
            lookup,
            Rect::new(20.0, 40.0, 10.0, 20.0),
            OverlayOptions::default(),
        );
        let options = OverlayOptions {
            placement: Placement::Beside(lookup),
            gap: 4.0,
            ..Default::default()
        };
        let doc = f.tree.show_overlay(doc, Rect::default(), options);
        // Laid out in one pass: right of the lookup, top-aligned.
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        assert_eq!(f.tree.frame(lookup), Rect::new(20.0, 62.0, 100.0, 60.0));
        assert_eq!(f.tree.frame(doc), Rect::new(124.0, 62.0, 120.0, 200.0));
        // No room on the right: the left. Never taller than the room below
        // the lookup's top.
        f.tree
            .move_overlay(lookup, Rect::new(260.0, 140.0, 10.0, 20.0));
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        let l = f.tree.frame(lookup);
        assert_eq!(l, Rect::new(260.0, 162.0, 100.0, 60.0));
        assert_eq!(f.tree.frame(doc), Rect::new(136.0, 162.0, 120.0, 126.0));
    }

    #[test]
    fn overlay_taking_keys_first_sees_keys_before_focus() {
        use crate::kit::OverlayOptions;
        let mut f = fixture();
        f.tree.set_focus(Some(f.a));
        let log = f.log.clone();
        let p = f.tree.show_overlay(
            Probe {
                name: "lookup",
                size: Some((50.0, 50.0)),
                focusable: false,
                handles: true,
                log,
            },
            Rect::new(0.0, 0.0, 1.0, 1.0),
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        f.log.borrow_mut().clear();
        f.tree
            .key_event(&Event::Ime(winit::event::Ime::Commit("x".into())));
        // Probe ignores IME, so it falls through to the focused widget…
        f.tree.key_event(&Event::FocusGained);
        let log = f.log.borrow().clone();
        assert_eq!(
            log.first().map(String::as_str),
            Some("focus+ lookup"),
            "{log:?}"
        );
        let _ = p;
    }

    #[test]
    fn overlay_keys_reach_the_handling_child_not_just_the_container() {
        use crate::kit::OverlayOptions;
        let mut f = fixture();
        f.tree.set_focus(Some(f.a));
        let probe = |name, handles, size, log| Probe {
            name,
            size,
            focusable: false,
            handles,
            log,
        };
        // Like Popup (container, ignores keys) + PopupList (handles keys).
        let popup = f.tree.show_overlay(
            probe("container", false, None, f.log.clone()),
            Rect::new(0.0, 0.0, 1.0, 1.0),
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        f.tree.add_child(
            popup,
            probe("list", true, Some((50.0, 50.0)), f.log.clone()),
        );
        f.tree.layout((400.0, 300.0), 1.0, &mut f.text);
        f.log.borrow_mut().clear();
        assert!(f.tree.key_event(&Event::FocusGained));
        let log = f.log.borrow().clone();
        assert!(log.contains(&"focus+ list".to_string()), "{log:?}");
        assert!(
            !log.contains(&"focus+ a".to_string()),
            "must not reach the editor: {log:?}"
        );
    }

    #[test]
    fn actions_travel_overlay_then_focus_then_ancestors() {
        use crate::kit::{OverlayOptions, actions};
        let mut f = fixture();
        f.tree.set_focus(Some(f.b1)); // b1 and b don't handle; root does
        f.log.borrow_mut().clear();
        assert_eq!(f.tree.perform_action(&actions::MOVE_DOWN), Some(f.root));
        assert_eq!(
            *f.log.borrow(),
            ["moveDown b1", "moveDown b", "moveDown root"]
        );
        assert_eq!(f.tree.validate_action(&actions::MOVE_DOWN), Some(f.root));

        // A key-taking overlay sees actions first, deepest-first.
        let probe = |name, handles, size, log| Probe {
            name,
            size,
            focusable: false,
            handles,
            log,
        };
        let popup = f.tree.show_overlay(
            probe("popup", false, None, f.log.clone()),
            Rect::new(0.0, 0.0, 1.0, 1.0),
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let list = f.tree.add_child(
            popup,
            probe("list", true, Some((40.0, 40.0)), f.log.clone()),
        );
        f.log.borrow_mut().clear();
        assert_eq!(f.tree.perform_action(&actions::MOVE_DOWN), Some(list));
        assert_eq!(*f.log.borrow(), ["moveDown list"]);
        assert_eq!(f.tree.validate_action(&actions::MOVE_DOWN), Some(list));
    }

    #[test]
    fn focus_can_be_refused() {
        struct Sticky;
        impl Widget for Sticky {
            fn draw(&mut self, _cx: &mut DrawCx) {}
            fn accepts_focus(&self) -> bool {
                true
            }
            fn can_resign_focus(&self) -> bool {
                false
            }
            crate::impl_as_any!();
        }
        let mut f = fixture();
        let sticky = f.tree.add_child(f.root, Sticky);
        f.tree.set_focus(Some(sticky));
        f.tree.set_focus(Some(f.a));
        assert_eq!(f.tree.focused(), Some(sticky));
    }

    #[test]
    fn leaf_root_gets_window_size() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut tree = WidgetTree::new();
        let root = tree.add(Probe {
            name: "root",
            size: Some((10.0, 10.0)),
            focusable: false,
            handles: false,
            log,
        });
        tree.set_root(root);
        let mut text = TextSystem::new();
        tree.layout((200.0, 400.0), 1.0, &mut text);
        assert_eq!(tree.frame(root), Rect::new(0.0, 0.0, 200.0, 400.0));
    }

    #[test]
    fn layout_computes_absolute_frames() {
        let f = fixture();
        assert_eq!(f.tree.frame(f.a), Rect::new(0.0, 0.0, 100.0, 50.0));
        assert_eq!(f.tree.frame(f.b1).x, 100.0);
        assert_eq!(f.tree.frame(f.root).w, 400.0);
    }

    /// An animation started outside an event (while painting) wants a
    /// frame until its widget's update says it's done (D-486).
    #[test]
    fn a_started_animation_wants_frames_until_done() {
        let mut tree = WidgetTree::new();
        let p = tree.add(crate::kit::widgets::Panel::new(taffy::Style::default()));
        tree.set_root(p);
        assert!(!tree.wants_frame());
        tree.start_animation(p);
        assert!(tree.wants_frame(), "the next frame comes");
        tree.update(0.008);
        assert!(!tree.wants_frame(), "a panel doesn't move: done");
    }

    #[test]
    fn hit_test_finds_deepest_widget() {
        let mut f = fixture();
        assert_eq!(f.tree.hit_test((10.0, 10.0)), Some(f.a));
        assert_eq!(f.tree.hit_test((110.0, 10.0)), Some(f.b1));
        assert_eq!(f.tree.hit_test((300.0, 200.0)), Some(f.root));
    }

    #[test]
    fn unhandled_events_bubble_to_ancestors() {
        let mut f = fixture();
        f.tree.mouse_down((110.0, 10.0), MouseButton::Left, 1);
        let log = f.log.borrow().clone();
        // b1 and b don't handle it; root does. Then the click focuses b1,
        // the nearest focusable widget under the cursor.
        assert_eq!(
            log,
            ["down b1", "down b", "down root", "focus+ b1"],
            "{log:?}"
        );
    }

    #[test]
    fn click_focuses_and_tab_cycles_focus() {
        let mut f = fixture();
        f.tree.mouse_down((10.0, 10.0), MouseButton::Left, 1);
        assert_eq!(f.tree.focused(), Some(f.a));
        f.tree.focus_next(false);
        assert_eq!(f.tree.focused(), Some(f.b1));
        f.tree.focus_next(false);
        assert_eq!(f.tree.focused(), Some(f.a), "wraps around");
        f.tree.focus_next(true);
        assert_eq!(f.tree.focused(), Some(f.b1));
        let log = f.log.borrow().clone();
        assert!(log.contains(&"focus- a".into()) && log.contains(&"focus+ b1".into()));
    }

    /// A widget with a cursor of its own, over the left half only.
    struct Cursored(Option<CursorIcon>, f32);

    impl Widget for Cursored {
        fn style(&self) -> Style {
            Style {
                flex_shrink: 0.0,
                size: taffy::Size {
                    width: Dimension::length(100.0),
                    height: Dimension::length(self.1),
                },
                ..Default::default()
            }
        }
        fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<CursorIcon> {
            self.0.filter(|_| pos.0 < frame.x + frame.w / 2.0)
        }
        fn draw(&mut self, _cx: &mut DrawCx) {}
        fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
            matches!(event, Event::MouseDown { .. })
        }
        crate::impl_as_any!();
    }

    /// The mouse cursor is always what's under the mouse's: it never stays
    /// behind when the mouse, or the widget that gave it, goes.
    #[test]
    fn the_mouse_cursor_follows_what_is_under_it() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let resize = tree.add_child(root, Cursored(Some(CursorIcon::RowResize), 20.0));
        let text = tree.add_child(root, Cursored(Some(CursorIcon::Text), 20.0));
        tree.add_child(text, Cursored(None, 10.0));
        let mut ts = TextSystem::new();
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((200.0, 200.0), 1.0, &mut ts);
            tree.paint(&mut Scene::new(1.0), &mut ts);
        };
        frame(&mut tree);
        assert_eq!(tree.mouse_cursor(), CursorIcon::Default);
        tree.mouse_moved((10.0, 10.0));
        assert_eq!(tree.mouse_cursor(), CursorIcon::RowResize);
        // One without its own has its parent's.
        tree.mouse_moved((10.0, 25.0));
        assert_eq!(tree.mouse_cursor(), CursorIcon::Text);
        // By place within one widget, and over none.
        tree.mouse_moved((90.0, 25.0));
        assert_eq!(tree.mouse_cursor(), CursorIcon::Default);
        tree.mouse_moved((10.0, 100.0));
        assert_eq!(tree.mouse_cursor(), CursorIcon::Default);

        // A drag keeps the cursor it started with, until it's let go.
        tree.mouse_moved((10.0, 10.0));
        tree.mouse_down((10.0, 10.0), MouseButton::Left, 1);
        tree.mouse_moved((10.0, 25.0));
        assert_eq!(tree.mouse_cursor(), CursorIcon::RowResize);
        tree.mouse_up((10.0, 25.0), MouseButton::Left);
        assert_eq!(tree.mouse_cursor(), CursorIcon::Text);

        // A drag the system took over: its cursor, not the press's.
        tree.mouse_moved((10.0, 10.0));
        tree.mouse_down((10.0, 10.0), MouseButton::Left, 1);
        tree.drag_taken();
        assert_eq!(tree.mouse_cursor(), CursorIcon::Default);

        // The widget under a still mouse goes: the next one's shows.
        tree.mouse_moved((10.0, 10.0));
        tree.remove(resize);
        frame(&mut tree);
        assert_eq!(tree.mouse_cursor(), CursorIcon::Text);

        tree.mouse_left_window();
        assert_eq!(tree.mouse_cursor(), CursorIcon::Default);
    }

    #[test]
    fn hover_sends_enter_and_exit() {
        let mut f = fixture();
        f.tree.mouse_moved((10.0, 10.0));
        f.tree.mouse_moved((110.0, 10.0));
        let log = f.log.borrow().clone();
        assert!(log.contains(&"enter a".into()));
        assert!(log.contains(&"exit a".into()));
        assert!(log.contains(&"enter b1".into()));
    }

    #[test]
    fn only_damaged_widgets_are_drawn() {
        let mut f = fixture();
        let mut scene = Scene::new(1.0);
        assert_eq!(
            f.tree.paint(&mut scene, &mut f.text),
            None,
            "first paint is full"
        );
        f.log.borrow_mut().clear();
        assert_eq!(
            f.tree.paint(&mut scene, &mut f.text),
            Some(vec![]),
            "nothing dirty"
        );
        assert!(f.log.borrow().is_empty());

        let frame = f.tree.frame(f.b1);
        f.tree.invalidate(frame);
        let region = f.tree.paint(&mut scene, &mut f.text);
        assert_eq!(region, Some(vec![frame]));
        let log = f.log.borrow().clone();
        assert!(log.contains(&"draw b1".into()));
        assert!(
            !log.contains(&"draw a".into()),
            "a doesn't intersect: {log:?}"
        );
    }

    #[test]
    fn separate_dirty_rects_stay_separate_and_overlapping_ones_merge() {
        let mut f = fixture();
        let mut scene = Scene::new(1.0);
        f.tree.paint(&mut scene, &mut f.text);
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(200.0, 200.0, 10.0, 10.0);
        let c = Rect::new(5.0, 5.0, 10.0, 10.0);
        f.tree.invalidate(a);
        f.tree.invalidate(b);
        f.tree.invalidate(c);
        let mut rects = f.tree.paint(&mut scene, &mut f.text).unwrap();
        rects.sort_by(|x, y| x.x.total_cmp(&y.x));
        assert_eq!(rects, vec![Rect::new(0.0, 0.0, 15.0, 15.0), b]);
    }

    #[test]
    fn removed_ids_go_stale() {
        let mut f = fixture();
        f.tree.remove(f.b);
        assert!(f.tree.widget_mut(f.b1).is_none());
        // The slot is reused with a new generation; the old id stays dead.
        let log = f.log.clone();
        let c = f.tree.add(Probe {
            name: "c",
            size: None,
            focusable: false,
            handles: false,
            log,
        });
        assert_eq!(c.index, f.b1.index.min(f.b.index).max(c.index));
        assert!(f.tree.widget_mut(f.b).is_none());
        assert!(f.tree.widget_mut(c).is_some());
    }

    #[test]
    fn accessibility_mirrors_the_tree() {
        let mut f = fixture();
        f.tree.set_focus(Some(f.a));
        let update = f.tree.accessibility("Test");
        assert_eq!(update.nodes.len(), 5, "window + 4 widgets");
        assert_eq!(update.focus, f.a.node_id());
        let root = update
            .nodes
            .iter()
            .find(|(id, _)| *id == f.root.node_id())
            .unwrap();
        assert_eq!(root.1.children(), &[f.a.node_id(), f.b.node_id()]);
    }

    #[test]
    fn hidden_widgets_take_no_space_and_are_skipped() {
        use crate::kit::widgets::{Panel, TextField};
        let mut t = WidgetTree::new();
        let root = t.add(Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        t.set_root(root);
        let row = |h: f32| {
            Panel::new(taffy::Style {
                size: taffy::Size {
                    width: taffy::Dimension::percent(1.0),
                    height: taffy::Dimension::length(h),
                },
                flex_shrink: 0.0,
                ..Default::default()
            })
        };
        let a = t.add_child(root, row(50.0));
        let field = t.add_child(a, TextField::new("in a"));
        let b = t.add_child(root, row(30.0));
        let mut text = TextSystem::new();
        t.layout((200.0, 200.0), 1.0, &mut text);
        assert_eq!(t.frame(b).y, 50.0);
        t.set_focus(Some(field));
        assert_eq!(t.focused(), Some(field));

        t.set_hidden(a, true);
        t.layout((200.0, 200.0), 1.0, &mut text);
        assert_eq!(t.frame(b).y, 0.0, "b moved up: a takes no space");
        assert_eq!(t.focused(), None, "focus left the hidden subtree");
        assert_ne!(t.hit_test((10.0, 10.0)), Some(field));
        t.focus_next(false);
        assert_ne!(t.focused(), Some(field), "skipped by the key-view loop");
        let update = t.accessibility("w");
        assert!(
            update
                .nodes
                .iter()
                .all(|(id, _)| *id != a.node_id() && *id != field.node_id())
        );

        t.set_hidden(a, false);
        t.layout((200.0, 200.0), 1.0, &mut text);
        assert_eq!(t.frame(b).y, 50.0, "back in place");
    }
}

/// Absolutely positioned children (e.g. a header laid over a scroll view,
/// D-138) resolve against the nearest *positioned* ancestor, as in CSS
/// (taffy's default is `Position::Static`): give their parent
/// `Position::Relative`.
#[cfg(test)]
mod absolute_layout {
    use super::*;
    use crate::kit::widgets::Panel;
    use taffy::prelude::*;

    #[test]
    fn an_absolute_child_resolves_against_a_relative_parent() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style {
            flex_direction: FlexDirection::Row,
            size: Size {
                width: percent(1.0),
                height: percent(1.0),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        tree.add_child(
            root,
            Panel::new(Style {
                size: Size {
                    width: length(381.0),
                    height: percent(1.0),
                },
                ..Default::default()
            }),
        );
        let pane = tree.add_child(
            root,
            Panel::new(Style {
                flex_grow: 1.0,
                position: Position::Relative,
                ..Default::default()
            }),
        );
        let abs = tree.add_child(
            pane,
            Panel::new(Style {
                position: Position::Absolute,
                inset: taffy::Rect {
                    left: length(0.0),
                    right: length(10.0),
                    top: length(0.0),
                    bottom: auto(),
                },
                size: Size {
                    width: auto(),
                    height: length(44.0),
                },
                ..Default::default()
            }),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 760.0), 1.0, &mut text);
        assert_eq!(tree.frame(abs).w, tree.frame(pane).w - 10.0);
    }

    /// Blurs the whole of its frame.
    struct Blurs(Style);
    impl Widget for Blurs {
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn style(&self) -> Style {
            self.0.clone()
        }
        fn backdrop(&self) -> bool {
            true
        }
        fn draw(&mut self, _: &mut DrawCx) {}
    }

    #[test]
    fn a_backdrop_joins_the_damage_without_merging_it() {
        // A blur reaching over a scrolled strip and the scroll bar beside
        // it: both and the blur repaint, not the page they bound.
        for scale in [1.0, 1.1, 1.25, 1.5, 2.0] {
            let mut tree = WidgetTree::new();
            let root = tree.add(Panel::new(Style::default()));
            tree.set_root(root);
            let blur = tree.add_child(
                root,
                Blurs(Style {
                    position: Position::Absolute,
                    inset: taffy::Rect {
                        left: length(300.3),
                        right: auto(),
                        top: length(480.7),
                        bottom: auto(),
                    },
                    size: Size {
                        width: length(120.0),
                        height: length(40.0),
                    },
                    ..Default::default()
                }),
            );
            let mut text = oxide_render::TextSystem::new();
            let mut scene = oxide_render::Scene::new(scale);
            tree.layout((600.0, 600.0), scale, &mut text);
            scene.clear(scale);
            tree.paint(&mut scene, &mut text);
            let strip = oxide_render::Rect::new(0.0, 497.0, 390.0, 3.0);
            let bar = oxide_render::Rect::new(390.0, 0.0, 10.0, 500.0);
            tree.invalidate(strip);
            tree.invalidate(bar);
            scene.clear(scale);
            let rects = tree.paint(&mut scene, &mut text).expect("a partial one");
            let px: Vec<PxRect> = rects.iter().map(|r| PxRect::around(r, scale)).collect();
            for (i, a) in px.iter().enumerate() {
                assert!(px[i + 1..].iter().all(|b| !a.intersects(b)), "{px:?}");
            }
            for r in [strip, bar, tree.frame(blur)] {
                let r = PxRect::around(&r, scale);
                assert!(r.minus(&px).is_empty(), "{r:?} not in {px:?}");
            }
            let area: f32 = rects.iter().map(|r| r.w * r.h).sum();
            assert!(area < 13_500.0, "{area} at {scale}: {rects:?}");
        }
    }
}
