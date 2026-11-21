//! Horizontal split view (`NSSplitView`) with a draggable divider.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::Quad;
use taffy::{Dimension, FlexDirection, Style};
use winit::window::CursorIcon;

use crate::kit::{DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use crate::theme;

const DIVIDER: f32 = 1.0;
/// Tool-window slide duration.
const SLIDE: f32 = 0.18;
/// The divider is 1 px wide, but grabbable over a wider strip.
const GRAB: f32 = 6.0;

/// Holds the leading pane's width, shared by the pane and the divider.
struct LeadingPane {
    width: Rc<Cell<f32>>,
}

impl Widget for LeadingPane {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::length(self.width.get()),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    crate::impl_as_any!();
}

struct Divider {
    width: Rc<Cell<f32>>,
    min: f32,
    max_fraction: f32,
    drag_from: Option<(f32, f32)>,
}

impl Widget for Divider {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                // Hidden along with a fully collapsed pane.
                width: Dimension::length(if self.width.get() > 0.0 { DIVIDER } else { 0.0 }),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        cx.scene.quad(Quad::fill(cx.bounds(), theme::BORDER));
    }

    fn hit_slop(&self) -> f32 {
        // Grabbable over a wider strip than the 1 px line.
        GRAB / 2.0
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::ColResize);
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
                self.drag_from = Some((pos.0, self.width.get()));
                true
            }
            Event::MouseDragged { pos } => {
                if let Some((x0, w0)) = self.drag_from {
                    let window_w = cx.window().map_or(4000.0, |w| {
                        w.inner_size().width as f32 / w.scale_factor() as f32
                    });
                    let max = (window_w * self.max_fraction).max(self.min);
                    let w = (w0 + pos.0 - x0).clamp(self.min, max);
                    let w = (w * cx.scale()).round() / cx.scale();
                    if w != self.width.get() {
                        self.width.set(w);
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

/// A horizontal container that fills its parent, and animates its leading
/// pane in and out (a tool window).
struct SplitContainer {
    width: Rc<Cell<f32>>,
    /// The width to restore when shown again.
    open_width: f32,
    /// `(from, to, progress 0..1)`.
    slide: Option<(f32, f32, f32)>,
}

impl SplitContainer {
    fn target_visible(&self) -> bool {
        self.slide
            .map_or(self.width.get() > 0.0, |(_, to, _)| to > 0.0)
    }
}

impl Widget for SplitContainer {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Row,
            flex_grow: 1.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let Some((from, to, t)) = self.slide else {
            return false;
        };
        let t = (t + dt / SLIDE).min(1.0);
        // Ease out (cubic): fast start, gentle stop.
        let e = 1.0 - (1.0 - t).powi(3);
        // Whole device pixels, so the trailing pane's content stays sharp.
        let s = cx.scale();
        let w = ((from + (to - from) * e) * s).round() / s;
        if w != self.width.get() {
            self.width.set(w);
            cx.set_needs_layout();
        }
        self.slide = (t < 1.0).then_some((from, to, t));
        t < 1.0
    }

    crate::impl_as_any!();
}

/// Show or hide a split view's leading pane (a tool window). Animated
/// unless `animated` is false; reversing mid-slide starts from where it is.
pub fn set_leading_visible(tree: &mut WidgetTree, split: WidgetId, visible: bool, animated: bool) {
    let Some(c) = tree.get_mut_quiet::<SplitContainer>(split) else {
        return;
    };
    let now = c.width.get();
    if now > 0.0 && c.slide.is_none() {
        c.open_width = now;
    }
    let to = if visible { c.open_width } else { 0.0 };
    if animated {
        c.slide = Some((now, to, 0.0));
        tree.start_animation(split);
    } else {
        c.slide = None;
        c.width.set(to);
        tree.set_needs_layout();
    }
}

/// Whether the leading pane is shown (or sliding in).
pub fn is_leading_visible(tree: &mut WidgetTree, split: WidgetId) -> bool {
    tree.get_mut_quiet::<SplitContainer>(split)
        .is_some_and(|c| c.target_visible())
}

/// Build a split view under `parent`: `leading` gets `width` px (draggable,
/// at least `min`), `trailing` gets the rest. Returns the container id.
pub fn split_view(
    tree: &mut WidgetTree,
    parent: WidgetId,
    leading: WidgetId,
    trailing: WidgetId,
    width: f32,
    min: f32,
) -> WidgetId {
    let shared = Rc::new(Cell::new(width));
    let split = tree.add_child(
        parent,
        SplitContainer {
            width: shared.clone(),
            open_width: width,
            slide: None,
        },
    );
    let pane = tree.add_child(
        split,
        LeadingPane {
            width: shared.clone(),
        },
    );
    tree.append(pane, leading);
    tree.add_child(
        split,
        Divider {
            width: shared,
            min,
            max_fraction: 0.8,
            drag_from: None,
        },
    );
    tree.append(split, trailing);
    split
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::widgets::Panel;

    #[test]
    fn the_leading_pane_slides_shut_and_back_to_its_width() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let a = tree.add(Panel::new(Style::default()));
        let b = tree.add(Panel::new(Style {
            flex_grow: 1.0,
            ..Default::default()
        }));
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
            xs.len() >= 20 && xs.len() <= 23,
            "about 180 ms at 120 Hz: {}",
            xs.len()
        );
        assert!(xs.windows(2).all(|w| w[1] <= w[0]), "monotonic");
        assert!(
            xs.iter().all(|x| (x * 2.0).fract() == 0.0),
            "whole device px: {xs:?}"
        );
        // Ease-out: the first step is the biggest.
        assert!(201.0 - xs[0] > xs[xs.len() - 2] - xs[xs.len() - 1]);

        set_leading_visible(&mut tree, split, true, false);
        layout(&mut tree);
        assert_eq!(tree.frame(b).x, 201.0, "restores the width it had");
    }
}
