//! Split views (`NSSplitView`): two panes and a draggable divider,
//! horizontal or vertical. One pane has a size (the divider moves it) and
//! can slide shut and open again (a tool window); the other fills the rest.
//! The other can be hidden too (D-220), and the sized pane then fills the
//! split: two tool windows sharing a column, either alone or both.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::Quad;
use taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use winit::window::CursorIcon;

use crate::anim::Spring;
use crate::kit::{DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use crate::theme;

const DIVIDER: f32 = 1.0;
/// The collapse/open spring's stiffness (D-108; `motion::SPRING_SLIDE`):
/// critically damped, so it never overshoots.
const STIFFNESS: f32 = theme::motion::SPRING_SLIDE.stiffness;
/// The divider is 1 px wide, but grabbable over a wider strip.
const GRAB: f32 = 6.0;

/// Panes side by side, or stacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Left | right.
    Horizontal,
    /// Top / bottom.
    Vertical,
}

/// Which pane has the size (and collapses).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Left or top.
    Leading,
    /// Right or bottom.
    Trailing,
}

#[derive(Clone, Copy, Debug)]
pub struct SplitOptions {
    pub axis: Axis,
    pub sized: Side,
    /// The sized pane's extent along the axis, logical px.
    pub size: f32,
    /// Smallest size the divider can drag it to.
    pub min: f32,
    /// Largest, as a fraction of the window along the axis.
    pub max_fraction: f32,
    /// Between the panes: `None` a 1 px line, `Some(px)` an empty gap
    /// that shows what's behind (islands, D-108).
    pub gap: Option<f32>,
    /// The 1 px line's colour (without a gap; D-236): `theme::SHELL`, the
    /// Build window's, unless a split says otherwise (D-433).
    pub line: theme::Paint,
    /// How wide a strip grabs the divider (the line is 1 px; D-236).
    pub grab: f32,
    /// What the other pane keeps when there isn't room for both: the sized
    /// pane gives way (its size kept for when there's room again), and the
    /// divider stops there. `None`: the sized pane always has its size.
    pub keep: Option<f32>,
}

impl SplitOptions {
    pub fn new(axis: Axis, sized: Side, size: f32) -> Self {
        Self {
            axis,
            sized,
            size,
            min: 80.0,
            max_fraction: 0.8,
            gap: None,
            line: theme::SHELL.into(),
            grab: GRAB,
            keep: None,
        }
    }
}

fn along(axis: Axis, main: Dimension, cross: Dimension) -> taffy::Size<Dimension> {
    match axis {
        Axis::Horizontal => taffy::Size {
            width: main,
            height: cross,
        },
        Axis::Vertical => taffy::Size {
            width: cross,
            height: main,
        },
    }
}

/// The pane with a size, shared with the divider and the container.
struct SizedPane {
    axis: Axis,
    size: Rc<Cell<f32>>,
    /// The other pane is hidden: this one fills the split.
    fill: Rc<Cell<bool>>,
    /// Gives way when there isn't room (`SplitOptions::keep`).
    yields: bool,
}

impl Widget for SizedPane {
    fn style(&self) -> Style {
        if self.fill.get() {
            return Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                size: along(self.axis, Dimension::auto(), Dimension::percent(1.0)),
                overflow: taffy::Point {
                    x: taffy::Overflow::Hidden,
                    y: taffy::Overflow::Hidden,
                },
                ..Default::default()
            };
        }
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: if self.yields { 1.0 } else { 0.0 },
            size: along(
                self.axis,
                Dimension::length(self.size.get()),
                Dimension::percent(1.0),
            ),
            overflow: taffy::Point {
                x: taffy::Overflow::Hidden,
                y: taffy::Overflow::Hidden,
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    /// While sliding, its content is laid out at the open size and the
    /// pane reveals or clips it.
    fn clips_to_bounds(&self) -> bool {
        true
    }

    crate::impl_as_any!();
}

/// Holds the sized pane's content: at the pane's live size, or at its open
/// size while it slides in or out (D-140), so the content never re-lays
/// out (a terminal never resizes) mid-animation: the pane's moving edge
/// reveals or clips it, the content staying aligned to the pane's start
/// (a bottom pane's top).
struct PaneContent {
    axis: Axis,
    size: Rc<Cell<f32>>,
    /// The open size while sliding, else 0.
    sliding: Rc<Cell<f32>>,
    fill: Rc<Cell<bool>>,
    /// Follows its pane, which may be smaller than its size
    /// (`SplitOptions::keep`).
    yields: bool,
}

impl Widget for PaneContent {
    fn style(&self) -> Style {
        let main = if self.fill.get() || (self.yields && self.sliding.get() == 0.0) {
            Dimension::percent(1.0)
        } else {
            Dimension::length(self.size.get().max(self.sliding.get()))
        };
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: along(self.axis, main, Dimension::percent(1.0)),
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    crate::impl_as_any!();
}

/// The pane that takes the remaining space.
struct FlexPane {
    axis: Axis,
    /// Hidden (the sized pane fills the split).
    fill: Rc<Cell<bool>>,
    /// The least it has (`SplitOptions::keep`).
    keep: Option<f32>,
}

impl Widget for FlexPane {
    fn style(&self) -> Style {
        Style {
            display: if self.fill.get() {
                taffy::Display::None
            } else {
                taffy::Display::Flex
            },
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            // With `keep`, its content's length mustn't squeeze the other.
            flex_basis: match self.keep {
                Some(_) => Dimension::length(0.0),
                None => Dimension::auto(),
            },
            min_size: {
                let zero = LengthPercentageAuto::length(0.0);
                let keep = LengthPercentageAuto::length(self.keep.unwrap_or(0.0));
                match self.axis {
                    Axis::Horizontal => taffy::Size {
                        width: keep,
                        height: zero,
                    },
                    Axis::Vertical => taffy::Size {
                        width: zero,
                        height: keep,
                    },
                }
            },
            size: along(self.axis, Dimension::auto(), Dimension::percent(1.0)),
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    crate::impl_as_any!();
}

struct Divider {
    axis: Axis,
    sized: Side,
    size: Rc<Cell<f32>>,
    min: f32,
    max_fraction: f32,
    drag_from: Option<(f32, f32)>,
    gap: Option<f32>,
    line: theme::Paint,
    grab: f32,
    /// What the other pane keeps (`SplitOptions::keep`).
    keep: Option<f32>,
    /// Its thickness now: the gap (or line), shrinking to 0 over the last
    /// stretch of a collapse (the container sets it).
    thick: Rc<Cell<f32>>,
}

impl Divider {
    fn coord(&self, pos: (f32, f32)) -> f32 {
        match self.axis {
            Axis::Horizontal => pos.0,
            Axis::Vertical => pos.1,
        }
    }

    /// The most the sized pane can have, the other keeping its least.
    fn room(&self, cx: &EventCx) -> Option<f32> {
        let split = cx.frame_of(cx.tree.parent(cx.id)?);
        let len = match self.axis {
            Axis::Horizontal => split.w,
            Axis::Vertical => split.h,
        };
        Some((len - self.thick.get() - self.keep?).max(0.0))
    }
}

impl Widget for Divider {
    /// Along the axis it moves on.
    fn mouse_cursor(&self, _frame: oxide_render::Rect, _pos: (f32, f32)) -> Option<CursorIcon> {
        Some(match self.axis {
            Axis::Horizontal => CursorIcon::ColResize,
            Axis::Vertical => CursorIcon::RowResize,
        })
    }

    fn style(&self) -> Style {
        // Hidden along with a fully collapsed pane.
        let thick = self.thick.get();
        Style {
            flex_shrink: 0.0,
            size: along(self.axis, Dimension::length(thick), Dimension::percent(1.0)),
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if self.gap.is_none() {
            cx.scene.quad(Quad::fill(cx.bounds(), self.line.get()));
        }
    }

    fn hit_slop(&self) -> f32 {
        // Grabbable over a wider strip than the 1 px line.
        self.grab / 2.0
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } | Event::MouseExited => true,
            Event::MouseDown { pos, .. } => {
                // From where it is, which may be less than its size.
                let size = self.size.get();
                let size = self.room(cx).map_or(size, |r| size.min(r));
                self.drag_from = Some((self.coord(*pos), size));
                true
            }
            Event::MouseDragged { pos } => {
                if let Some((p0, s0)) = self.drag_from {
                    let extent = cx.window().map_or(4000.0, |w| {
                        let s = w.inner_size();
                        let px = match self.axis {
                            Axis::Horizontal => s.width,
                            Axis::Vertical => s.height,
                        };
                        // In UI units, as `pos` is (D-591).
                        px as f32 / crate::zoom::ui_scale(w)
                    });
                    let max = (extent * self.max_fraction).max(self.min);
                    let max = self.room(cx).map_or(max, |r| max.min(r));
                    let delta = self.coord(*pos) - p0;
                    // Dragging towards a trailing pane shrinks it.
                    let delta = if self.sized == Side::Leading {
                        delta
                    } else {
                        -delta
                    };
                    let s = (s0 + delta).clamp(self.min.min(max), max);
                    let s = (s * cx.scale()).round() / cx.scale();
                    if s != self.size.get() {
                        self.size.set(s);
                        cx.set_needs_layout();
                    }
                }
                true
            }
            Event::MouseUp { .. } => {
                self.drag_from = None;
                true
            }
            _ => false,
        }
    }

    crate::impl_as_any!();
}

/// The container. It fills its parent and animates the sized pane in and
/// out.
struct SplitContainer {
    axis: Axis,
    size: Rc<Cell<f32>>,
    /// The divider's thickness now, and when open (gap or line).
    thick: Rc<Cell<f32>>,
    full: f32,
    /// The size to restore when shown again.
    open_size: f32,
    /// The open size while sliding (the content's size then), else 0.
    sliding: Rc<Cell<f32>>,
    /// Collapsing or opening: a spring over the pane *and* its divider
    /// together (D-108, D-110), so the gap closes with the pane rather
    /// than vanishing at the end; a reversal mid-way keeps its speed.
    slide: Option<Spring>,
    /// The other pane is hidden and the sized pane fills the split (D-220).
    fill: Rc<Cell<bool>>,
    /// The slide ends filling the split (the other pane closing).
    to_fill: bool,
    /// While the other pane slides out or in (D-220): the split's length.
    /// The spring then runs over the sized pane plus a whole divider, so
    /// the divider closes as the other pane reaches nothing, and opens as
    /// it starts back, instead of jumping at the end (D-263). 0 otherwise.
    fill_len: f32,
}

impl SplitContainer {
    /// Pane plus divider, as the spring sees it.
    fn extent(&self) -> f32 {
        self.size.get() + self.thick.get()
    }

    /// Split an extent between the divider (last to go when closing,
    /// first to come when opening) and the pane. While the other pane
    /// slides (`fill_len`), the pane is the extent less a divider, and the
    /// divider is what's left of the split, at most its width.
    fn set_extent(&self, e: f32) {
        if self.fill_len > 0.0 {
            let size = (e - self.full).clamp(0.0, self.fill_len);
            self.size.set(size);
            self.thick.set((self.fill_len - size).clamp(0.0, self.full));
            return;
        }
        self.thick.set(e.min(self.full));
        self.size.set((e - self.full).max(0.0));
    }
}

impl SplitContainer {
    fn target_visible(&self) -> bool {
        self.slide
            .map_or(self.size.get() > 0.0, |sp| sp.target > 0.0)
    }
}

impl Widget for SplitContainer {
    fn style(&self) -> Style {
        Style {
            flex_direction: match self.axis {
                Axis::Horizontal => FlexDirection::Row,
                Axis::Vertical => FlexDirection::Column,
            },
            flex_grow: 1.0,
            min_size: taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let Some(sp) = &mut self.slide else {
            return false;
        };
        let moving = sp.step(dt);
        // Whole device pixels, so the other pane's content stays sharp;
        // never below zero.
        let s = cx.scale();
        let v = ((sp.value.max(0.0)) * s).round() / s;
        let target = (sp.target * s).round() / s;
        // Done once it's at the target to the device pixel (the rest of
        // the spring's tail would change nothing on screen).
        let done = !moving || (v == target && sp.velocity.abs() < 60.0);
        if done {
            self.slide = None;
            // Settled: the content follows the pane's size again.
            self.sliding.set(0.0);
            cx.set_needs_layout();
        }
        let v = if done { target } else { v };
        if v != self.extent() {
            self.set_extent(v);
            cx.set_needs_layout();
        }
        if done {
            self.fill_len = 0.0;
        }
        if done && self.to_fill {
            // Filling now: the size is the one to go back to.
            self.to_fill = false;
            self.fill.set(true);
            self.thick.set(0.0);
            self.size.set(self.open_size);
            cx.set_needs_layout();
        }
        !done
    }

    crate::impl_as_any!();
}

/// Build a split under `parent`: `leading` (left/top) and `trailing`
/// (right/bottom), with the side named in `options.sized` at
/// `options.size`. Returns the container id.
/// Change the gap of a split made with one (`container` is what `split`
/// returned), e.g. when the islands' spacing changes with the density
/// (D-188). An open divider takes it now; a closed one when it opens.
pub fn set_split_gap(tree: &mut WidgetTree, container: WidgetId, gap: f32) {
    if let Some(c) = tree.get_mut::<SplitContainer>(container) {
        if c.thick.get() == c.full {
            c.thick.set(gap);
        }
        c.full = gap;
    }
    tree.set_needs_layout();
}

pub fn split(
    tree: &mut WidgetTree,
    parent: WidgetId,
    leading: WidgetId,
    trailing: WidgetId,
    options: SplitOptions,
) -> WidgetId {
    let shared = Rc::new(Cell::new(options.size));
    let full = options.gap.unwrap_or(DIVIDER);
    let thick = Rc::new(Cell::new(if options.size > 0.0 { full } else { 0.0 }));
    let sliding: Rc<Cell<f32>> = Rc::default();
    let fill: Rc<Cell<bool>> = Rc::default();
    let container = tree.add_child(
        parent,
        SplitContainer {
            axis: options.axis,
            size: shared.clone(),
            thick: thick.clone(),
            full,
            open_size: options.size,
            sliding: sliding.clone(),
            slide: None,
            fill: fill.clone(),
            to_fill: false,
            fill_len: 0.0,
        },
    );
    // The sized pane, and its content holder (what children go into).
    let sized_pane = |t: &mut WidgetTree| {
        let pane = t.add_child(
            container,
            SizedPane {
                axis: options.axis,
                size: shared.clone(),
                fill: fill.clone(),
                yields: options.keep.is_some(),
            },
        );
        t.add_child(
            pane,
            PaneContent {
                axis: options.axis,
                size: shared.clone(),
                sliding: sliding.clone(),
                fill: fill.clone(),
                yields: options.keep.is_some(),
            },
        )
    };
    let flex_pane = |t: &mut WidgetTree| {
        t.add_child(
            container,
            FlexPane {
                axis: options.axis,
                fill: fill.clone(),
                keep: options.keep,
            },
        )
    };
    let divider = Divider {
        axis: options.axis,
        sized: options.sized,
        size: shared.clone(),
        min: options.min,
        max_fraction: options.max_fraction,
        drag_from: None,
        gap: options.gap,
        line: options.line,
        grab: options.grab,
        keep: options.keep,
        thick,
    };
    let first = match options.sized {
        Side::Leading => sized_pane(tree),
        Side::Trailing => flex_pane(tree),
    };
    tree.append(first, leading);
    tree.add_child(container, divider);
    let second = match options.sized {
        Side::Leading => flex_pane(tree),
        Side::Trailing => sized_pane(tree),
    };
    tree.append(second, trailing);
    container
}

/// A horizontal split whose leading (left) pane is `width` wide.
pub fn split_view(
    tree: &mut WidgetTree,
    parent: WidgetId,
    leading: WidgetId,
    trailing: WidgetId,
    width: f32,
    min: f32,
) -> WidgetId {
    split(
        tree,
        parent,
        leading,
        trailing,
        SplitOptions {
            min,
            ..SplitOptions::new(Axis::Horizontal, Side::Leading, width)
        },
    )
}

/// Show or hide a split's sized pane (a tool window). Animated unless
/// `animated` is false; reversing mid-slide starts from where it is.
pub fn set_pane_visible(tree: &mut WidgetTree, split: WidgetId, visible: bool, animated: bool) {
    let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) else {
        return;
    };
    // The other pane comes back (the workbench hides the whole split
    // rather than a pane that fills it).
    c.to_fill = false;
    if c.fill_len > 0.0 {
        // Its slide's extent, in the pane's own terms.
        let e = c.size.get() + c.thick.get();
        c.fill_len = 0.0;
        if let Some(sp) = &mut c.slide {
            sp.value = e;
        }
    }
    if c.fill.replace(false) {
        c.thick.set(if c.size.get() > 0.0 { c.full } else { 0.0 });
    }
    let now = c.size.get();
    if now > 0.0 && c.slide.is_none() {
        c.open_size = now;
    }
    let to = if visible { c.open_size + c.full } else { 0.0 };
    if animated {
        // The content keeps the open size while sliding (D-140).
        c.sliding.set(c.open_size);
        // Retarget a spring already moving (keeping its speed), or start
        // one from where the pane and its divider are.
        let mut sp = c
            .slide
            .unwrap_or_else(|| Spring::new(c.extent(), STIFFNESS));
        sp.target = to;
        c.slide = Some(sp);
        tree.start_animation(split);
    } else {
        c.slide = None;
        c.sliding.set(0.0);
        c.set_extent(to);
        tree.set_needs_layout();
    }
}

/// The sized pane's size when open (logical px), shown or not: what to
/// save and restore.
pub fn pane_size(tree: &mut WidgetTree, split: WidgetId) -> Option<f32> {
    let c = tree.get_mut_quiet::<SplitContainer>(split)?;
    let now = c.size.get();
    Some(if now > 0.0 && c.slide.is_none() {
        now
    } else {
        c.open_size
    })
}

/// Set the sized pane's size when open (a restored layout). A shown pane
/// takes it at once.
pub fn set_pane_size(tree: &mut WidgetTree, split: WidgetId, size: f32) {
    let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) else {
        return;
    };
    c.open_size = size;
    if c.size.get() > 0.0 && c.slide.is_none() {
        c.size.set(size);
    }
    tree.set_needs_layout();
}

/// Move a shown sized pane to `size` with the slide's spring (another tool
/// window taking the area at its own size, D-1142); its content follows
/// each frame. A hidden pane, one filling the split or one sliding out or
/// filling takes the size as `set_pane_size` does (when it opens), and so
/// does any pane when `animated` is false.
pub fn animate_pane_size(tree: &mut WidgetTree, split: WidgetId, size: f32, animated: bool) {
    let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) else {
        return;
    };
    let shown = c.target_visible() && !c.fill.get() && !c.to_fill && c.fill_len == 0.0;
    c.open_size = size;
    if !shown {
        // Hidden or sliding out: it opens at the size.
        return;
    }
    if !animated {
        c.slide = None;
        c.sliding.set(0.0);
        c.set_extent(size + c.full);
        tree.set_needs_layout();
        return;
    }
    // Opening still: keep the content at the open size it's sliding to.
    if c.sliding.get() > 0.0 {
        c.sliding.set(size);
    }
    let mut sp = c
        .slide
        .unwrap_or_else(|| Spring::new(c.extent(), STIFFNESS));
    sp.target = size + c.full;
    c.slide = Some(sp);
    tree.start_animation(split);
}

/// Whether the sized pane is shown (or sliding in).
pub fn is_pane_visible(tree: &mut WidgetTree, split: WidgetId) -> bool {
    tree.get_mut_quiet::<SplitContainer>(split)
        .is_some_and(|c| c.target_visible())
}

/// Show or hide a split's other pane, the one that takes the rest (D-220):
/// hidden, the sized pane fills the split. Animated unless `animated` is
/// false: the sized pane grows to fill, or shrinks back to its size, as
/// the other closes or opens. Hide it only while the sized pane shows.
pub fn set_flex_visible(tree: &mut WidgetTree, split: WidgetId, visible: bool, animated: bool) {
    let frame = tree.frame(split);
    let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) else {
        return;
    };
    let len = match c.axis {
        Axis::Horizontal => frame.w,
        Axis::Vertical => frame.h,
    };
    if visible == !(c.fill.get() || c.to_fill) {
        return;
    }
    let animated = animated && len > c.full && c.size.get() > 0.0;
    if !visible {
        let now = c.size.get();
        if c.slide.is_none() {
            c.open_size = now;
        }
        if animated {
            c.to_fill = true;
            c.sliding.set(len.max(c.open_size));
            let mut sp = c
                .slide
                .unwrap_or_else(|| Spring::new(now + c.full, STIFFNESS));
            // Over the pane plus a whole divider: it ends at the split's
            // length with the divider gone.
            c.fill_len = len;
            sp.target = len + c.full;
            c.slide = Some(sp);
            tree.start_animation(split);
        } else {
            c.slide = None;
            c.sliding.set(0.0);
            c.fill.set(true);
            c.thick.set(0.0);
            c.size.set(c.open_size.max(now));
            tree.set_needs_layout();
        }
        return;
    }
    if c.to_fill {
        // Still growing: turn back to the size.
        c.to_fill = false;
        if let Some(sp) = &mut c.slide {
            sp.target = c.open_size + c.full;
        }
        return;
    }
    c.fill.set(false);
    if animated {
        // From the whole split (no divider yet), back to the size.
        c.fill_len = len;
        c.set_extent(len + c.full);
        c.sliding.set(len);
        let mut sp = Spring::new(len + c.full, STIFFNESS);
        sp.target = c.open_size + c.full;
        c.slide = Some(sp);
        tree.start_animation(split);
    } else {
        c.thick.set(if c.size.get() > 0.0 { c.full } else { 0.0 });
    }
    tree.set_needs_layout();
}

/// Whether the other pane (the one taking the rest) shows, or will.
pub fn is_flex_visible(tree: &mut WidgetTree, split: WidgetId) -> bool {
    tree.get_mut_quiet::<SplitContainer>(split)
        .is_some_and(|c| !c.fill.get() && !c.to_fill)
}

/// Whether a split's pane is sliding (in, out, or to fill).
pub fn is_sliding(tree: &mut WidgetTree, split: WidgetId) -> bool {
    tree.get_mut_quiet::<SplitContainer>(split)
        .is_some_and(|c| c.slide.is_some())
}

/// Whether `widget` is in a split's sized pane (else in the other, or not
/// in the split at all).
pub fn in_sized_pane(tree: &mut WidgetTree, split: WidgetId, widget: WidgetId) -> bool {
    tree.children(split).to_vec().into_iter().any(|pane| {
        tree.get_mut_quiet::<SizedPane>(pane).is_some() && tree.is_descendant_or_self(widget, pane)
    })
}

/// Turn a split (S25: a preview beside or below its editor): side by side
/// becomes one above the other, or back.
pub fn set_split_axis(tree: &mut WidgetTree, split: WidgetId, axis: Axis) {
    if tree
        .get_mut_quiet::<SplitContainer>(split)
        .is_none_or(|c| c.axis == axis)
    {
        return;
    }
    if let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) {
        c.axis = axis;
    }
    for child in tree.children(split).to_vec() {
        if let Some(p) = tree.get_mut_quiet::<SizedPane>(child) {
            p.axis = axis;
            for inner in tree.children(child).to_vec() {
                if let Some(c) = tree.get_mut_quiet::<PaneContent>(inner) {
                    c.axis = axis;
                }
            }
        } else if let Some(p) = tree.get_mut_quiet::<FlexPane>(child) {
            p.axis = axis;
        } else if let Some(d) = tree.get_mut_quiet::<Divider>(child) {
            d.axis = axis;
        }
    }
    tree.set_needs_layout();
    tree.invalidate_all();
}

/// A split's axis (a saved layout, S23).
pub fn split_axis(tree: &mut WidgetTree, split: WidgetId) -> Option<Axis> {
    Some(tree.get_mut_quiet::<SplitContainer>(split)?.axis)
}

/// Whether a split's sized pane is its trailing one (S23).
pub fn sized_trailing(tree: &mut WidgetTree, split: WidgetId) -> Option<bool> {
    tree.get_mut_quiet::<SplitContainer>(split)?;
    let panes = tree.children(split).to_vec();
    Some(
        panes
            .get(2)
            .is_some_and(|p| tree.get_mut_quiet::<SizedPane>(*p).is_some()),
    )
}

/// What a split's panes hold (what was put in them): leading, trailing.
pub fn split_contents(tree: &mut WidgetTree, split: WidgetId) -> Option<(WidgetId, WidgetId)> {
    tree.get_mut_quiet::<SplitContainer>(split)?;
    let panes = tree.children(split).to_vec();
    let (first, second) = (*panes.first()?, *panes.get(2)?);
    // The sized pane holds a content holder; the other holds it directly.
    let mut content = |pane: WidgetId| {
        let holder = if tree.get_mut_quiet::<SizedPane>(pane).is_some() {
            *tree.children(pane).first()?
        } else {
            pane
        };
        tree.children(holder).first().copied()
    };
    Some((content(first)?, content(second)?))
}

/// [`set_pane_visible`] for `split_view`'s leading pane.
pub fn set_leading_visible(tree: &mut WidgetTree, split: WidgetId, visible: bool, animated: bool) {
    set_pane_visible(tree, split, visible, animated);
}

/// [`is_pane_visible`] for `split_view`'s leading pane.
pub fn is_leading_visible(tree: &mut WidgetTree, split: WidgetId) -> bool {
    is_pane_visible(tree, split)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::widgets::Panel;

    fn fill() -> Panel {
        Panel::new(Style {
            flex_grow: 1.0,
            ..Default::default()
        })
    }

    /// With a gap (islands), the gap closes with the pane: no jump of the
    /// gap's width when the pane reaches zero (D-110), either way.
    #[test]
    fn a_gap_closes_and_opens_with_its_pane() {
        let mut tree = WidgetTree::new();
        let root = tree.add(fill());
        tree.set_root(root);
        let a = tree.add(fill());
        let b = tree.add(fill());
        let split = split(
            &mut tree,
            root,
            a,
            b,
            SplitOptions {
                gap: Some(6.0),
                ..SplitOptions::new(Axis::Horizontal, Side::Leading, 200.0)
            },
        );
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree| t.layout((800.0, 600.0), 2.0, &mut text);
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 206.0, "pane plus gap");
        for (visible, end) in [(false, 0.0), (true, 206.0)] {
            set_leading_visible(&mut tree, split, visible, true);
            let mut xs = vec![tree.frame(b).x];
            while tree.update(1.0 / 120.0) {
                layout(&mut tree);
                xs.push(tree.frame(b).x);
            }
            layout(&mut tree);
            xs.push(tree.frame(b).x);
            assert_eq!(*xs.last().unwrap(), end);
            let steps: Vec<f32> = xs.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
            // One smooth spring: moves grow to a peak, then only shrink
            // (a pixel of layout rounding aside). The gap vanishing at the
            // end was a 7 px step after 2 px ones.
            let peak = steps
                .iter()
                .enumerate()
                .fold((0, 0.0f32), |m, (i, &v)| if v > m.1 { (i, v) } else { m })
                .0;
            assert!(
                steps[peak..].windows(2).all(|w| w[1] <= w[0] + 1.0),
                "{visible}: {steps:?}"
            );
        }
    }

    /// A bottom pane's content keeps its open size while sliding, aligned
    /// to the pane's top (D-140): it never re-lays out mid-animation.
    #[test]
    fn sliding_content_keeps_its_open_size_and_stays_top_aligned() {
        let mut tree = WidgetTree::new();
        let root = tree.add(fill());
        tree.set_root(root);
        let top = tree.add(fill());
        let bottom = tree.add(fill());
        let split = split(
            &mut tree,
            root,
            top,
            bottom,
            SplitOptions::new(Axis::Vertical, Side::Trailing, 200.0),
        );
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree| t.layout((800.0, 600.0), 2.0, &mut text);
        layout(&mut tree);
        assert_eq!(tree.frame(bottom).h, 200.0);
        for visible in [false, true] {
            set_pane_visible(&mut tree, split, visible, true);
            let mut frames = 0;
            while tree.update(1.0 / 120.0) {
                layout(&mut tree);
                let pane = tree.frame(tree.parent(tree.parent(bottom).unwrap()).unwrap());
                let content = tree.frame(bottom);
                assert_eq!(content.h, 200.0, "the open height throughout");
                assert_eq!(content.y, pane.y, "aligned to the pane's top");
                frames += 1;
            }
            assert!(frames > 5, "it animated");
            layout(&mut tree);
        }
        assert_eq!(tree.frame(bottom).h, 200.0, "open again, at its size");
        // Dragging the divider (no slide) still resizes the content.
        set_pane_size(&mut tree, split, 150.0);
        layout(&mut tree);
        assert_eq!(tree.frame(bottom).h, 150.0);
    }

    /// Another tool window taking an area at its own size (D-1142): a
    /// shown pane glides there, its content following; a hidden one opens
    /// at it.
    #[test]
    fn a_shown_pane_glides_to_a_new_size_and_a_hidden_one_opens_at_it() {
        let mut tree = WidgetTree::new();
        let root = tree.add(fill());
        tree.set_root(root);
        let a = tree.add(fill());
        let b = tree.add(fill());
        let split = split_view(&mut tree, root, a, b, 200.0, 100.0);
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree| t.layout((800.0, 600.0), 2.0, &mut text);
        layout(&mut tree);
        animate_pane_size(&mut tree, split, 320.0, true);
        assert_eq!(
            pane_size(&mut tree, split),
            Some(320.0),
            "the target at once"
        );
        let mut ws = Vec::new();
        while tree.update(1.0 / 120.0) {
            layout(&mut tree);
            ws.push(tree.frame(a).w);
        }
        layout(&mut tree);
        assert!(ws.len() > 5, "it animated: {ws:?}");
        assert!(ws.windows(2).all(|w| w[1] >= w[0]), "no overshoot: {ws:?}");
        assert!(
            ws.iter().all(|w| (w * 2.0).fract() == 0.0),
            "whole device px"
        );
        assert_eq!(tree.frame(a).w, 320.0, "the content follows");
        assert!(is_pane_visible(&mut tree, split));
        // Hidden: no animation; it opens at the new size.
        set_pane_visible(&mut tree, split, false, false);
        animate_pane_size(&mut tree, split, 150.0, true);
        assert!(!tree.update(1.0 / 120.0), "nothing moves");
        set_pane_visible(&mut tree, split, true, false);
        layout(&mut tree);
        assert_eq!(tree.frame(a).w, 150.0);
        // Not animated: at once.
        animate_pane_size(&mut tree, split, 250.0, false);
        layout(&mut tree);
        assert_eq!(tree.frame(a).w, 250.0);
    }

    #[test]
    fn the_leading_pane_slides_shut_and_back_to_its_width() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let a = tree.add(Panel::new(Style::default()));
        let b = tree.add(fill());
        let split = split_view(&mut tree, root, a, b, 200.0, 100.0);
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree| t.layout((800.0, 600.0), 2.0, &mut text);
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 201.0);

        set_leading_visible(&mut tree, split, false, true);
        assert!(
            !is_leading_visible(&mut tree, split),
            "reports the target at once"
        );
        let mut xs = Vec::new();
        while tree.update(1.0 / 120.0) {
            layout(&mut tree);
            xs.push(tree.frame(b).x);
        }
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 0.0, "fully shut, divider hidden too");
        assert!(
            (25..=40).contains(&xs.len()),
            "about 0.3 s at 120 Hz: {}",
            xs.len()
        );
        assert!(
            xs.windows(2).all(|w| w[1] <= w[0]),
            "monotonic: no overshoot"
        );
        assert!(
            xs.iter().all(|x| (x * 2.0).fract() == 0.0),
            "whole device px: {xs:?}"
        );
        // A spring from rest: it gathers speed, then settles.
        let steps: Vec<f32> = std::iter::once(201.0)
            .chain(xs.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| w[0] - w[1])
            .collect();
        let peak = steps.iter().cloned().fold(0.0, f32::max);
        assert!(steps[0] < peak && steps[steps.len() - 1] < peak);

        // Reversed mid-way, it turns around smoothly: no jump in position.
        set_leading_visible(&mut tree, split, true, true);
        for _ in 0..6 {
            tree.update(1.0 / 120.0);
        }
        layout(&mut tree);
        let mid = tree.frame(b).x;
        set_leading_visible(&mut tree, split, false, true);
        tree.update(1.0 / 120.0);
        layout(&mut tree);
        assert!(
            (tree.frame(b).x - mid).abs() < 20.0,
            "continues from where it was"
        );
        while tree.update(1.0 / 120.0) {}
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 0.0);

        set_leading_visible(&mut tree, split, true, false);
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 201.0, "restores the width it had");
    }

    /// Two tool windows sharing a column (D-220): the top one closes and
    /// the bottom one grows to fill, smoothly; it opens again and the
    /// bottom one goes back to its size.
    #[test]
    fn the_other_pane_hides_and_the_sized_one_fills() {
        let mut tree = WidgetTree::new();
        let root = tree.add(fill());
        tree.set_root(root);
        let top = tree.add(fill());
        let bottom = tree.add(fill());
        let split = split(
            &mut tree,
            root,
            top,
            bottom,
            SplitOptions {
                gap: Some(6.0),
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, 200.0)
            },
        );
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree| t.layout((800.0, 600.0), 2.0, &mut text);
        layout(&mut tree);
        assert_eq!(tree.frame(bottom).y, 400.0);
        set_flex_visible(&mut tree, split, false, true);
        assert!(!is_flex_visible(&mut tree, split), "the target at once");
        let mut ys = vec![tree.frame(bottom).y];
        // The gap opens and closes with the top pane (D-263): it's 6 px,
        // or all the room above the bottom pane while there's less.
        let gap_follows = |t: &WidgetTree| {
            let pane = t.frame(t.parent(t.parent(bottom).unwrap()).unwrap());
            let above = t.frame(t.parent(top).unwrap());
            let gap = pane.y - (above.y + above.h);
            assert!(
                (gap - pane.y.min(6.0)).abs() < 0.01,
                "a gap of {gap} with {} above",
                pane.y
            );
        };
        while tree.update(1.0 / 120.0) {
            layout(&mut tree);
            let pane = tree.frame(tree.parent(tree.parent(bottom).unwrap()).unwrap());
            ys.push(pane.y);
            gap_follows(&tree);
        }
        layout(&mut tree);
        assert!(ys.len() > 5, "it animated");
        assert!(ys.windows(2).all(|w| w[1] <= w[0]), "upwards: {ys:?}");
        // The gap closes as the top pane does: no jump of its 6 px at the
        // end (D-263).
        let end = tree
            .frame(tree.parent(tree.parent(bottom).unwrap()).unwrap())
            .y;
        ys.push(end);
        let last = ys.windows(2).rfind(|w| w[0] != w[1]).unwrap();
        assert!(last[0] - last[1] < 3.0, "the last step {last:?} of {ys:?}");
        assert_eq!(tree.frame(bottom).y, 0.0);
        assert_eq!(tree.frame(bottom).h, 600.0, "fills it");
        assert!(is_pane_visible(&mut tree, split));
        assert_eq!(pane_size(&mut tree, split), Some(200.0), "its size kept");
        set_flex_visible(&mut tree, split, true, true);
        let mut frames = 0;
        while tree.update(1.0 / 120.0) {
            layout(&mut tree);
            frames += 1;
            gap_follows(&tree);
        }
        layout(&mut tree);
        assert!(frames > 5, "it animated back");
        assert_eq!(tree.frame(bottom).y, 400.0);
        assert_eq!(tree.frame(bottom).h, 200.0);
        assert_eq!(
            tree.frame(top).h,
            394.0,
            "the top one back, the gap between"
        );
        // Without animation.
        set_flex_visible(&mut tree, split, false, false);
        layout(&mut tree);
        assert_eq!(tree.frame(bottom).h, 600.0);
        set_flex_visible(&mut tree, split, true, false);
        layout(&mut tree);
        assert_eq!(tree.frame(bottom).h, 200.0);
        assert_eq!(tree.frame(top).h, 394.0);
    }

    /// With `keep`, a pane larger than the room gives way, the other
    /// keeping its least however long its content; the divider is dragged
    /// from where it is and stops there, and the size is back with the room.
    #[test]
    fn a_pane_gives_way_to_what_the_other_keeps() {
        let mut tree = WidgetTree::new();
        let root = tree.add(fill());
        tree.set_root(root);
        let top = tree.add(Panel::new(Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(2000.0),
            },
            ..Default::default()
        }));
        let bottom = tree.add(fill());
        let split = split(
            &mut tree,
            root,
            top,
            bottom,
            SplitOptions {
                keep: Some(60.0),
                min: 100.0,
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, 300.0)
            },
        );
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |t: &mut WidgetTree, h: f32| t.layout((400.0, h), 2.0, &mut text);
        layout(&mut tree, 600.0);
        assert_eq!(tree.frame(bottom).h, 300.0, "room for both");
        layout(&mut tree, 261.0);
        assert_eq!(tree.frame(bottom).h, 200.0, "60 and the divider kept");
        assert_eq!(tree.frame(bottom).y, 61.0);
        assert_eq!(pane_size(&mut tree, split), Some(300.0), "its size kept");
        layout(&mut tree, 600.0);
        assert_eq!(tree.frame(bottom).h, 300.0);
        layout(&mut tree, 261.0);
        let left = winit::event::MouseButton::Left;
        tree.mouse_down((200.0, 60.5), left, 1);
        tree.mouse_moved((200.0, 80.5));
        layout(&mut tree, 261.0);
        assert_eq!(tree.frame(bottom).h, 180.0, "from where it was");
        tree.mouse_moved((200.0, 5.0));
        tree.mouse_up((200.0, 5.0), left);
        layout(&mut tree, 261.0);
        assert_eq!(tree.frame(bottom).h, 200.0, "stops at what's kept");
        assert_eq!(pane_size(&mut tree, split), Some(200.0));
    }

    #[test]
    fn a_vertical_split_sizes_and_collapses_its_bottom_pane() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let editor = tree.add(fill());
        let bottom = tree.add(fill());
        let split = split(
            &mut tree,
            root,
            editor,
            bottom,
            SplitOptions::new(Axis::Vertical, Side::Trailing, 150.0),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 2.0, &mut text);
        assert_eq!(tree.frame(editor).h, 449.0, "600 − 150 − 1 px divider");
        assert_eq!(tree.frame(bottom).y, 450.0);
        assert_eq!(tree.frame(bottom).h, 150.0);
        assert_eq!(tree.frame(editor).w, 800.0, "full width");

        set_pane_visible(&mut tree, split, false, false);
        tree.layout((800.0, 600.0), 2.0, &mut text);
        assert_eq!(tree.frame(editor).h, 600.0, "the editor takes it all");
        set_pane_visible(&mut tree, split, true, false);
        tree.layout((800.0, 600.0), 2.0, &mut text);
        assert_eq!(tree.frame(bottom).h, 150.0, "restored");
    }
}
