//! Split views (`NSSplitView`): two panes and a draggable divider,
//! horizontal or vertical. One pane has a size (the divider moves it) and
//! can slide shut and open again (a tool window); the other fills the rest.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::Quad;
use taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use winit::window::CursorIcon;

use crate::anim::Spring;
use crate::kit::{DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use crate::theme;

const DIVIDER: f32 = 1.0;
/// The collapse/open spring's stiffness (D-108): critically damped, so it
/// never overshoots; about 0.3 s to settle across a tool window's width.
const STIFFNESS: f32 = 900.0;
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
}

impl Widget for SizedPane {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: along(
                self.axis,
                Dimension::length(self.size.get()),
                Dimension::percent(1.0),
            ),
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    crate::impl_as_any!();
}

/// The pane that takes the remaining space.
struct FlexPane {
    axis: Axis,
}

impl Widget for FlexPane {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_size: taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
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
}

impl Divider {
    fn cursor(&self) -> CursorIcon {
        match self.axis {
            Axis::Horizontal => CursorIcon::ColResize,
            Axis::Vertical => CursorIcon::RowResize,
        }
    }

    fn coord(&self, pos: (f32, f32)) -> f32 {
        match self.axis {
            Axis::Horizontal => pos.0,
            Axis::Vertical => pos.1,
        }
    }
}

impl Widget for Divider {
    fn style(&self) -> Style {
        // Hidden along with a fully collapsed pane.
        let thick = if self.size.get() > 0.0 {
            self.gap.unwrap_or(DIVIDER)
        } else {
            0.0
        };
        Style {
            flex_shrink: 0.0,
            size: along(self.axis, Dimension::length(thick), Dimension::percent(1.0)),
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if self.gap.is_none() {
            cx.scene.quad(Quad::fill(cx.bounds(), theme::BORDER));
        }
    }

    fn hit_slop(&self) -> f32 {
        // Grabbable over a wider strip than the 1 px line.
        GRAB / 2.0
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if let Some(w) = cx.window() {
                    w.set_cursor(self.cursor());
                }
                true
            }
            Event::MouseExited => {
                if self.drag_from.is_none()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                self.drag_from = Some((self.coord(*pos), self.size.get()));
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
                        px as f32 / w.scale_factor() as f32
                    });
                    let max = (extent * self.max_fraction).max(self.min);
                    let delta = self.coord(*pos) - p0;
                    // Dragging towards a trailing pane shrinks it.
                    let delta = if self.sized == Side::Leading {
                        delta
                    } else {
                        -delta
                    };
                    let s = (s0 + delta).clamp(self.min, max);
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
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Default);
                }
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
    /// The size to restore when shown again.
    open_size: f32,
    /// Collapsing or opening: a spring towards the target size, so a
    /// reversal mid-way keeps its speed (D-108).
    slide: Option<Spring>,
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
        if v != self.size.get() {
            self.size.set(v);
            cx.set_needs_layout();
        }
        // Done once it's at the target to the device pixel (the rest of
        // the spring's tail would change nothing on screen).
        let target = (sp.target * s).round() / s;
        if !moving || (v == target && sp.velocity.abs() < 60.0) {
            self.size.set(target);
            self.slide = None;
            return false;
        }
        true
    }

    crate::impl_as_any!();
}

/// Build a split under `parent`: `leading` (left/top) and `trailing`
/// (right/bottom), with the side named in `options.sized` at
/// `options.size`. Returns the container id.
pub fn split(
    tree: &mut WidgetTree,
    parent: WidgetId,
    leading: WidgetId,
    trailing: WidgetId,
    options: SplitOptions,
) -> WidgetId {
    let shared = Rc::new(Cell::new(options.size));
    let container = tree.add_child(
        parent,
        SplitContainer {
            axis: options.axis,
            size: shared.clone(),
            open_size: options.size,
            slide: None,
        },
    );
    let sized_pane = |t: &mut WidgetTree| {
        t.add_child(
            container,
            SizedPane {
                axis: options.axis,
                size: shared.clone(),
            },
        )
    };
    let flex_pane = |t: &mut WidgetTree| t.add_child(container, FlexPane { axis: options.axis });
    let divider = Divider {
        axis: options.axis,
        sized: options.sized,
        size: shared.clone(),
        min: options.min,
        max_fraction: options.max_fraction,
        drag_from: None,
        gap: options.gap,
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
    let now = c.size.get();
    if now > 0.0 && c.slide.is_none() {
        c.open_size = now;
    }
    let to = if visible { c.open_size } else { 0.0 };
    if animated {
        // Retarget a spring already moving (keeping its speed), or start
        // one from where the pane is.
        let mut sp = c.slide.unwrap_or_else(|| Spring::new(now, STIFFNESS));
        sp.target = to;
        c.slide = Some(sp);
        tree.start_animation(split);
    } else {
        c.slide = None;
        c.size.set(to);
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

/// Whether the sized pane is shown (or sliding in).
pub fn is_pane_visible(tree: &mut WidgetTree, split: WidgetId) -> bool {
    tree.get_mut_quiet::<SplitContainer>(split)
        .is_some_and(|c| c.target_visible())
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
