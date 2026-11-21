//! Horizontal split view (`NSSplitView`) with a draggable divider.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::Quad;
use taffy::{Dimension, FlexDirection, Style};
use winit::window::CursorIcon;

use crate::kit::{DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use crate::theme;

const DIVIDER: f32 = 1.0;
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
                width: Dimension::length(DIVIDER),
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

/// A horizontal container that fills its parent.
struct SplitContainer;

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

    crate::impl_as_any!();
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
    let split = tree.add_child(parent, SplitContainer);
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
