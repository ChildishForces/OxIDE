//! A tab bar (editor and tool window tabs), in IntelliJ's New UI design
//! (D-131): each tab an icon and a title, then a spinner while it's
//! working, then a close button (on the selected and hovered tab) or a
//! modified dot. A tab makes room for its close button only while it
//! shows it (selected, hovered, or keeping room for its dot or spinner),
//! growing to reveal it on hover and shrinking back after (D-437);
//! `always_show_close()` shows every tab's, its room always kept. The selected tab is an outlined pill: grey, or blue while
//! the bar's group has the keyboard focus if the owner says so
//! (`set_focused`: editor tabs; tool window tabs stay grey, as RustRover's
//! terminal, D-146). A plain border runs below the
//! bar; tabs scroll horizontally when they overflow.
//!
//! The bar only shows tabs and reports clicks (`on_select`, `on_close`);
//! the owner (e.g. the workbench's editor area) changes the model through
//! `tree.get_mut_quiet::<TabBar>(id)` and the `set_*` methods, which return
//! the rects to repaint, so selection and hover changes repaint two tabs,
//! not the bar.

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget, WidgetId,
};
use crate::theme;

pub const TAB_BAR_HEIGHT: f32 = 38.0;
/// Inside a pill: padding left and right, the icon and gaps.
const PAD: f32 = 8.0;
const PAD_RIGHT: f32 = 6.0;
const ICON: f32 = 16.0;
const CLOSE: f32 = 16.0;
const GAP: f32 = 6.0;
const SPINNER: f32 = 12.0;
/// Pills are this tall (IntelliJ's 28), this far apart, from the bar's left.
const PILL: f32 = 28.0;
/// The small variant's (tool window titles, D-137): less vertical padding,
/// a little more before the title; the same font.
const PILL_SMALL: f32 = 22.0;
const PAD_SMALL: f32 = 10.0;
const SPACING: f32 = 4.0;
const LEFT: f32 = 6.0;
const RADIUS: f32 = 6.0;
/// The selected tab (sampled from IntelliJ's New UI dark), and with focus.
const SELECTED: crate::theme::Token = theme::TAB_SELECTED;
const SELECTED_BORDER: crate::theme::Token = theme::TAB_SELECTED_BORDER;
const FOCUSED: crate::theme::Token = theme::TAB_FOCUSED;
const FOCUSED_BORDER: crate::theme::Token = theme::TAB_FOCUSED_BORDER;
const HOVER: crate::theme::Token = theme::TAB_HOVER;
/// The close-all button at the bar's right (D-344): its square, its
/// margin from the right edge, and the room tabs leave it.
const ACCESSORY: f32 = 24.0;
const ACCESSORY_MARGIN: f32 = 6.0;
/// Tabs cut off by the bar's edges fade out over this many px (as
/// IntelliJ's editor tabs do), rather than stopping hard.
const FADE: f32 = 24.0;
/// Dragging a tab (D-344): how far the mouse moves before a press becomes
/// a drag, how far above or below the bar it still counts as over it, and
/// how quickly tabs and the drop target move (an exponential approach:
/// most of the way in about 120 ms), a frame apart.
const DRAG_START: f32 = 4.0;
const DRAG_SLACK: f32 = 24.0;
const EASE: f32 = crate::theme::motion::TAB_SETTLE.as_secs_f32();
const ANIM_FRAME: std::time::Duration = crate::theme::motion::FRAME;
/// The spinner: dots, and how long each step shows.
/// The spinner's redraws while it shows: 60 a second, only its rect.
const SPIN_FRAME: std::time::Duration = crate::theme::motion::FRAME_60;
/// A tab waiting for you: its dot's size (D-474).
const NEEDS_DOT: f32 = 8.0;
/// A count's bubble after the title: its height and side padding.
const BADGE_H: f32 = 18.0;
const BADGE_PAD: f32 = 6.0;

/// A count's bubble's width for its text's.
fn badge_width(text: f32) -> f32 {
    (text + 2.0 * BADGE_PAD).max(BADGE_H)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabItem {
    pub title: String,
    pub modified: bool,
    /// Shown before the title (a file type's icon).
    pub icon: Option<oxide_render::Icon>,
    /// Something is running for it: a spinner before the close button.
    pub working: bool,
    /// It waits for you (an agent's question, D-474): a dot in the
    /// attention colour where the spinner goes, instead of it.
    pub needs_input: bool,
    /// The title's colour, if not the default (a file's VCS status).
    pub color: Option<crate::theme::Paint>,
    /// Shown when the mouse rests on it (a file's full path, D-230).
    pub tooltip: Option<String>,
    /// Can't be closed in a bar whose tabs can (the Git window's Log,
    /// D-428): no close button, nor room for one.
    pub fixed: bool,
    /// Pinned (D-587): a pin where the close button goes, always shown;
    /// clicking it is a close the owner takes as unpinning.
    pub pinned: bool,
    /// A preview, reused for the next file opened the same way until it's
    /// edited or kept (D-587): its title in italics.
    pub preview: bool,
    /// Its file's colour (D-736, IntelliJ's file colours by scope): the
    /// tab's background when it isn't selected.
    pub tint: Option<crate::theme::Paint>,
    /// A count after the title, in a bubble (a pull request's tabs:
    /// "Commits 5"; D-1148).
    pub badge: Option<String>,
}

/// Called with the tab index.
pub type TabCallback = Box<dyn FnMut(&mut EventCx, usize)>;

/// Which side of what it serves a bar is on (S23, IntelliJ's tab
/// placement): its border faces that; at the left or right it lists its
/// tabs down a column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabPlacement {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// A row of tabs that doesn't fit (S23): scrolled (the default),
/// squeezed narrower, or wrapped onto more rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabOverflow {
    #[default]
    Scroll,
    Squeeze,
    Wrap,
}

/// Where a tab's close button goes (S23): at its right (shown on the
/// selected and hovered tab), its left (always), or nowhere (the middle
/// button and the menu still close it; a modified dot still shows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseButton {
    #[default]
    Right,
    Left,
    Hidden,
}

/// A row of a wrapped bar, and a column bar's row: a pill and its gaps.
const ROW_H: f32 = PILL + 6.0;
/// A bar at the left or right: its width.
pub const COLUMN_W: f32 = 220.0;
/// The narrowest a squeezed tab gets.
const SQUEEZED_MIN: f32 = 56.0;

/// Called with the tab index and where it was right-clicked (window px).
pub type TabMenuCallback = Box<dyn FnMut(&mut EventCx, usize, (f32, f32))>;

/// Called when the close-all button is clicked.
pub type CloseAllCallback = Box<dyn FnMut(&mut EventCx)>;

/// A tab being dragged (D-344), for an owner that moves tabs beyond the
/// bar (`on_drag`): where the mouse is, in window px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabDrag {
    /// Tab `from` is dragged, the mouse now at `pos`.
    Move { from: usize, pos: (f32, f32) },
    /// Released at `pos`. `slot`: where this bar showed the drop target
    /// then (its own slot, if it was over it), which is where the tab goes
    /// in this bar: by the time a queued drop is handled, the bar has
    /// forgotten the drag, and the slot worked out again would differ
    /// (D-1136).
    Drop {
        from: usize,
        pos: (f32, f32),
        slot: Option<usize>,
    },
}

pub type TabDragCallback = Box<dyn FnMut(&mut EventCx, TabDrag)>;
/// A tab moved within the bar: from, to (its new index).
pub type TabReorderCallback = Box<dyn FnMut(&mut EventCx, usize, usize)>;

/// A tab being carried (D-354): drawn as a selected tab, lifted (a
/// shadow), at the pointer; the mouse passes through it.
struct TabGhost {
    icon: Option<oxide_render::Icon>,
    title: Option<ShapedLine>,
    size: (f32, f32),
    pad: f32,
}

impl Widget for TabGhost {
    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::length(self.size.0),
                height: Dimension::length(self.size.1),
            },
            ..Default::default()
        }
    }

    fn overdraw(&self) -> f32 {
        12.0
    }

    fn hit_testable(&self) -> bool {
        false
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let scale = cx.scale;
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x, b.y + 3.0, b.w, b.h),
                oxide_render::Color::rgba(0.0, 0.0, 0.0, 0.35),
            )
            .rounded(RADIUS)
            .blur(8.0),
        );
        cx.scene.quad(
            Quad::fill(b, FOCUSED.get())
                .rounded(RADIUS)
                .border(1.0, FOCUSED_BORDER.get()),
        );
        let mut x = b.x + self.pad;
        if let Some(icon) = &self.icon {
            let y = b.y + (b.h - ICON) / 2.0;
            let at = ((x * scale).round() / scale, (y * scale).round() / scale);
            cx.text.paint_icon(cx.scene, icon, at, ICON, 1.0);
            x += ICON + GAP;
        }
        if let Some(line) = self.title.clone() {
            let y = b.y + (b.h - line.height / scale) / 2.0;
            cx.text
                .paint_line_with_opacity(cx.scene, &line, ((x * scale).round() / scale, y), 1.0);
        }
    }

    crate::impl_as_any!();
}

pub struct TabBar {
    tabs: Vec<TabItem>,
    selected: Option<usize>,
    hover: Option<usize>,
    hover_close: Option<usize>,
    /// Horizontal scroll, logical px.
    scroll: f32,
    /// Per tab: (x offset from the bar's left before scrolling, width),
    /// and the shaped title; computed when drawn.
    layout: Vec<(f32, f32)>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
    /// Each tab's count, shaped with its title.
    badges: Vec<Option<ShapedLine>>,
    bounds: Rect,
    on_select: Option<TabCallback>,
    on_close: Option<TabCallback>,
    /// A right-click on a tab: its context menu (D-230).
    on_menu: Option<TabMenuCallback>,
    /// A close-all button at the right (D-344: an editor split's, when
    /// there are several), whether it shows, and whether it's hovered.
    on_close_all: Option<CloseAllCallback>,
    close_all: bool,
    hover_close_all: bool,
    /// Room kept at the right for the owner's controls (an editor's
    /// preview switcher), before the close-all button.
    trailing: f32,
    /// The selected tab is to be scrolled into view once the tabs are
    /// placed and the bar has a width (set before either).
    reveal_selected: bool,
    /// Dragging tabs (D-344): moved within the bar by the bar itself
    /// (`on_reorder`), or reported to an owner that may move them further
    /// (`on_drag`, which then places the drop target with `set_drop_slot`).
    on_reorder: Option<TabReorderCallback>,
    on_drag: Option<TabDragCallback>,
    /// A press on a tab that may become a drag, and where.
    press: Option<(usize, (f32, f32))>,
    /// The tab being dragged from this bar.
    dragging: Option<usize>,
    /// The dragged tab as it's carried (D-354): an overlay at the
    /// pointer, and where the pointer holds it (from its top left).
    ghost: Option<(WidgetId, (f32, f32))>,
    /// Where a drop would put a tab here (its index among the tabs, the
    /// dragged one left out if it's this bar's), and the dragged tab's
    /// width: tabs from there on make room and a target shows.
    drop_slot: Option<(usize, f32)>,
    /// What's drawn, moving towards the layout (and the drop slot): each
    /// tab's x (from the bar's left, before scrolling), the target's x and
    /// width, and when they last moved.
    shown_x: Vec<f32>,
    shown_gap: (f32, f32),
    tick: Option<std::time::Instant>,
    /// In a row with other things (a tool window's title, D-130): as tall
    /// as its parent, sharing its width, no background or border.
    inline: bool,
    /// The bar's group has the keyboard focus: the selected tab is blue.
    focused: bool,
    /// Grey however the focus goes (RustRover's Terminal, D-146, D-451).
    stays_grey: bool,
    /// Smaller pills (tool window titles), as IntelliJ's small tabs.
    small: bool,
    /// When spinners started (their phase).
    epoch: std::time::Instant,
    /// Every closable tab shows its close button, hovered or not (D-437).
    always_close: bool,
    /// S23's layouts: the bar's side, a full row's overflow, where close
    /// buttons go; each tab's row (from the top); ⌥-click on a close
    /// button.
    placement: TabPlacement,
    overflow: TabOverflow,
    close_button: CloseButton,
    rows: Vec<usize>,
    on_close_others: Option<TabCallback>,
    /// Per tab: its width without the close button's room, and the room
    /// it adds; how much of that room shows (0 to 1, eased towards
    /// `reveal_target`), and when it last moved (D-437).
    natural: Vec<(f32, f32)>,
    reveal: Vec<f32>,
    /// Each tab's reveal under way: from, to, and when it started
    /// (`TAB_REVEAL` on `EASE_TRAVEL`, D-441).
    reveal_anim: Vec<Option<(f32, f32, std::time::Instant)>>,
    reveal_tick: Option<std::time::Instant>,
}

impl Default for TabBar {
    fn default() -> Self {
        Self::new()
    }
}

impl TabBar {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            selected: None,
            hover: None,
            hover_close: None,
            scroll: 0.0,
            layout: Vec::new(),
            shaped: Vec::new(),
            badges: Vec::new(),
            bounds: Rect::default(),
            on_select: None,
            on_close: None,
            on_menu: None,
            on_close_all: None,
            close_all: false,
            hover_close_all: false,
            trailing: 0.0,
            reveal_selected: false,
            on_reorder: None,
            on_drag: None,
            press: None,
            dragging: None,
            ghost: None,
            drop_slot: None,
            shown_x: Vec::new(),
            shown_gap: (0.0, 0.0),
            tick: None,
            inline: false,
            focused: false,
            stays_grey: false,
            small: false,
            epoch: std::time::Instant::now(),
            always_close: false,
            placement: TabPlacement::Top,
            overflow: TabOverflow::Scroll,
            close_button: CloseButton::Right,
            rows: Vec::new(),
            on_close_others: None,
            natural: Vec::new(),
            reveal: Vec::new(),
            reveal_anim: Vec::new(),
            reveal_tick: None,
        }
    }

    /// Show every closable tab's close button, not only the selected and
    /// hovered one's (D-437): each tab always keeps its room. Without it,
    /// a tab that isn't selected has no room for the button until it's
    /// hovered, then grows to reveal it.
    pub fn always_show_close(mut self) -> Self {
        self.always_close = true;
        self
    }

    /// ⌥-click on a tab's close button closes the others (S23, IntelliJ's).
    pub fn on_close_others(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_close_others = Some(Box::new(f));
        self
    }

    /// The bar's side, its overflow and its close buttons (S23). Whether
    /// anything changed (then measure and repaint it).
    pub fn set_arrangement(
        &mut self,
        placement: TabPlacement,
        overflow: TabOverflow,
        close_button: CloseButton,
    ) -> bool {
        if (placement, overflow, close_button) == (self.placement, self.overflow, self.close_button)
        {
            return false;
        }
        self.placement = placement;
        self.overflow = overflow;
        self.close_button = close_button;
        self.scroll = 0.0;
        self.layout.clear();
        self.natural.clear();
        self.shaped = vec![None; self.tabs.len()];
        self.reveal.clear();
        self.reveal_anim.clear();
        true
    }

    /// Room before a tab's icon: its close button's, when that's at the
    /// left.
    fn lead(&self, i: usize) -> f32 {
        if self.close_button == CloseButton::Left && self.closes(i) {
            CLOSE + GAP / 2.0
        } else {
            0.0
        }
    }

    /// Tabs in a column (the bar at the left or right).
    fn column(&self) -> bool {
        matches!(self.placement, TabPlacement::Left | TabPlacement::Right)
    }

    /// Placed in rows or a column, rather than one row (scrolling,
    /// squeezed or not).
    fn rowed(&self) -> bool {
        !self.inline && (self.column() || self.overflow == TabOverflow::Wrap)
    }

    /// How many rows the tabs take.
    fn row_count(&self) -> usize {
        self.rows.iter().max().map_or(1, |r| r + 1)
    }

    /// How much of tab `i`'s close room should show: all while it shows
    /// the button (always, selected or hovered) or something in its place
    /// (the modified dot), else none (D-437).
    fn reveal_target(&self, i: usize) -> f32 {
        let Some(t) = self.tabs.get(i) else {
            return 0.0;
        };
        // A working tab's spinner has room of its own, after the title
        // (D-440): it reveals on hover as any other.
        // A pinned tab's pin always shows (D-587).
        if self.close_button == CloseButton::Hidden {
            return if t.modified { 1.0 } else { 0.0 };
        }
        let shown = self.always_close
            || self.close_button == CloseButton::Left
            || self.selected == Some(i)
            || self.hover == Some(i)
            || t.modified
            || t.pinned;
        if self.closes(i) && shown { 1.0 } else { 0.0 }
    }

    /// Move each tab's close room towards its target: whether any
    /// changed, and whether any is still on its way. Each goes from where
    /// it is to its target over `TAB_REVEAL` on `EASE_TRAVEL` (D-441): a
    /// symmetric curve, so a tab shrinking as another grows (the mouse
    /// moving from one to the next) keeps their sum, and the tabs after
    /// them, still. New tabs (or a bar not drawn yet) start where they
    /// should be.
    fn step_reveal(&mut self) -> (bool, bool) {
        self.step_reveal_at(std::time::Instant::now())
    }

    /// `step_reveal` as of `now` (a test can ask for a moment part way).
    fn step_reveal_at(&mut self, now: std::time::Instant) -> (bool, bool) {
        let n = self.tabs.len();
        if self.reveal.len() != n {
            self.reveal = (0..n).map(|i| self.reveal_target(i)).collect();
            self.reveal_anim = vec![None; n];
            self.reveal_tick = None;
            return (true, false);
        }
        self.reveal_anim.resize(n, None);
        let d = crate::theme::motion::duration(crate::theme::motion::TAB_REVEAL).as_secs_f32();
        let (mut changed, mut moving) = (false, false);
        // A new target anywhere (D-442): every tab still on its way
        // starts again from where it is, all on one clock. With the same
        // curve and start, their sum moves only by what their targets add
        // or take away: the mouse moving on (one tab's room for another's)
        // keeps it, however quickly it goes, and the tabs after them
        // still.
        let retarget = (0..n).any(|i| {
            let t = self.reveal_target(i);
            match self.reveal_anim[i] {
                Some((_, to, _)) => to != t,
                None => self.reveal[i] != t,
            }
        });
        if retarget {
            for i in 0..n {
                let t = self.reveal_target(i);
                self.reveal_anim[i] = (self.reveal[i] != t).then_some((self.reveal[i], t, now));
            }
        }
        for i in 0..n {
            let t = self.reveal_target(i);
            if self.reveal_anim[i].is_none() && self.reveal[i] == t {
                continue;
            }
            let Some((from, to, at)) = self.reveal_anim[i] else {
                continue;
            };
            let p = if d > 0.0 {
                (now.duration_since(at).as_secs_f32() / d).min(1.0)
            } else {
                1.0
            };
            let v = from + (to - from) * crate::theme::motion::EASE_TRAVEL.at(p);
            if v != self.reveal[i] {
                self.reveal[i] = v;
                changed = true;
            }
            if p >= 1.0 {
                self.reveal[i] = to;
                self.reveal_anim[i] = None;
            } else {
                moving = true;
            }
        }
        self.reveal_tick = moving.then_some(now);
        (changed, moving)
    }

    /// The tabs placed from their natural widths and how much of their
    /// close room shows.
    fn place(&mut self) {
        // Scrolled to the end (within a close button's room of it): kept
        // at the end as tabs grow or shrink, so a revealing tab's room
        // comes and goes at the right edge instead of leaving a space
        // there (D-439).
        let view = self.view_width();
        let old_max = (self.total_width() - view).max(0.0);
        let at_end = view > 0.0
            && !self.layout.is_empty()
            && old_max > 0.0
            && self.scroll >= old_max - (GAP + CLOSE + PAD_RIGHT);
        // Edges rounded, not widths (D-441): a total that holds still
        // (one tab shrinking as another grows) moves nothing after it.
        let mut x = LEFT;
        self.layout.clear();
        self.rows.clear();
        for (i, &(w, room)) in self.natural.iter().enumerate() {
            let r = self.reveal.get(i).copied().unwrap_or(1.0);
            let end = x + w + room * r;
            let (left, right) = (x.round(), end.round());
            self.layout.push((left, right - left));
            self.rows.push(0);
            x = end + SPACING;
        }
        // S23's layouts: a column, rows, or squeezed into the row.
        if !self.inline && self.column() {
            let w = (self.bounds.w - 2.0 * LEFT).max(40.0).round();
            for (i, l) in self.layout.iter_mut().enumerate() {
                *l = (LEFT, w);
                self.rows[i] = i;
            }
        } else if !self.inline && self.overflow == TabOverflow::Wrap && view > 0.0 {
            let (mut x, mut row) = (LEFT, 0);
            for (i, l) in self.layout.iter_mut().enumerate() {
                if x > LEFT && x + l.1 + LEFT > view {
                    row += 1;
                    x = LEFT;
                }
                *l = (x, l.1);
                self.rows[i] = row;
                x += l.1 + SPACING;
            }
        } else if !self.inline && self.overflow == TabOverflow::Squeeze && view > 0.0 {
            let n = self.layout.len() as f32;
            let total: f32 = self.layout.iter().map(|l| l.1).sum();
            let room = view - 2.0 * LEFT - SPACING * (n - 1.0).max(0.0);
            if total > room && total > 0.0 {
                let k = room / total;
                let mut x = LEFT;
                for l in self.layout.iter_mut() {
                    let w = (l.1 * k).max(SQUEEZED_MIN).floor();
                    *l = (x, w);
                    x += w + SPACING;
                }
            }
        }
        if self.rowed() {
            // Only a column scrolls (down), when its tabs overflow.
            let max = if self.column() {
                (self.row_count() as f32 * ROW_H + 8.0 - self.bounds.h).max(0.0)
            } else {
                0.0
            };
            self.scroll = self.scroll.min(max);
        } else if view > 0.0 {
            let max = (self.total_width() - view).max(0.0);
            self.scroll = if at_end { max } else { self.scroll.min(max) };
        }
        // Drawn where laid out, unless tabs are moving aside for a drop.
        if self.tick.is_none() && self.drop_slot.is_none() {
            self.shown_x.clear();
        }
    }

    /// Whether the bar's group (its editor, its terminal) has the keyboard
    /// focus; returns what to repaint (the selected tab).
    pub fn set_focused(&mut self, focused: bool) -> Vec<Rect> {
        let focused = focused && !self.stays_grey;
        if focused == self.focused {
            return Vec::new();
        }
        self.focused = focused;
        self.selected
            .map(|i| self.tab_rect(i))
            .into_iter()
            .collect()
    }

    /// Called on a right-click on a tab, with where (D-230).
    pub fn on_menu(mut self, f: impl FnMut(&mut EventCx, usize, (f32, f32)) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// Called by the close-all button (shown by `set_close_all`).
    pub fn on_close_all(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_close_all = Some(Box::new(f));
        self
    }

    /// Tabs can be dragged to a new place in the bar; the owner moves its
    /// model's tab `from` to `to` and sets the tabs again (D-344).
    pub fn on_reorder(mut self, f: impl FnMut(&mut EventCx, usize, usize) + 'static) -> Self {
        self.on_reorder = Some(Box::new(f));
        self
    }

    /// Tabs can be dragged, and the owner decides where they go (another
    /// bar too): it's told where the mouse is, and shows where a drop would
    /// land with `set_drop_slot` on this bar or another (D-344).
    pub fn on_drag(mut self, f: impl FnMut(&mut EventCx, TabDrag) + 'static) -> Self {
        self.on_drag = Some(Box::new(f));
        self
    }

    /// The tab being dragged from this bar, if any.
    pub fn dragging(&self) -> Option<usize> {
        self.dragging
    }

    /// Where room is made for a dropped tab (its slot and width), if
    /// anywhere.
    pub fn drop_slot(&self) -> Option<(usize, f32)> {
        self.drop_slot
    }

    /// The dragged tab's width (for the room another bar makes for it).
    pub fn dragged_width(&self) -> f32 {
        self.dragging
            .and_then(|i| self.layout.get(i))
            .map_or(100.0, |&(_, w)| w)
    }

    /// Where a tab dropped at window x `x` would go here: its index among
    /// this bar's tabs, the one dragged from here left out.
    pub fn slot_at(&self, x: f32) -> usize {
        self.slot_at_pos((x, self.bounds.y + 4.0))
    }

    /// [`Self::slot_at`] for a window point: in rows or a column, the
    /// slot before the tab under it (after it past its middle).
    pub fn slot_at_pos(&self, pos: (f32, f32)) -> usize {
        if self.rowed() {
            let others: Vec<usize> = (0..self.layout.len())
                .filter(|i| Some(*i) != self.dragging)
                .collect();
            for (k, &i) in others.iter().enumerate() {
                let r = self.tab_rect(i);
                let before = if self.column() {
                    pos.1 < r.y + r.h / 2.0
                } else {
                    pos.1 < r.y + r.h && (pos.1 < r.y || pos.0 < r.x + r.w / 2.0)
                };
                if before {
                    return k;
                }
            }
            return others.len();
        }
        let x = pos.0;
        let x = x - self.bounds.x + self.scroll;
        let current = self.drop_slot.map(|(s, _)| s);
        let n = self.slot_for(x, current);
        // Moved only to a slot that holds where the pointer is: measured
        // with the tabs where that slot puts them, it must give itself
        // again, else the slot would swap back and forth each frame
        // (D-369).
        match current {
            Some(c) if n != c && self.slot_for(x, Some(n)) != n => c,
            _ => n,
        }
    }

    /// The slot for bar x `x` (from the bar's left, scrolled) with the
    /// slot shown at `current`: the tabs counted that the pointer is past,
    /// each where it's drawn then (the dragged tab takes no room, the slot
    /// does). A tab gives way once the pointer is a quarter of the way
    /// into it, from the side it comes from (D-358): one after the slot at
    /// its quarter, one before at its three quarters; with no slot, at
    /// its middle.
    fn slot_for(&self, x: f32, current: Option<usize>) -> usize {
        let gap = self.drop_slot.map_or(0.0, |(_, w)| w + SPACING);
        let mut left = LEFT;
        let mut count = 0;
        for (k, (_, &(_, w))) in self
            .layout
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != self.dragging)
            .enumerate()
        {
            let (shown, at) = match current {
                Some(c) if k < c => (left, 0.75),
                Some(_) => (left + gap, 0.25),
                None => (left, 0.5),
            };
            if shown + w * at < x {
                count += 1;
            }
            left += w + SPACING;
        }
        count
    }

    /// Whether window point `pos` is over the bar (or near enough above
    /// or below it) to drop a tab on.
    pub fn over(&self, pos: (f32, f32)) -> bool {
        let b = self.bounds;
        pos.0 >= b.x
            && pos.0 < b.x + b.w
            && pos.1 >= b.y - DRAG_SLACK
            && pos.1 < b.y + b.h + DRAG_SLACK
    }

    /// Make room at `slot` for a tab `width` wide, showing a drop target
    /// there (`None`: none); tabs move aside smoothly. Returns what to
    /// repaint.
    pub fn set_drop_slot(&mut self, slot: Option<(usize, f32)>) -> Rect {
        if slot == self.drop_slot {
            return Rect::default();
        }
        self.drop_slot = slot;
        self.tick.get_or_insert_with(std::time::Instant::now);
        self.bounds
    }

    /// Each tab's x and the drop target's (x, width) that the layout and
    /// the drag ask for (from the bar's left, before scrolling): tabs after
    /// the slot move right by its width, the dragged tab (shown in its
    /// own bar's slot) takes no room.
    fn targets(&self) -> (Vec<f32>, (f32, f32)) {
        let mut xs = Vec::with_capacity(self.layout.len());
        let mut x = LEFT;
        let mut gap = (x, 0.0);
        let mut slot = 0;
        let collapsed = self.drop_slot.is_some();
        for (i, &(_, w)) in self.layout.iter().enumerate() {
            if collapsed && Some(i) == self.dragging {
                xs.push(x);
                continue;
            }
            if let Some((at, gw)) = self.drop_slot
                && at == slot
            {
                gap = (x, gw);
                x += gw + SPACING;
            }
            xs.push(x);
            x += w + SPACING;
            slot += 1;
        }
        if let Some((at, gw)) = self.drop_slot
            && at >= slot
        {
            gap = (x, gw);
        }
        if self.drop_slot.is_none() {
            // Closing where it was.
            gap = (self.shown_gap.0, 0.0);
        }
        (xs, gap)
    }

    /// Move what's drawn towards the targets; whether it's still moving.
    fn step(&mut self) -> bool {
        let (xs, gap) = self.targets();
        if self.shown_x.len() != xs.len() {
            self.shown_x = xs.clone();
        }
        let now = std::time::Instant::now();
        let Some(last) = self.tick else {
            self.shown_x = xs;
            self.shown_gap = gap;
            return false;
        };
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let k = if crate::kit::focus::instant() {
            1.0
        } else {
            1.0 - (-dt / EASE).exp()
        };
        let mut moving = false;
        let mut ease = |v: &mut f32, t: f32| {
            *v += (t - *v) * k;
            if (t - *v).abs() < 0.25 {
                *v = t;
            } else {
                moving = true;
            }
        };
        for (v, t) in self.shown_x.iter_mut().zip(&xs) {
            ease(v, *t);
        }
        // A target appearing opens where it is (D-354); only moving to
        // another slot slides it.
        if self.shown_gap.1 < 0.5 && gap.1 > 0.0 {
            self.shown_gap.0 = gap.0;
        }
        ease(&mut self.shown_gap.0, gap.0);
        ease(&mut self.shown_gap.1, gap.1);
        self.tick = moving.then_some(now);
        moving
    }

    /// The drop target's rect (window px), if it shows.
    fn gap_rect(&self) -> Option<Rect> {
        let (x, w) = self.shown_gap;
        if w < 0.5 || self.rowed() {
            return None;
        }
        let r = Rect::new(
            self.bounds.x + x - self.scroll,
            self.bounds.y,
            w,
            self.bounds.h,
        );
        let room = if self.inline { r.h } else { r.h - 1.0 };
        let h = self.pill_height().min(room - 4.0);
        Some(Rect::new(r.x, r.y + ((room - h) / 2.0).round(), r.w, h))
    }

    /// Show the close-all button at the bar's right (tabs leave it room);
    /// returns what to repaint.
    pub fn set_close_all(&mut self, shown: bool) -> Rect {
        if shown == self.close_all {
            return Rect::default();
        }
        self.close_all = shown;
        self.hover_close_all = false;
        let max = (self.total_width() - self.view_width()).max(0.0);
        self.scroll = self.scroll.min(max);
        // The selected tab kept in view, not under the button (as the
        // owner's trailing room, D-1111).
        self.scroll_to_selected();
        self.bounds
    }

    pub fn shows_close_all(&self) -> bool {
        self.close_all
    }

    /// The width tabs show in (the bar's, less the owner's trailing room
    /// and the close-all button's).
    fn view_width(&self) -> f32 {
        if self.column() {
            return self.bounds.w;
        }
        (self.bounds.w - self.trailing - self.trailing_inset()).max(0.0)
    }

    /// Keep `w` px at the bar's right for the owner's controls, placed
    /// over it (`trailing_inset` from the right edge); tabs fade out
    /// before it. Returns what to repaint.
    pub fn set_trailing(&mut self, w: f32) -> Rect {
        if w == self.trailing {
            return Rect::default();
        }
        self.trailing = w;
        let max = (self.total_width() - self.view_width()).max(0.0);
        self.scroll = self.scroll.min(max);
        // The selected tab kept in view, not under the room.
        self.scroll_to_selected();
        self.bounds
    }

    /// How far below the bar's top a control `h` tall sits in the
    /// trailing room: centred in the first row.
    pub fn trailing_top(&self, h: f32) -> f32 {
        if self.rowed() {
            4.0 + ((ROW_H - h) / 2.0).round()
        } else {
            ((TAB_BAR_HEIGHT - 1.0 - h) / 2.0).round()
        }
    }

    /// How far the trailing room's right edge is from the bar's: the
    /// close-all button's room when it shows.
    pub fn trailing_inset(&self) -> f32 {
        if self.close_all && !self.column() {
            ACCESSORY + 2.0 * ACCESSORY_MARGIN
        } else {
            0.0
        }
    }

    /// The close-all button's square (window px).
    pub fn close_all_rect(&self) -> Rect {
        let b = self.bounds;
        // Wrapped (S23): in the first row.
        if self.rowed() {
            return Rect::new(
                b.x + b.w - ACCESSORY_MARGIN - ACCESSORY,
                b.y + 4.0 + ((ROW_H - ACCESSORY) / 2.0).round(),
                ACCESSORY,
                ACCESSORY,
            );
        }
        let room = if self.inline { b.h } else { b.h - 1.0 };
        Rect::new(
            b.x + b.w - ACCESSORY_MARGIN - ACCESSORY,
            b.y + ((room - ACCESSORY) / 2.0).round(),
            ACCESSORY,
            ACCESSORY,
        )
    }

    fn in_close_all(&self, pos: (f32, f32)) -> bool {
        let r = self.close_all_rect();
        self.close_all
            && !self.column()
            && pos.0 >= r.x
            && pos.0 < r.x + r.w
            && pos.1 >= r.y
            && pos.1 < r.y + r.h
    }

    /// The selected tab stays grey with the focus in its group (D-451):
    /// RustRover's Terminal's, where other tool windows' turn blue.
    pub fn stays_grey(mut self) -> Self {
        self.stays_grey = true;
        self
    }

    /// For a row shared with other things, e.g. a tool window's title
    /// accessory: as tall as the row, taking the width left, drawn over
    /// the row's own background with no border below.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// IntelliJ's small tabs (a tool window's title row): 22 px pills
    /// instead of 28, the same font (D-137).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    fn pill_height(&self) -> f32 {
        if self.small { PILL_SMALL } else { PILL }
    }

    fn pad(&self) -> f32 {
        if self.small { PAD_SMALL } else { PAD }
    }

    pub fn on_select(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    pub fn on_close(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_close = Some(Box::new(f));
        self
    }

    pub fn tabs(&self) -> &[TabItem] {
        &self.tabs
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Replace all tabs; returns the bar's rect to repaint.
    pub fn set_tabs(&mut self, tabs: Vec<TabItem>, selected: Option<usize>) -> Rect {
        self.shaped = vec![None; tabs.len()];
        self.tabs = tabs;
        self.selected = selected.filter(|&i| i < self.tabs.len());
        self.hover = None;
        self.hover_close = None;
        self.layout.clear();
        self.shown_x.clear();
        // A drag doesn't survive its tabs changing under it.
        self.press = None;
        self.dragging = None;
        self.drop_slot = None;
        self.shown_gap = (0.0, 0.0);
        self.tick = None;
        self.reveal.clear();
        self.reveal_anim.clear();
        self.reveal_selected = self.selected.is_some();
        self.bounds
    }

    /// Change one tab's title or modified dot; returns what to repaint.
    pub fn set_tab(&mut self, i: usize, item: TabItem) -> Rect {
        if self.tabs.get(i) == Some(&item) {
            return Rect::default();
        }
        let width_changes = self.tabs.get(i).is_none_or(|t| {
            t.title != item.title
                || t.working != item.working
                || t.needs_input != item.needs_input
                || t.icon.is_some() != item.icon.is_some()
                || t.preview != item.preview
                || t.pinned != item.pinned
        });
        if let Some(t) = self.tabs.get_mut(i) {
            *t = item;
        }
        if let Some(s) = self.shaped.get_mut(i) {
            *s = None;
        }
        if width_changes {
            self.layout.clear();
            self.bounds // later tabs move
        } else if self.reveal_changes() {
            // Room made for the modified dot, or given back (D-437).
            self.bounds
        } else {
            self.tab_rect(i)
        }
    }

    /// Select a tab; returns the rects to repaint (old and new tab).
    pub fn set_selected(&mut self, i: Option<usize>) -> Vec<Rect> {
        let i = i.filter(|&i| i < self.tabs.len());
        if i == self.selected {
            return Vec::new();
        }
        let old = self.selected;
        self.selected = i;
        let mut rects: Vec<Rect> = [old, i]
            .into_iter()
            .flatten()
            .map(|t| self.tab_rect(t))
            .collect();
        // Their close buttons' room changes, moving the tabs after them
        // (D-437).
        if self.reveal_changes() {
            rects = vec![self.bounds];
        }
        // Keep the selected tab in view.
        if self.scroll_to_selected() {
            rects = vec![self.bounds];
        }
        rects
    }

    /// Scroll the selected tab into view, clear of the fades at the edges
    /// (none at the ends); returns whether the scroll changed. Before the
    /// tabs are placed or the bar has a width, it's done when they are.
    fn scroll_to_selected(&mut self) -> bool {
        let Some(i) = self.selected else {
            return false;
        };
        let Some(&(x, w)) = self.layout.get(i).filter(|_| self.bounds.w > 0.0) else {
            self.reveal_selected = true;
            return false;
        };
        self.reveal_selected = false;
        if self.rowed() {
            return false;
        }
        let view = self.view_width();
        let before = self.scroll;
        let max = (self.total_width() - view).max(0.0);
        // A wider bar shows more: no scrolling past the last tab.
        self.scroll = self.scroll.min(max);
        let fade = if self.inline { 0.0 } else { FADE };
        // A tab wider than the view shows its start (its title), not its
        // end (D-1111).
        if x - self.scroll < fade || w > view - 2.0 * fade {
            self.scroll = (x - fade).clamp(0.0, max);
        } else if x + w - self.scroll > view - fade {
            self.scroll = (x + w + fade - view).clamp(0.0, max);
        }
        self.scroll != before
    }

    /// The tabs' width, with the same pad after the last as before the
    /// first (D-358), so a scrolled bar ends clear of its edge.
    fn total_width(&self) -> f32 {
        self.layout.last().map_or(0.0, |&(x, w)| x + w + LEFT)
    }

    /// Some tab's close room isn't where it should be (D-437).
    fn reveal_changes(&self) -> bool {
        (0..self.reveal.len()).any(|i| self.reveal[i] != self.reveal_target(i))
    }

    /// The tabs' places aren't those their reveal gives (a selection set
    /// by the owner: drawn next, placed then).
    fn layout_stale(&self) -> bool {
        self.layout.len() != self.natural.len()
    }

    /// The tab's pill: its rect inset from the bar's edges.
    fn pill_rect(&self, i: usize) -> Rect {
        let r = self.tab_rect(i);
        // Centred; a bar's bottom border isn't part of its height.
        let room = if self.inline || self.rowed() {
            r.h
        } else {
            r.h - 1.0
        };
        let h = self.pill_height().min(room - 4.0);
        Rect::new(r.x, r.y + ((room - h) / 2.0).round(), r.w, h)
    }

    /// Where a working tab's spinner goes: right after the title, in the
    /// room the tab has for it, still while the close button's room opens
    /// or closes after it (D-440).
    fn spinner_rect(&self, i: usize) -> Rect {
        let p = self.pill_rect(i);
        let icon = if self.tabs.get(i).is_some_and(|t| t.icon.is_some()) {
            ICON + GAP
        } else {
            0.0
        };
        let title = self
            .shaped
            .get(i)
            .and_then(|s| s.as_ref())
            .map_or(0.0, |(scale, l)| l.width / scale);
        Rect::new(
            // As far from the title as the icon is (D-1040).
            p.x + self.pad() + self.lead(i) + icon + title + GAP,
            p.y + (p.h - SPINNER) / 2.0,
            SPINNER,
            SPINNER,
        )
    }

    /// The tab's rect in window coordinates (as last drawn): its slot, the
    /// bar's full height (what repaints and takes clicks).
    pub fn tab_rect(&self, i: usize) -> Rect {
        if self.rowed() {
            return match self.layout.get(i) {
                Some(&(x, w)) => {
                    let row = self.rows.get(i).copied().unwrap_or(0) as f32;
                    Rect::new(
                        self.bounds.x + x,
                        self.bounds.y + 4.0 + row * ROW_H - self.scroll,
                        w,
                        ROW_H,
                    )
                }
                None => self.bounds,
            };
        }
        let shown = self.shown_x.get(i).copied();
        match self.layout.get(i) {
            Some(&(x, w)) => Rect::new(
                self.bounds.x + shown.unwrap_or(x) - self.scroll,
                self.bounds.y,
                w,
                self.bounds.h,
            ),
            None => self.bounds,
        }
    }

    fn close_rect(&self, i: usize) -> Rect {
        let t = self.pill_rect(i);
        if self.close_button == CloseButton::Left && self.closes(i) {
            return Rect::new(t.x + PAD_RIGHT, t.y + (t.h - CLOSE) / 2.0, CLOSE, CLOSE);
        }
        Rect::new(
            t.x + t.w - PAD_RIGHT - CLOSE,
            t.y + (t.h - CLOSE) / 2.0,
            CLOSE,
            CLOSE,
        )
    }

    /// Tabs cut off at the bar's edges fade out (IntelliJ's): a gradient
    /// of the bar's background over the last `FADE` px before each edge
    /// that has more tabs beyond it, a device pixel's column at a time,
    /// and the trailing room covered (tabs run on under it).
    fn draw_fades(&self, cx: &mut DrawCx) {
        let b = self.bounds;
        let bg = theme::BG.get();
        let view = self.view_width();
        let max = (self.total_width() - view).max(0.0);
        let (left, right) = (self.scroll > 0.5, self.scroll < max - 0.5);
        if view >= b.w && !left && !right {
            return;
        }
        // Over the tabs' titles too (a layer's text paints over its
        // quads); what's drawn after (the owner's controls) over them.
        cx.scene.push_layer();
        // Clear of the border (below the bar, or above it at the bottom).
        let (y, h) = if self.placement == TabPlacement::Bottom {
            (b.y + 1.0, b.h - 1.0)
        } else {
            (b.y, b.h - 1.0)
        };
        if view < b.w {
            cx.scene
                .quad(Quad::fill(Rect::new(b.x + view, y, b.w - view, h), bg));
        }
        let s = cx.scale;
        let fade = |cx: &mut DrawCx, from: f32, towards_right: bool| {
            let from = (from * s).round() / s;
            let steps = (FADE * s).round() as usize;
            for k in 0..steps {
                // Column k's middle: none at the inner edge, nearly all
                // at the outer.
                let a = (k as f32 + 0.5) / steps as f32;
                let x = if towards_right {
                    from + k as f32 / s
                } else {
                    from + (steps - 1 - k) as f32 / s
                };
                cx.scene.quad(Quad::fill(
                    Rect::new(x, y, 1.0 / s, h),
                    bg.with_alpha(bg.a * a),
                ));
            }
        };
        if left {
            fade(cx, b.x, false);
        }
        if right {
            fade(cx, b.x + view - FADE, true);
        }
    }

    fn tab_at(&self, pos: (f32, f32)) -> Option<usize> {
        if !self.column() && pos.0 >= self.bounds.x + self.view_width() {
            return None;
        }
        // Each tab has half the gap on either side (D-442): the mouse
        // goes from one tab straight to the next, never over no tab, so
        // one's close button hides as the next's shows, in step.
        let half = SPACING / 2.0;
        if self.rowed() {
            return (0..self.layout.len()).find(|&i| {
                let r = self.tab_rect(i);
                pos.0 >= r.x - half && pos.0 < r.x + r.w + half && pos.1 >= r.y && pos.1 < r.y + r.h
            });
        }
        (0..self.layout.len()).find(|&i| {
            let r = self.tab_rect(i);
            pos.0 >= r.x - half && pos.0 < r.x + r.w + half && pos.1 >= r.y && pos.1 < r.y + r.h
        })
    }

    fn in_close(&self, i: usize, pos: (f32, f32)) -> bool {
        if !self.closes(i) || self.close_button == CloseButton::Hidden {
            return false;
        }
        let r = self.close_rect(i);
        pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
    }

    /// Tabs that can't close (no `on_close`: views, not documents) have
    /// no close button and no room for one.
    fn shows_close(&self, i: usize) -> bool {
        let pinned = self.tabs.get(i).is_some_and(|t| t.pinned);
        self.closes(i)
            && (pinned
                || (self.close_button != CloseButton::Hidden
                    && (self.always_close
                        || self.close_button == CloseButton::Left
                        || self.selected == Some(i)
                        || self.hover == Some(i))))
    }

    /// Tab `i` has a close button: the bar's tabs close, and it isn't fixed.
    fn closes(&self, i: usize) -> bool {
        self.on_close.is_some() && !self.tabs.get(i).is_some_and(|t| t.fixed)
    }

    /// Shape titles and lay tabs out (draw time, when a text system exists).
    fn ensure_layout(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped.len() != self.tabs.len() {
            self.shaped = vec![None; self.tabs.len()];
            self.layout.clear();
        }
        if self.layout.len() == self.tabs.len()
            && self.natural.len() == self.tabs.len()
            && self
                .shaped
                .iter()
                .all(|s| s.as_ref().is_some_and(|(s, _)| *s == scale))
        {
            return;
        }
        let style = ui_style(theme::UI_FONT_SIZE);
        let pad = self.pad();
        self.natural.clear();
        self.badges.clear();
        let mut small = ui_style(theme::UI_FONT_SIZE - 1.0);
        small.weight = 600.0;
        for (i, tab) in self.tabs.iter().enumerate() {
            let line = match &self.shaped[i] {
                Some((s, l)) if *s == scale => l.clone(),
                _ => {
                    let color = tab.color.map_or(theme::UI_TEXT.get(), |p| p.get());
                    let l = if tab.preview {
                        let italic = oxide_render::SpanStyle {
                            italic: true,
                            ..color.into()
                        };
                        text.shape_line_styled(
                            &tab.title,
                            &[(0..tab.title.len(), italic)],
                            color,
                            &style,
                            scale,
                        )
                    } else {
                        text.shape_line(&tab.title, &[], color, &style, scale)
                    };
                    self.shaped[i] = Some((scale, l.clone()));
                    l
                }
            };
            let icon = if tab.icon.is_some() { ICON + GAP } else { 0.0 };
            let badge = tab
                .badge
                .as_ref()
                .map(|b| text.shape_line(b, &[], theme::TEXT_MUTED.get(), &small, scale));
            let badge_w = badge
                .as_ref()
                .map_or(0.0, |l| GAP + badge_width(l.width / scale));
            self.badges.push(badge);
            let spinner = if tab.working || tab.needs_input {
                GAP + SPINNER
            } else {
                0.0
            };
            // The close button's room, beyond the pad a tab without one
            // ends with (shown as much as `reveal` says, D-437).
            let room = if self.on_close.is_some() && !tab.fixed {
                GAP + CLOSE + PAD_RIGHT - pad
            } else {
                0.0
            };
            self.natural.push((
                pad + icon + line.width / scale + badge_w + spinner + pad,
                room,
            ));
        }
        if self.reveal.len() != self.tabs.len() {
            self.step_reveal();
        }
        self.place();
    }
}

/// A Material-style spinner (D-404): an arc that turns, growing to most
/// of a circle and shrinking back each cycle, its head and tail eased in
/// turn (Material's indeterminate circular progress). The renderer draws
/// quads and glyphs only, so the stroke is overlapping round quads a
/// fraction of a pixel apart along the arc (round caps for free). It
/// repaints only its own rect, 60 times a second, while it's shown.
pub(crate) fn draw_spinner(cx: &mut DrawCx, r: Rect, epoch: std::time::Instant) {
    draw_spinner_in(cx, r, epoch, theme::UI_TEXT_SECONDARY.get());
}

/// [`draw_spinner`] in `color` (a loading button's, fading in; D-573).
pub(crate) fn draw_spinner_in(
    cx: &mut DrawCx,
    r: Rect,
    epoch: std::time::Instant,
    color: oxide_render::Color,
) {
    let t = epoch.elapsed().as_secs_f32();
    let (tail, head) = spinner_arc(t);
    let (cx0, cy0) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let size = r.w.min(r.h);
    let stroke = (size * 0.14).max(1.5);
    let ring = size / 2.0 - stroke / 2.0;
    // Discs every 0.3 px of the arc: their union reads as a smooth stroke.
    let sweep = (head - tail) * std::f32::consts::TAU;
    let n = ((sweep * ring / 0.3).ceil() as usize).max(1);
    let start = tail * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    for k in 0..=n {
        let a = start + sweep * k as f32 / n as f32;
        let c = Rect::new(
            cx0 + ring * a.cos() - stroke / 2.0,
            cy0 + ring * a.sin() - stroke / 2.0,
            stroke,
            stroke,
        );
        cx.scene.quad(Quad::fill(c, color).rounded(stroke / 2.0));
    }
    cx.set_needs_display_in_at(r, std::time::Instant::now() + SPIN_FRAME);
}

/// Where the spinner's arc runs at `t` seconds, as fractions of a turn
/// clockwise from the top (tail, head; head > tail). The whole turns once
/// every 2 s; each 1.33 s cycle the head runs ahead (the arc grows from
/// 3 % to 78 % of the circle), then the tail catches up, each eased in and
/// out, so the arc ends a cycle 0.75 turns on from where it began and the
/// next cycle starts exactly there.
fn spinner_arc(t: f32) -> (f32, f32) {
    const CYCLE: f32 = crate::theme::motion::SPINNER_CYCLE.as_secs_f32();
    const TURN: f32 = crate::theme::motion::SPINNER_TURN.as_secs_f32();
    const MIN: f32 = 0.03;
    const GROW: f32 = 0.75;
    let ease = |x: f32| crate::theme::motion::EASE_TRAVEL.at(x);
    let cycles = t / CYCLE;
    let k = cycles.floor();
    let u = cycles - k;
    let (tail, head) = if u < 0.5 {
        (0.0, GROW * ease(u * 2.0))
    } else {
        (GROW * ease((u - 0.5) * 2.0), GROW)
    };
    // Keep the numbers small: only the fraction of a turn matters.
    let base = (t / TURN + k * GROW).fract();
    (base + tail, base + head + MIN)
}

#[cfg(test)]
mod spinner_tests {
    use super::spinner_arc;

    /// The arc never jumps: sampled finely across several cycles, its
    /// ends (and length) move only a little between samples, across cycle
    /// boundaries too, and its length stays between the least and most.
    #[test]
    fn the_arc_moves_smoothly_and_stays_in_range() {
        let wrap = |d: f32| d - d.round();
        let mut last = spinner_arc(0.0);
        for i in 1..6000 {
            let t = i as f32 * 0.001;
            let (tail, head) = spinner_arc(t);
            let len = head - tail;
            assert!((0.029..=0.781).contains(&len), "length {len} at {t}");
            assert!(wrap(tail - last.0).abs() < 0.01, "tail jumped at {t}");
            assert!(wrap(head - last.1).abs() < 0.01, "head jumped at {t}");
            last = (tail, head);
        }
    }
}

impl Widget for TabBar {
    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.tabs.len()];
    }

    fn style(&self) -> Style {
        if self.inline {
            // As wide as its tabs (so what follows sits after them),
            // shrinking (and scrolling) when the row runs out of room.
            return Style {
                flex_grow: 0.0,
                flex_shrink: 1.0,
                min_size: taffy::Size {
                    width: taffy::LengthPercentageAuto::length(0.0),
                    height: taffy::LengthPercentageAuto::auto(),
                },
                size: taffy::Size {
                    width: Dimension::auto(),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            };
        }
        if self.column() {
            // At the left or right: a column the group's height.
            return Style {
                flex_shrink: 0.0,
                size: taffy::Size {
                    width: Dimension::length(COLUMN_W),
                    height: Dimension::auto(),
                },
                ..Default::default()
            };
        }
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: if self.overflow == TabOverflow::Wrap {
                    Dimension::auto()
                } else {
                    Dimension::length(TAB_BAR_HEIGHT)
                },
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        if !self.inline && self.column() {
            // Its tabs' height (stretched to the group's beside its editor).
            self.bounds.w = COLUMN_W;
            self.ensure_layout(cx.text, cx.scale);
            self.place();
            return (COLUMN_W, self.row_count() as f32 * ROW_H + 8.0);
        }
        if !self.inline && self.overflow == TabOverflow::Wrap {
            // As many rows as the tabs take at this width.
            if let Some(w) = width.filter(|w| *w > 0.0) {
                self.bounds.w = w;
            }
            self.ensure_layout(cx.text, cx.scale);
            self.place();
            let h = self.row_count() as f32 * ROW_H + 8.0 + 1.0;
            return (0.0, h.max(TAB_BAR_HEIGHT));
        }
        if !self.inline {
            return (0.0, TAB_BAR_HEIGHT);
        }
        self.ensure_layout(cx.text, cx.scale);
        let w = self.layout.last().map_or(0.0, |(x, w)| x + w + LEFT);
        (w, self.pill_height())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        // Narrower or wider (a split, a resize; D-1111): the selected tab
        // kept in view, when the tabs are placed below.
        if b.w != self.bounds.w && self.selected.is_some() {
            self.reveal_selected = true;
        }
        self.bounds = b;
        let scale = cx.scale;
        self.ensure_layout(cx.text, scale);
        // Close buttons' room growing or shrinking (D-437): the tabs
        // placed again, the bar repainted next frame (and an inline one,
        // as wide as its tabs, measured again).
        let before = self.total_width();
        let rows_before = self.row_count();
        let (changed, revealing) = self.step_reveal();
        if changed || self.layout_stale() {
            self.place();
            if self.inline && self.total_width() != before {
                cx.set_needs_measure();
            }
        }
        // Wrapped (S23): another row, or one fewer, is another height.
        // A tab selected before the tabs were placed: scrolled to now.
        if self.reveal_selected && !self.layout_stale() && self.scroll_to_selected() {
            cx.set_needs_display_in_at(b, std::time::Instant::now());
        }
        if self.overflow == TabOverflow::Wrap && !self.column() && self.row_count() != rows_before {
            cx.set_needs_measure();
        }
        if revealing {
            cx.set_needs_display_in_at(b, std::time::Instant::now() + ANIM_FRAME);
        }
        // Tabs moving aside for a dragged one, and its drop target
        // (D-344): a frame at a time until they're there.
        if self.step() {
            cx.set_needs_display_in_at(b, std::time::Instant::now() + ANIM_FRAME);
        }
        if !self.inline {
            cx.scene.quad(Quad::fill(b, theme::BG.get()));
            // A plain border separates the bar from what it serves (S23:
            // on whichever side that is).
            let border = match self.placement {
                TabPlacement::Top => Rect::new(b.x, b.y + b.h - 1.0, b.w, 1.0),
                TabPlacement::Bottom => Rect::new(b.x, b.y, b.w, 1.0),
                TabPlacement::Left => Rect::new(b.x + b.w - 1.0, b.y, 1.0, b.h),
                TabPlacement::Right => Rect::new(b.x, b.y, 1.0, b.h),
            };
            cx.scene.quad(Quad::fill(border, theme::SHELL.get()));
        }
        // Where the dragged tab would land: a slot in the shell's colour.
        if let Some(g) = self.gap_rect() {
            cx.scene
                .quad(Quad::fill(g, theme::SHELL.get()).rounded(RADIUS));
        }
        for i in 0..self.tabs.len() {
            let r = self.tab_rect(i);
            if r.x + r.w < b.x || r.x > b.x + b.w || r.y + r.h < b.y || r.y > b.y + b.h {
                continue;
            }
            // The dragged tab: gone from its place while its own bar
            // shows where it lands; dimmed while that's elsewhere.
            let dragged = self.dragging == Some(i);
            if dragged && self.drop_slot.is_some() {
                continue;
            }
            let selected = self.selected == Some(i) && !dragged;
            let alpha = if dragged { 0.4 } else { 1.0 };
            let pill = self.pill_rect(i);
            if selected {
                let (fill, border) = if self.focused {
                    (FOCUSED, FOCUSED_BORDER)
                } else {
                    (SELECTED, SELECTED_BORDER)
                };
                cx.scene.quad(
                    Quad::fill(pill, fill.get())
                        .rounded(RADIUS)
                        .border(1.0, border.get()),
                );
            } else if self.hover == Some(i) {
                if let Some(t) = self.tabs[i].tint {
                    cx.scene.quad(Quad::fill(pill, t.get()).rounded(RADIUS));
                }
                cx.scene.quad(Quad::fill(pill, HOVER.get()).rounded(RADIUS));
            } else if let Some(t) = self.tabs[i].tint {
                cx.scene.quad(Quad::fill(pill, t.get()).rounded(RADIUS));
            }
            let mut x = r.x + self.pad() + self.lead(i);
            // A squeezed or column tab's title stops at its pill (S23).
            cx.scene.push_clip(Rect::new(
                pill.x,
                pill.y,
                (pill.w
                    - if self.close_button == CloseButton::Left {
                        4.0
                    } else {
                        PAD_RIGHT
                    })
                .max(0.0),
                pill.h,
            ));
            if let Some(icon) = &self.tabs[i].icon {
                let y = pill.y + (pill.h - ICON) / 2.0;
                let at = ((x * scale).round() / scale, (y * scale).round() / scale);
                cx.text.paint_icon(cx.scene, icon, at, ICON, alpha);
                x += ICON + GAP;
            }
            if let Some((_, line)) = &self.shaped[i] {
                let line = line.clone();
                let y = pill.y + (pill.h - line.height / scale) / 2.0;
                cx.text.paint_line_with_opacity(
                    cx.scene,
                    &line,
                    ((x * scale).round() / scale, y),
                    alpha,
                );
                // Its count, in a bubble after the title.
                if let Some(Some(n)) = self.badges.get(i) {
                    let n = n.clone();
                    let bx = x + line.width / scale + GAP;
                    let bw = badge_width(n.width / scale);
                    let by = pill.y + (pill.h - BADGE_H) / 2.0;
                    cx.scene.quad(
                        Quad::fill(Rect::new(bx, by, bw, BADGE_H), theme::FILL.get())
                            .rounded(BADGE_H / 2.0),
                    );
                    let ny = by + (BADGE_H - n.height / scale) / 2.0;
                    let nx = bx + (bw - n.width / scale) / 2.0;
                    cx.text.paint_line_with_opacity(
                        cx.scene,
                        &n,
                        ((nx * scale).round() / scale, (ny * scale).round() / scale),
                        alpha,
                    );
                }
            }
            cx.scene.pop_clip();
            if self.tabs[i].needs_input {
                // Still: nothing to redraw until it's answered.
                let sr = self.spinner_rect(i);
                let d = NEEDS_DOT;
                let dot = Rect::new(sr.x + (sr.w - d) / 2.0, sr.y + (sr.h - d) / 2.0, d, d);
                cx.scene
                    .quad(Quad::fill(dot, theme::ATTENTION.get()).rounded(d / 2.0));
            } else if self.tabs[i].working {
                let sr = self.spinner_rect(i);
                draw_spinner(cx, sr, self.epoch);
            }
            // Close button (hover/selected) or modified dot.
            let c = self.close_rect(i);
            if dragged {
                // Neither while it's carried.
            } else if self.shows_close(i) && self.reveal.get(i).is_none_or(|&r| r > 0.0) {
                // IntelliJ's `closeSmall` icon; hovered, its circled
                // variant. Revealed (D-437): out from behind the title,
                // fading in with the room it gets.
                let icon = if self.tabs[i].pinned {
                    // Pinned (D-587): its pin, clicked to unpin.
                    crate::icons::general_pin()
                } else if self.hover_close == Some(i) {
                    crate::icons::close_small_hovered()
                } else {
                    crate::icons::close_small()
                };
                let r = self.reveal.get(i).copied().unwrap_or(1.0);
                let at = ((c.x * scale).round() / scale, (c.y * scale).round() / scale);
                let left = if self.close_button == CloseButton::Left {
                    c.x
                } else {
                    self.shaped
                        .get(i)
                        .and_then(|s| s.as_ref())
                        .map_or(c.x, |(_, l)| x + l.width / scale + GAP / 2.0)
                        .min(c.x)
                };
                cx.scene.push_clip(Rect::new(
                    left.max(pill.x),
                    pill.y,
                    (pill.x + pill.w - left).max(0.0),
                    pill.h,
                ));
                cx.text.paint_icon(cx.scene, icon, at, CLOSE, r);
                cx.scene.pop_clip();
            } else if self.tabs[i].modified {
                let d = 6.0;
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(c.x + (c.w - d) / 2.0, c.y + (c.h - d) / 2.0, d, d),
                        theme::TEXT_MUTED.get(),
                    )
                    .rounded(d / 2.0),
                );
            }
        }
        if !self.inline && !self.rowed() {
            self.draw_fades(cx);
        }
        if self.close_all && !self.column() {
            let r = self.close_all_rect();
            if self.hover_close_all {
                cx.scene.quad(Quad::fill(r, HOVER.get()).rounded(4.0));
            }
            let icon = crate::icons::close_small();
            let at = (
                ((r.x + (r.w - CLOSE) / 2.0) * scale).round() / scale,
                ((r.y + (r.h - CLOSE) / 2.0) * scale).round() / scale,
            );
            cx.text.paint_icon(cx.scene, icon, at, CLOSE, 1.0);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let on = self.in_close_all(*pos);
                if on != self.hover_close_all {
                    self.hover_close_all = on;
                    cx.set_needs_display_in(self.close_all_rect());
                }
                let hover = self.tab_at(*pos);
                // Hovering a tab shows its close button, so it can be hovered.
                let hover_close = hover.filter(|&i| self.in_close(i, *pos));
                if (hover, hover_close) != (self.hover, self.hover_close) {
                    for i in [self.hover, hover].into_iter().flatten() {
                        cx.set_needs_display_in(self.tab_rect(i));
                    }
                    let grows = hover != self.hover && !self.always_close;
                    self.hover = hover;
                    self.hover_close = hover_close;
                    // A tab revealing its close button (or hiding it)
                    // moves the ones after it (D-437).
                    if grows && self.reveal_changes() {
                        cx.set_needs_display();
                    }
                }
                true
            }
            Event::MouseExited => {
                if let Some(i) = self.hover.take() {
                    cx.set_needs_display_in(self.tab_rect(i));
                    if self.reveal_changes() {
                        cx.set_needs_display();
                    }
                }
                if std::mem::take(&mut self.hover_close_all) {
                    cx.set_needs_display_in(self.close_all_rect());
                }
                self.hover_close = None;
                true
            }
            Event::MouseDown { pos, button, .. } => {
                if *button == MouseButton::Left && self.in_close_all(*pos) {
                    if let Some(f) = &mut self.on_close_all {
                        f(cx);
                    }
                    return true;
                }
                let Some(i) = self.tab_at(*pos) else {
                    return true;
                };
                if *button == MouseButton::Right {
                    if let Some(f) = &mut self.on_menu {
                        f(cx, i, *pos);
                    }
                    return true;
                }
                let close = (*button == MouseButton::Middle && self.on_close.is_some())
                    || (*button == MouseButton::Left
                        && self.shows_close(i)
                        && self.in_close(i, *pos));
                // ⌥-click on a close button: the other tabs close (S23).
                if close
                    && *button == MouseButton::Left
                    && cx.modifiers().alt_key()
                    && let Some(f) = &mut self.on_close_others
                {
                    f(cx, i);
                    return true;
                }
                // A press on a tab may become a drag (D-344).
                if !close
                    && *button == MouseButton::Left
                    && (self.on_reorder.is_some() || self.on_drag.is_some())
                {
                    self.press = Some((i, *pos));
                }
                let cb = if close {
                    &mut self.on_close
                } else {
                    &mut self.on_select
                };
                if let Some(f) = cb {
                    f(cx, i);
                }
                true
            }
            Event::MouseDragged { pos } => {
                let Some((i, at)) = self.press else {
                    return false;
                };
                if self.dragging.is_none() {
                    if (pos.0 - at.0).hypot(pos.1 - at.1) < DRAG_START || i >= self.tabs.len() {
                        return true;
                    }
                    self.dragging = Some(i);
                    self.hover = None;
                    self.hover_close = None;
                    cx.set_needs_display_in(self.bounds);
                    // Picked up: carried at the pointer, held where it was
                    // pressed (D-354).
                    let pill = self.pill_rect(i);
                    let grab = (at.0 - pill.x, at.1 - pill.y);
                    let ghost = TabGhost {
                        icon: self.tabs[i].icon.clone(),
                        title: self.shaped.get(i).cloned().flatten().map(|(_, l)| l),
                        size: (pill.w, pill.h),
                        pad: self.pad(),
                    };
                    let id = cx.show_overlay(
                        ghost,
                        Rect::new(pos.0 - grab.0, pos.1 - grab.1, 1.0, 1.0),
                        OverlayOptions {
                            placement: Placement::At,
                            dismiss_on_outside_click: false,
                            ..Default::default()
                        },
                    );
                    self.ghost = Some((id, grab));
                }
                if let Some((id, grab)) = self.ghost {
                    cx.move_overlay(id, Rect::new(pos.0 - grab.0, pos.1 - grab.1, 1.0, 1.0));
                }
                if let Some(f) = &mut self.on_drag {
                    f(cx, TabDrag::Move { from: i, pos: *pos });
                } else {
                    // Within the bar: room made where it would go.
                    let slot = self
                        .over(*pos)
                        .then(|| (self.slot_at(pos.0), self.dragged_width()));
                    let r = self.set_drop_slot(slot);
                    cx.set_needs_display_in(r);
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                let press = self.press.take();
                if let Some((id, _)) = self.ghost.take() {
                    cx.close_overlay(id);
                }
                let Some(from) = self.dragging.take() else {
                    return press.is_some();
                };
                if let Some(f) = &mut self.on_drag {
                    let slot = self.drop_slot.map(|(s, _)| s);
                    f(
                        cx,
                        TabDrag::Drop {
                            from,
                            pos: *pos,
                            slot,
                        },
                    );
                } else if let Some((to, _)) = self.drop_slot
                    && to != from
                    && let Some(f) = &mut self.on_reorder
                {
                    // The owner sets the tabs in their new order, where
                    // the target was: nothing jumps.
                    f(cx, from, to);
                }
                // Released elsewhere (or kept in place): back where it was.
                self.drop_slot = None;
                self.shown_x.clear();
                self.shown_gap = (0.0, 0.0);
                self.tick = None;
                cx.set_needs_display_in(self.bounds);
                true
            }
            Event::Scroll { dy, .. } if self.column() => {
                let max = (self.row_count() as f32 * ROW_H + 8.0 - self.bounds.h).max(0.0);
                let s = cx.scale();
                let to = ((self.scroll + dy).clamp(0.0, max) * s).round() / s;
                if to != self.scroll {
                    self.scroll = to;
                    cx.set_needs_display();
                }
                true
            }
            Event::Scroll { dx, dy, .. } => {
                let max = (self.total_width() - self.view_width()).max(0.0);
                // Vertical wheels scroll tabs too, as in IntelliJ.
                let d = if dx.abs() > dy.abs() { *dx } else { *dy };
                let s = cx.scale();
                let to = ((self.scroll + d).clamp(0.0, max) * s).round() / s;
                if to != self.scroll {
                    self.scroll = to;
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    /// A tab's tooltip (its file's path, D-230).
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        if self.in_close_all(pos) {
            return Some("Close All Tabs in This Split".into());
        }
        self.tabs.get(self.tab_at(pos)?)?.tooltip.clone()
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TabList);
        for (i, tab) in self.tabs.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::Tab);
            if tab.needs_input {
                n.set_label(format!("{} (needs input)", tab.title));
            } else if let Some(b) = &tab.badge {
                n.set_label(format!("{} ({b})", tab.title));
            } else {
                n.set_label(tab.title.as_str());
            }
            if self.selected == Some(i) {
                n.set_selected(true);
            }
            let r = self.tab_rect(i);
            n.set_bounds(cx.rect(r));
            cx.add_virtual_child(i as u32, n);
        }
        if self.close_all {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            n.set_label("Close All Tabs in This Split");
            n.set_bounds(cx.rect(self.close_all_rect()));
            cx.add_virtual_child(self.tabs.len() as u32, n);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;

    fn bar(
        log: Rc<RefCell<Vec<String>>>,
    ) -> (WidgetTree, crate::kit::WidgetId, oxide_render::TextSystem) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let (a, b) = (log.clone(), log);
        let id = tree.add_child(
            root,
            // Every close button shown, its room kept (these tests are
            // of the rest; the reveal has its own, D-437).
            TabBar::new()
                .always_show_close()
                .on_select(move |_, i| a.borrow_mut().push(format!("select {i}")))
                .on_close(move |_, i| b.borrow_mut().push(format!("close {i}"))),
        );
        let tabs = ["main.rs", "lib.rs", "state.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((600.0, 400.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        (tree, id, text)
    }

    /// The owner's trailing room (D-1095): tabs leave it (a click there
    /// isn't a tab's), they scroll short of it, and a tab selected is
    /// scrolled clear of the fade at the edge, or to the very end.
    #[test]
    fn tabs_leave_the_trailing_room_and_scroll_clear_of_the_fades() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            size: taffy::Size {
                width: Dimension::length(400.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = (0..8)
            .map(|i| TabItem {
                title: format!("file_number_{i}.rs"),
                ..Default::default()
            })
            .collect();
        // Selected before it's ever laid out: scrolled to when drawn.
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(7));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        };
        paint(&mut tree);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        b.set_trailing(90.0);
        let view = b.view_width();
        assert_eq!(view, b.bounds.w - 90.0);
        let edge = b.bounds.x + view;
        paint(&mut tree);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        let last = b.tab_rect(7);
        assert!(b.scroll > 0.0, "the last tab scrolled to");
        assert!(last.x + last.w <= edge, "short of the trailing room");
        assert_eq!(
            b.tab_at((edge + 10.0, last.y + 10.0)),
            None,
            "the room isn't a tab"
        );
        // A tab in the middle, selected: clear of the fade on its side.
        let _ = b.set_selected(Some(1));
        let r = b.tab_rect(1);
        assert!(r.x - b.bounds.x >= FADE - 0.5, "clear of the left fade");
        let _ = b.set_selected(Some(5));
        let r = b.tab_rect(5);
        assert!(r.x + r.w <= edge - FADE + 0.5, "clear of the right fade");
        // The first: at the very start, no fade there.
        let _ = b.set_selected(Some(0));
        assert_eq!(b.scroll, 0.0);
    }

    /// A split (D-1111): the bar narrower and the close-all button shown;
    /// the selected tab stays in view, clear of the button, and a wider bar
    /// doesn't stay scrolled past its last tab.
    #[test]
    fn the_selected_tab_stays_in_view_when_the_bar_narrows_or_shows_close_all() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = (0..5)
            .map(|i| TabItem {
                title: format!("module_with_a_long_name_{i}.md"),
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(4));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree, w: f32| {
            tree.layout((w, 400.0), 1.0, &mut text);
            tree.invalidate(Rect::new(0.0, 0.0, w, 400.0));
            tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        };
        let in_view = |b: &TabBar| {
            let r = b.tab_rect(4);
            r.x >= b.bounds.x - 0.5 && r.x + r.w <= b.bounds.x + b.view_width() + 0.5
        };
        // Wide enough for all but the last: the last, selected, scrolled to.
        paint(&mut tree, 1000.0);
        assert!(in_view(tree.get_mut_quiet::<TabBar>(id).unwrap()));
        // The window split: the bar half as wide.
        paint(&mut tree, 500.0);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert!(in_view(b), "still in view, narrower");
        // The close-all button shown: the tab moves clear of it.
        let _ = b.set_close_all(true);
        assert!(b.view_width() < b.bounds.w);
        assert!(in_view(b), "clear of the close-all button");
        // Narrower than the tab: its start shows, not its end.
        let _ = b.set_close_all(true);
        paint(&mut tree, 150.0);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        let r = b.tab_rect(4);
        assert!(r.w > b.view_width());
        assert!(
            r.x >= b.bounds.x - 0.5 && r.x <= b.bounds.x + FADE + 0.5,
            "its start at the left"
        );
        // Wide again: not scrolled past the last tab.
        let _ = b.set_close_all(false);
        paint(&mut tree, 4000.0);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.scroll, 0.0, "all the tabs fit");
    }

    /// S23's arrangements: wrapped onto rows (the bar taller), in a
    /// column (each tab a row, the bar a column's width), squeezed into
    /// the row; close buttons at the left or none; ⌥-click on a close
    /// button closes the others.
    #[test]
    fn tabs_wrap_stack_squeeze_and_move_their_close_buttons() {
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let (mut tree, id, mut text) = bar(log.clone());
        let many: Vec<TabItem> = (0..12)
            .map(|i| TabItem {
                title: format!("module_number_{i}.rs"),
                ..Default::default()
            })
            .collect();
        let relayout = |tree: &mut WidgetTree, text: &mut oxide_render::TextSystem| {
            tree.layout((600.0, 400.0), 1.0, text);
            tree.invalidate(Rect::new(0.0, 0.0, 600.0, 400.0));
            let mut scene = oxide_render::Scene::new(1.0);
            tree.paint(&mut scene, text);
            tree.layout((600.0, 400.0), 1.0, text);
            tree.invalidate(Rect::new(0.0, 0.0, 600.0, 400.0));
            tree.paint(&mut scene, text);
        };
        let others = log.clone();
        {
            let b = tree.get_mut::<TabBar>(id).unwrap();
            b.on_close_others = Some(Box::new(move |_, i| {
                others.borrow_mut().push(format!("others {i}"))
            }));
            b.set_tabs(many.clone(), Some(0));
            assert!(b.set_arrangement(TabPlacement::Top, TabOverflow::Wrap, CloseButton::Right));
            assert!(!b.set_arrangement(TabPlacement::Top, TabOverflow::Wrap, CloseButton::Right));
        }
        relayout(&mut tree, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        let rows = b.row_count();
        assert!(rows >= 3, "{rows} rows");
        let last = b.tab_rect(11);
        assert!(last.y > b.tab_rect(0).y + ROW_H, "a later row");
        assert!(
            (0..12).all(|i| b.tab_rect(i).x + b.tab_rect(i).w <= 600.0),
            "all within"
        );
        assert!(
            tree.frame(id).h >= rows as f32 * ROW_H,
            "taller: {}",
            tree.frame(id).h
        );
        // A column: one under another, the column's width.
        tree.get_mut::<TabBar>(id).unwrap().set_arrangement(
            TabPlacement::Left,
            TabOverflow::Scroll,
            CloseButton::Left,
        );
        relayout(&mut tree, &mut text);
        assert_eq!(tree.frame(id).w, COLUMN_W);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        let (r0, r1) = (b.tab_rect(0), b.tab_rect(1));
        assert_eq!(r1.y - r0.y, ROW_H);
        assert_eq!(r0.x, r1.x);
        // Close buttons at the left, on every tab: ⌥-click closes others.
        let c = b.close_rect(3);
        assert!(c.x < b.pill_rect(3).x + 20.0, "at the left");
        assert!(b.shows_close(3));
        tree.set_modifiers(winit::keyboard::ModifiersState::ALT);
        tree.mouse_down((c.x + 4.0, c.y + 4.0), MouseButton::Left, 1);
        tree.mouse_up((c.x + 4.0, c.y + 4.0), MouseButton::Left);
        tree.set_modifiers(winit::keyboard::ModifiersState::empty());
        assert_eq!(log.borrow().last().map(String::as_str), Some("others 3"));
        // Squeezed into one row; no close buttons.
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.set_tabs(many[..8].to_vec(), Some(0));
        b.set_arrangement(TabPlacement::Top, TabOverflow::Squeeze, CloseButton::Hidden);
        relayout(&mut tree, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.row_count(), 1);
        let end = b.tab_rect(7);
        assert!(end.x + end.w <= 600.0 + 1.0, "fits: {end:?}");
        assert!(!b.shows_close(0), "none");
        // Bottom: one row, scrolling as before.
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.set_arrangement(
            TabPlacement::Bottom,
            TabOverflow::Scroll,
            CloseButton::Right,
        );
        relayout(&mut tree, &mut text);
        assert_eq!(tree.frame(id).h, TAB_BAR_HEIGHT);
    }

    /// Without `always_show_close` (D-437): a tab that isn't selected has
    /// no room for its close button until it's hovered, then grows to
    /// reveal it (eased, a frame at a time) and shrinks back after; a
    /// modified tab keeps room for its dot; selecting repaints the bar,
    /// whose tabs move.
    /// Widths within a pixel: tabs' edges are rounded, not their widths
    /// (D-441).
    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() <= 1.0, "{what}: {a} vs {b}");
    }

    #[test]
    fn close_buttons_are_revealed_on_hover() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = ["main.rs", "lib.rs", "state.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                modified: *t == "state.rs",
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((600.0, 400.0), 1.0, &mut text);
        // A frame: the bar repainted, as its timer asks.
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let room = GAP + CLOSE + PAD_RIGHT - PAD;
        let w = |tree: &mut WidgetTree, i| tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(i).w;
        let natural = |tree: &mut WidgetTree, i: usize| {
            tree.get_mut_quiet::<TabBar>(id).unwrap().natural[i]
                .0
                .round()
        };
        near(
            w(&mut tree, 0),
            (natural(&mut tree, 0) + room).round(),
            "selected",
        );
        near(w(&mut tree, 1), natural(&mut tree, 1), "no room at rest");
        near(
            w(&mut tree, 2),
            (natural(&mut tree, 2) + room).round(),
            "the dot's",
        );
        // Hovered: it grows, a frame at a time, to its full room.
        let r = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1);
        tree.mouse_moved((r.x + 10.0, r.y + r.h / 2.0));
        let x2 = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(2).x;
        // Started by the first frame, and part way halfway through its
        // time (D-441), not jumped open. Asked of the animation at that
        // moment rather than timed with frames: a slow, coverage-
        // instrumented CI runner's frames are further apart than the
        // whole reveal.
        paint(&mut tree);
        {
            let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
            let Some((from, to, at)) = b.reveal_anim[1] else {
                panic!("not started: {}", b.reveal[1])
            };
            assert_eq!((from, to), (0.0, 1.0));
            let half = crate::theme::motion::duration(crate::theme::motion::TAB_REVEAL) / 2;
            b.step_reveal_at(at + half);
            assert!(b.reveal[1] > 0.0 && b.reveal[1] < 1.0, "{}", b.reveal[1]);
        }
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
        }
        near(
            w(&mut tree, 1),
            (natural(&mut tree, 1) + room).round(),
            "revealed",
        );
        let moved = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(2).x;
        assert!(moved > x2, "the tab after it moves aside");
        // Left: back to no room.
        tree.mouse_moved((590.0, 390.0));
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
        }
        near(w(&mut tree, 1), natural(&mut tree, 1), "hidden again");
        // Selecting moves tabs: the bar repaints.
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.set_selected(Some(1)), vec![b.bounds]);
    }

    /// Scrolled to the end (D-439): the last tab revealing its close
    /// button, and hiding it again, keeps the tabs' end at the bar's
    /// right edge every frame, with no space left after it.
    #[test]
    fn a_bar_scrolled_to_its_end_stays_there_as_a_tab_reveals() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let holder = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: Dimension::length(200.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        );
        let id = tree.add_child(holder, TabBar::new().on_close(|_, _| {}));
        let tabs = ["main.rs", "lib.rs", "state.rs", "parser.rs", "lexer.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        // Scrolled all the way.
        let b = tree.frame(id);
        tree.scroll((b.x + 50.0, b.y + 10.0), 1000.0, 0.0, true);
        paint(&mut tree);
        let end = |tree: &mut WidgetTree| {
            let bar = tree.get_mut_quiet::<TabBar>(id).unwrap();
            let last = bar.tab_rect(bar.tabs.len() - 1);
            (last.x + last.w + LEFT, bar.bounds.x + bar.view_width())
        };
        let (e, edge) = end(&mut tree);
        assert_eq!(e, edge, "at the end");
        // The last tab hovered: it grows, its end kept at the edge.
        let r = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(4);
        tree.mouse_moved((r.x + 5.0, r.y + r.h / 2.0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
            let (e, edge) = end(&mut tree);
            assert_eq!(e, edge, "revealing");
        }
        // Left: it shrinks back, still at the edge (no space after it).
        tree.mouse_moved((590.0, 390.0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
            let (e, edge) = end(&mut tree);
            assert_eq!(e, edge, "hiding");
        }
    }

    /// Pinned and preview tabs (D-587): a pinned tab shows its pin (in
    /// the close button's place) unselected and unhovered, and a click on
    /// it is a close for the owner; a preview's italic title changes the
    /// tab's width, so the bar lays out again.
    #[test]
    fn pinned_and_preview_tabs() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let closed: std::rc::Rc<std::cell::Cell<Option<usize>>> = Default::default();
        let c = closed.clone();
        let id = tree.add_child(root, TabBar::new().on_close(move |_, i| c.set(Some(i))));
        let tab = |title: &str, pinned: bool| TabItem {
            title: title.into(),
            pinned,
            ..Default::default()
        };
        tree.get_mut::<TabBar>(id)
            .unwrap()
            .set_tabs(vec![tab("a.rs", false), tab("b.rs", true)], Some(0));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert!(b.shows_close(1), "the pin shows at rest");
        assert_eq!(b.reveal_target(1), 1.0, "with its room");
        assert!(!b.shows_close(0) || b.selected == Some(0));
        let pin = b.close_rect(1);
        tree.mouse_down((pin.x + 2.0, pin.y + 2.0), MouseButton::Left, 1);
        tree.mouse_up((pin.x + 2.0, pin.y + 2.0), MouseButton::Left);
        assert_eq!(closed.get(), Some(1), "the owner hears of it");
        // A preview: italics, laid out again.
        paint(&mut tree);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        let r = b.set_tab(
            0,
            TabItem {
                title: "a.rs".into(),
                preview: true,
                ..Default::default()
            },
        );
        assert_eq!(r, b.bounds, "the whole bar");
        assert!(b.layout.is_empty());
    }

    /// A working tab reveals its close button on hover too (D-440): at
    /// rest it has room for its spinner only, the spinner inside it after
    /// the title; hovered it grows, the spinner staying where it is,
    /// clear of the close button.
    #[test]
    fn a_working_tab_reveals_its_close_button_too() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = vec![
            TabItem {
                title: "main.rs".into(),
                ..Default::default()
            },
            TabItem {
                title: "build.log".into(),
                working: true,
                ..Default::default()
            },
        ];
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let (rest, spinner, pill) = {
            let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
            (b.tab_rect(1).w, b.spinner_rect(1), b.pill_rect(1))
        };
        let natural = tree.get_mut_quiet::<TabBar>(id).unwrap().natural[1]
            .0
            .round();
        near(rest, natural, "no close room at rest");
        assert!(
            spinner.x + spinner.w <= pill.x + pill.w - PAD,
            "the spinner inside it"
        );
        let r = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1);
        tree.mouse_moved((r.x + 10.0, r.y + r.h / 2.0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
        }
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert!(b.tab_rect(1).w > rest, "it grew");
        assert_eq!(b.spinner_rect(1), spinner, "the spinner stays put");
        let c = b.close_rect(1);
        assert!(spinner.x + spinner.w <= c.x, "clear of the close button");
    }

    /// The mouse moving from one tab to the next (D-441): one shrinks as
    /// the other grows, in step (a symmetric curve), so the tab after
    /// both holds still every frame, and the two pass through half way.
    #[test]
    fn one_tab_shrinking_as_the_next_grows_moves_nothing_after_them() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = ["main.rs", "lib.rs", "state.rs", "parser.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let rect = |tree: &mut WidgetTree, i| tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(i);
        // Tab 1 hovered until it's open.
        let r1 = rect(&mut tree, 1);
        tree.mouse_moved((r1.x + 5.0, r1.y + r1.h / 2.0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
        }
        // To tab 2: tab 3 stays where it is throughout.
        let r2 = rect(&mut tree, 2);
        let x3 = rect(&mut tree, 3).x;
        tree.mouse_moved((r2.x + r2.w - 5.0, r2.y + r2.h / 2.0));
        let mut halfway = false;
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
            assert_eq!(rect(&mut tree, 3).x, x3, "the tab after them still");
            let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
            assert!((b.reveal[1] + b.reveal[2] - 1.0).abs() < 1e-4, "in step");
            // Strictly between: a slow machine's frames may step past the
            // middle, but never from closed to open in one.
            halfway |= b.reveal[2] > 0.0 && b.reveal[2] < 1.0;
        }
        assert!(halfway, "seen part way");
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!((b.reveal[1], b.reveal[2]), (0.0, 1.0));
    }

    /// Moving on while tabs are part way (D-442): the gap between two
    /// tabs is one of theirs, and a tab the mouse leaves mid-reveal
    /// changes in step with the next, so the tab after all of them holds
    /// still every frame, the reveals summing to one throughout.
    #[test]
    fn moving_on_mid_reveal_moves_nothing_after() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, TabBar::new().on_close(|_, _| {}));
        let tabs = ["main.rs", "lib.rs", "state.rs", "parser.rs", "lexer.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                ..Default::default()
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.layout((600.0, 400.0), 1.0, &mut text);
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let rect = |tree: &mut WidgetTree, i| tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(i);
        let hover = |tree: &mut WidgetTree| tree.get_mut_quiet::<TabBar>(id).unwrap().hover;
        // The gap between tabs 1 and 2 is theirs, not nothing.
        let (r1, r2) = (rect(&mut tree, 1), rect(&mut tree, 2));
        let gap = (r1.x + r1.w + r2.x) / 2.0;
        tree.mouse_moved((gap, r1.y + r1.h / 2.0));
        assert!(hover(&mut tree).is_some(), "over the gap");
        // Tab 1 open.
        tree.mouse_moved((r1.x + 5.0, r1.y + r1.h / 2.0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
        }
        let x4 = rect(&mut tree, 4).x;
        let sum = |tree: &mut WidgetTree| {
            let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
            b.reveal[1] + b.reveal[2] + b.reveal[3]
        };
        // To tab 2, and on to 3 part way through.
        let r2 = rect(&mut tree, 2);
        tree.mouse_moved((r2.x + r2.w / 2.0, r2.y + r2.h / 2.0));
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            paint(&mut tree);
            assert_eq!(rect(&mut tree, 4).x, x4);
        }
        let r3 = rect(&mut tree, 3);
        tree.mouse_moved((r3.x + r3.w / 2.0, r3.y + r3.h / 2.0));
        assert_eq!(hover(&mut tree), Some(3));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            paint(&mut tree);
            assert_eq!(rect(&mut tree, 4).x, x4, "the tab after them still");
            assert!((sum(&mut tree) - 1.0).abs() < 1e-4, "summing to one");
        }
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!((b.reveal[1], b.reveal[2], b.reveal[3]), (0.0, 0.0, 1.0));
    }

    #[test]
    fn clicks_select_and_close_and_selection_repaints_two_tabs() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _) = bar(log.clone());
        let r1 = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1);
        assert!(r1.w > 40.0 && r1.x > 0.0, "laid out: {r1:?}");
        // Click the middle of tab 1's title: select.
        tree.mouse_down((r1.x + 15.0, r1.y + r1.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((r1.x + 15.0, r1.y + r1.h / 2.0), MouseButton::Left);
        // Middle-click tab 2: close.
        let r2 = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(2);
        tree.mouse_down((r2.x + 15.0, r2.y + 10.0), MouseButton::Middle, 1);
        assert_eq!(*log.borrow(), ["select 1", "close 2"]);

        let rects = tree
            .get_mut_quiet::<TabBar>(id)
            .unwrap()
            .set_selected(Some(1));
        assert_eq!(rects.len(), 2, "old and new tab only");
        assert_eq!(
            tree.get_mut_quiet::<TabBar>(id).unwrap().selected(),
            Some(1)
        );
        assert!(
            tree.get_mut_quiet::<TabBar>(id)
                .unwrap()
                .set_selected(Some(1))
                .is_empty()
        );
    }

    #[test]
    fn working_tabs_widen_for_a_spinner_and_focus_repaints_the_selected_tab() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, mut text) = bar(log);
        let before = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1).w;
        let item = TabItem {
            title: "lib.rs".into(),
            working: true,
            ..Default::default()
        };
        let r = tree.get_mut::<TabBar>(id).unwrap().set_tab(1, item);
        assert!(r.w > 0.0, "repaints");
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.tab_rect(1).w, before + GAP + SPINNER);
        let s = b.spinner_rect(1);
        // As far from the title as the icon would be (D-1040).
        let (scale, title) = b.shaped[1].clone().unwrap();
        let title_end = b.pill_rect(1).x + b.pad() + b.lead(1) + title.width / scale;
        assert_eq!(s.x - title_end, GAP);
        let c = b.close_rect(1);
        assert!(s.x + s.w <= c.x, "the spinner sits before the close button");
        // Focus changes repaint only the selected tab.
        let sel = b.tab_rect(0);
        assert_eq!(b.set_focused(true), vec![sel]);
        assert!(b.set_focused(true).is_empty());
    }

    /// A tab that waits for you (D-474): the spinner's room, a still dot
    /// in the attention colour there instead of the spinner (nothing
    /// redrawn on a timer), even while it's also working.
    #[test]
    fn a_tab_needing_input_shows_a_still_dot() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, mut text) = bar(log);
        let before = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1).w;
        let item = TabItem {
            title: "lib.rs".into(),
            working: true,
            needs_input: true,
            ..Default::default()
        };
        tree.get_mut::<TabBar>(id).unwrap().set_tab(1, item);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.tab_rect(1).w, before + GAP + SPINNER);
        let s = b.spinner_rect(1);
        let attention = theme::ATTENTION.get();
        let dots: Vec<_> = scene
            .quads()
            .filter(|q| q.background == attention)
            .collect();
        assert_eq!(dots.len(), 1, "one dot");
        let d = dots[0].bounds;
        assert!(
            d.x >= s.x && d.x + d.w <= s.x + s.w,
            "where the spinner goes"
        );
        assert_eq!(tree.next_timer(), None, "nothing on a timer");
    }

    /// A bar that stays grey (the Terminal's, D-451) ignores the focus.
    #[test]
    fn a_grey_bar_ignores_the_focus() {
        let mut b = TabBar::new().inline().small().stays_grey();
        b.set_tabs(
            vec![TabItem {
                title: "Local".into(),
                ..Default::default()
            }],
            Some(0),
        );
        assert!(b.set_focused(true).is_empty(), "nothing to repaint");
        assert!(!b.focused);
    }

    /// A tab's tooltip is its file's path; a right-click asks for its
    /// menu, without selecting it (D-230).
    #[test]
    fn tabs_show_their_tooltip_and_ask_for_a_menu_on_a_right_click() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _text) = bar(log.clone());
        let menu = Rc::new(RefCell::new(Vec::new()));
        let m = menu.clone();
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.on_menu = Some(Box::new(move |_, i, pos| m.borrow_mut().push((i, pos))));
        let mut item = b.tabs[1].clone();
        item.tooltip = Some("~/p/src/lib.rs".into());
        b.set_tab(1, item);
        let r = b.tab_rect(1);
        let at = (r.x + 5.0, r.y + r.h / 2.0);
        assert_eq!(b.tooltip(at).as_deref(), Some("~/p/src/lib.rs"));
        let r0 = b.tab_rect(0);
        assert_eq!(b.tooltip((r0.x + 5.0, r0.y + 5.0)), None, "none set");
        tree.mouse_down(at, MouseButton::Right, 1);
        assert_eq!(*menu.borrow(), [(1, at)]);
        assert!(log.borrow().is_empty(), "not selected or closed");
    }

    /// Dragging a tab (D-344): nothing until it moves a few px; then the
    /// others make room where it would go, a target shows there, and the
    /// drop asks the owner to move it.
    /// A tab gives way a quarter of the way into it, from the side the
    /// pointer comes from (D-358).
    #[test]
    fn tabs_give_way_a_quarter_in() {
        let mut bar = TabBar::new();
        bar.layout = vec![(6.0, 100.0), (110.0, 100.0), (214.0, 100.0)];
        bar.bounds = Rect::new(0.0, 0.0, 400.0, 38.0);
        bar.dragging = Some(0);
        // Over its own place: slot 0 (6..106), the next tab drawn after it
        // (110..210) gives way a quarter in (135), not at its middle.
        bar.drop_slot = Some((0, 100.0));
        assert_eq!(bar.slot_at(130.0), 0);
        assert_eq!(bar.slot_at(140.0), 1);
        // Back left from slot 1, that tab now at 6..106: it returns past
        // its three quarters (81).
        bar.drop_slot = Some((1, 100.0));
        assert_eq!(bar.slot_at(85.0), 1);
        assert_eq!(bar.slot_at(78.0), 0);
    }

    /// The slot never swaps back and forth with the pointer still (D-369):
    /// tabs are measured where they're drawn (the dragged one taking no
    /// room, the slot taking its width), and a move holds only if the new
    /// slot gives itself again. Dragging a middle tab right and back, the
    /// slot only follows the pointer's way, and stays put at each point.
    #[test]
    fn the_slot_holds_still_under_a_still_pointer() {
        let mut bar = TabBar::new();
        // Four tabs, the second dragged; widths unlike, as in a real bar.
        bar.layout = vec![(6.0, 80.0), (90.0, 120.0), (214.0, 70.0), (288.0, 140.0)];
        bar.bounds = Rect::new(0.0, 0.0, 600.0, 38.0);
        bar.dragging = Some(1);
        bar.drop_slot = Some((0, 120.0));
        let mut last = 0;
        let sweep: Vec<f32> = (0..=110)
            .map(|i| i as f32 * 4.0)
            .chain((0..=110).rev().map(|i| i as f32 * 4.0))
            .collect();
        let mut rightward = true;
        for (n, &x) in sweep.iter().enumerate() {
            if n > 110 {
                rightward = false;
            }
            let slot = bar.slot_at(x);
            if rightward {
                assert!(slot >= last, "right at {x}: {last} then {slot}");
            } else {
                assert!(slot <= last, "left at {x}: {last} then {slot}");
            }
            bar.drop_slot = Some((slot, 120.0));
            // Asked again at the same point: the same.
            assert_eq!(bar.slot_at(x), slot, "still at {x}");
            last = slot;
        }
        assert_eq!(last, 0, "back to the start");
    }

    #[test]
    fn dragging_a_tab_makes_room_and_reorders_on_drop() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, mut text) = bar(log.clone());
        let moved = Rc::new(RefCell::new(Vec::new()));
        let m = moved.clone();
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.on_reorder = Some(Box::new(move |_, from, to| m.borrow_mut().push((from, to))));
        let (r0, r2) = (b.tab_rect(0), b.tab_rect(2));
        let y = r0.y + r0.h / 2.0;
        tree.mouse_down((r0.x + 10.0, y), MouseButton::Left, 1);
        assert_eq!(*log.borrow(), ["select 0"], "a press selects");
        tree.mouse_moved((r0.x + 12.0, y));
        assert_eq!(
            tree.get_mut_quiet::<TabBar>(id).unwrap().dragging(),
            None,
            "2 px: no drag"
        );
        // Past the last tab's middle: the end.
        tree.mouse_moved((r2.x + r2.w - 2.0, y));
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.dragging(), Some(0));
        assert_eq!(b.drop_slot.map(|(s, _)| s), Some(2));
        // (Where it's all going, at once: no clock in tests.)
        b.tick = None;
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        // The others closed up; the target after them, as wide as tab 0.
        assert_eq!(b.tab_rect(1).x, r0.x, "tab 1 moved into tab 0's place");
        let g = b.gap_rect().expect("a target");
        assert_eq!(g.w, r0.w);
        assert!(g.x > b.tab_rect(2).x, "after the last");
        // Far below the bar: no target; the tab would stay.
        tree.mouse_moved((r2.x, y + 200.0));
        assert_eq!(tree.get_mut_quiet::<TabBar>(id).unwrap().drop_slot, None);
        tree.mouse_moved((r2.x + r2.w - 2.0, y));
        tree.mouse_up((r2.x + r2.w - 2.0, y), MouseButton::Left);
        assert_eq!(*moved.borrow(), [(0, 2)]);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!((b.dragging(), b.drop_slot), (None, None));
        // A plain click: no drag, no move.
        tree.mouse_down((r2.x + 10.0, y), MouseButton::Left, 1);
        tree.mouse_up((r2.x + 10.0, y), MouseButton::Left);
        assert_eq!(moved.borrow().len(), 1);
    }

    #[test]
    fn the_close_all_button_shows_when_asked_and_closes_all() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, mut text) = bar(log.clone());
        let l = log.clone();
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.on_close_all = Some(Box::new(move |_| l.borrow_mut().push("close all".into())));
        let r = b.close_all_rect();
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(b.tooltip(at), None, "hidden at first");
        assert!(b.set_close_all(true).w > 0.0);
        assert_eq!(
            b.tooltip(at).as_deref(),
            Some("Close All Tabs in This Split")
        );
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        tree.mouse_down(at, MouseButton::Left, 1);
        assert_eq!(*log.borrow(), ["close all"]);
        let b = tree.get_mut::<TabBar>(id).unwrap();
        assert!(r.x + r.w <= b.bounds.x + b.bounds.w, "at the right, inside");
        assert!(b.view_width() < b.bounds.w, "tabs leave it room");
    }

    #[test]
    fn the_close_button_of_the_selected_tab_closes_it() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _) = bar(log.clone());
        let c = tree.get_mut_quiet::<TabBar>(id).unwrap().close_rect(0);
        tree.mouse_down((c.x + c.w / 2.0, c.y + c.h / 2.0), MouseButton::Left, 1);
        assert_eq!(*log.borrow(), ["close 0"]);
    }
}
