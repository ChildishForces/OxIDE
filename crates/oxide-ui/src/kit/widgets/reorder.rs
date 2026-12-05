//! Reordering by dragging (D-1062): a [`ReorderStack`] is a column of
//! items, and a [`DragHandle`] anywhere inside an item drags it. While it
//! drags, the stack draws a line where the item would go; on the drop
//! the stack's `on_move(from, to)` tells its owner, who moves the item
//! (the stack itself moves nothing). With the handle focused, ↑ and ↓
//! move its item one place, and the focus follows it.

use oxide_render::{Quad, Rect};
use taffy::{Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style};
use winit::window::CursorIcon;

use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, actions};
use crate::theme;

/// An item moved: from its place to its new one (both in the order
/// before the move).
pub type OnMove = Box<dyn FnMut(usize, usize)>;

/// How far the mouse moves, pressed, before it's a drag.
const DRAG_START: f32 = 4.0;
/// The drop line's thickness.
const LINE: f32 = 2.0;

/// A column of items that a [`DragHandle`] in each reorders.
pub struct ReorderStack {
    gap: f32,
    on_move: Option<OnMove>,
    /// Where the item being dragged would go (0..=items), and the drop
    /// line's middle there (window y), while dragging.
    drop_at: Option<(usize, f32)>,
}

impl ReorderStack {
    pub fn new(gap: f32) -> Self {
        Self {
            gap,
            on_move: None,
            drop_at: None,
        }
    }

    pub fn on_move(mut self, f: impl FnMut(usize, usize) + 'static) -> Self {
        self.on_move = Some(Box::new(f));
        self
    }

    pub fn set_on_move(&mut self, f: impl FnMut(usize, usize) + 'static) {
        self.on_move = Some(Box::new(f));
    }

    pub fn set_gap(&mut self, gap: f32) {
        self.gap = gap;
    }

    /// Where a drop would go now (tests).
    pub fn drop_at(&self) -> Option<usize> {
        self.drop_at.map(|(i, _)| i)
    }

    fn moved(&mut self, from: usize, to: usize) {
        if from != to
            && let Some(f) = &mut self.on_move
        {
            f(from, to);
        }
    }
}

impl Widget for ReorderStack {
    fn style(&self) -> Style {
        let gap = LengthPercentage::length(self.gap);
        Style {
            flex_direction: FlexDirection::Column,
            gap: taffy::Size {
                width: gap,
                height: gap,
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// The drop line, in the gap between items (or at an end).
    fn draw(&mut self, cx: &mut DrawCx) {
        let Some((_, y)) = self.drop_at else {
            return;
        };
        let b = cx.bounds();
        let y = (y - LINE / 2.0).clamp(b.y, b.y + b.h - LINE);
        cx.scene.quad(
            Quad::fill(Rect::new(b.x, y, b.w, LINE), theme::ACCENT.get()).rounded(LINE / 2.0),
        );
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
    }

    crate::impl_as_any!();
}

/// A grip (six dots) that drags its item within the [`ReorderStack`]
/// around it; focused, ↑ and ↓ move the item.
pub struct DragHandle {
    label: String,
    /// Where the mouse went down, and whether it's dragging yet.
    pressed: Option<((f32, f32), bool)>,
    hover: bool,
    focus: crate::kit::focus::FocusBorder,
}

/// Its size.
pub const HANDLE_W: f32 = 16.0;
const HANDLE_H: f32 = 24.0;

impl DragHandle {
    /// `label`: what assistive technology calls it ("Reorder Build").
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            pressed: None,
            hover: false,
            focus: Default::default(),
        }
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    /// Its stack and the stack's child (the item) it's in.
    fn place(cx: &mut EventCx) -> Option<(WidgetId, WidgetId)> {
        let mut child = cx.id;
        while let Some(parent) = cx.tree.parent(child) {
            if cx.tree.get_mut_quiet::<ReorderStack>(parent).is_some() {
                return Some((parent, child));
            }
            child = parent;
        }
        None
    }

    /// The item's index in its stack, and the stack's items.
    fn index(cx: &mut EventCx) -> Option<(WidgetId, usize, Vec<WidgetId>)> {
        let (stack, item) = Self::place(cx)?;
        let items = cx.tree.children(stack).to_vec();
        let i = items.iter().position(|&c| c == item)?;
        Some((stack, i, items))
    }

    /// Where a drop at window y would put the item: before the first item
    /// whose middle is below it (0..=items).
    fn drop_at(cx: &EventCx, items: &[WidgetId], y: f32) -> usize {
        items
            .iter()
            .position(|&c| {
                let f = cx.frame_of(c);
                y < f.y + f.h / 2.0
            })
            .unwrap_or(items.len())
    }

    /// The drop line at `at` (none: no line), in the gap before item
    /// `at` (or past the last).
    fn set_drop(cx: &mut EventCx, stack: WidgetId, items: &[WidgetId], at: Option<usize>) {
        let frames: Vec<Rect> = items.iter().map(|&c| cx.frame_of(c)).collect();
        let gap = cx
            .tree
            .get_mut_quiet::<ReorderStack>(stack)
            .map_or(0.0, |s| s.gap);
        let line = at.map(|at| {
            let y = match (
                at.checked_sub(1).and_then(|i| frames.get(i)),
                frames.get(at),
            ) {
                (Some(above), Some(below)) => (above.y + above.h + below.y) / 2.0,
                (Some(above), None) => above.y + above.h + gap / 2.0,
                (None, Some(below)) => below.y - gap / 2.0,
                (None, None) => cx.frame_of(stack).y,
            };
            (at, y)
        });
        let changed = cx
            .tree
            .get_mut_quiet::<ReorderStack>(stack)
            .is_some_and(|s| {
                let changed = s.drop_at != line;
                s.drop_at = line;
                changed
            });
        if changed {
            // Past the ends too: the line may sit in the margin.
            let f = cx.frame_of(stack);
            cx.tree
                .invalidate(Rect::new(f.x, f.y - gap, f.w, f.h + 2.0 * gap));
        }
    }

    /// Move the item `from` to `to` (in the order before), then focus the
    /// handle in its new place (the items stay where they are; the owner
    /// moves what they show).
    fn move_item(cx: &mut EventCx, stack: WidgetId, from: usize, to: usize, focus: bool) {
        if let Some(s) = cx.tree.get_mut_quiet::<ReorderStack>(stack) {
            s.moved(from, to);
        }
        if focus
            && let Some(item) = cx.tree.children(stack).get(to).copied()
            && let Some(h) = find_handle(cx, item)
        {
            cx.focus(h);
        }
        cx.accessibility_changed();
    }
}

/// The first drag handle in `id`'s subtree.
fn find_handle(cx: &mut EventCx, id: WidgetId) -> Option<WidgetId> {
    if cx.tree.get_mut_quiet::<DragHandle>(id).is_some() {
        return Some(id);
    }
    cx.tree
        .children(id)
        .to_vec()
        .into_iter()
        .find_map(|c| find_handle(cx, c))
}

impl Widget for DragHandle {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::length(HANDLE_W),
                height: Dimension::length(HANDLE_H),
            },
            min_size: taffy::Size {
                width: LengthPercentageAuto::length(HANDLE_W),
                height: LengthPercentageAuto::length(HANDLE_H),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (HANDLE_W, HANDLE_H)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let color = if self.hover || self.pressed.is_some() {
            theme::UI_TEXT.get()
        } else {
            theme::TEXT_MUTED.get()
        };
        // Two columns of three dots, 2 px, 4 px apart, centred.
        let (d, step) = (2.0, 4.0);
        let x0 = b.x + (b.w - (d + step)) / 2.0;
        let y0 = b.y + (b.h - (d + 2.0 * step)) / 2.0;
        for col in 0..2 {
            for row in 0..3 {
                let r = Rect::new(x0 + col as f32 * step, y0 + row as f32 * step, d, d);
                cx.scene.quad(Quad::fill(r, color).rounded(d / 2.0));
            }
        }
        self.focus
            .draw(cx, b, 4.0, oxide_render::Color::TRANSPARENT);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if !self.hover {
                    self.hover = true;
                    cx.set_needs_display();
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Grab);
                }
                true
            }
            Event::MouseExited => {
                self.hover = false;
                cx.set_needs_display();
                if self.pressed.is_none()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Left,
                ..
            } => {
                cx.request_focus();
                self.pressed = Some((*pos, false));
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } => {
                let Some((start, dragging)) = &mut self.pressed else {
                    return false;
                };
                if !*dragging
                    && ((pos.0 - start.0).powi(2) + (pos.1 - start.1).powi(2)).sqrt() >= DRAG_START
                {
                    *dragging = true;
                }
                if *dragging && let Some((stack, i, items)) = Self::index(cx) {
                    let at = Self::drop_at(cx, &items, pos.1);
                    // Where it is already: no line.
                    let line = (at != i && at != i + 1).then_some(at);
                    Self::set_drop(cx, stack, &items, line);
                    if let Some(w) = cx.window() {
                        w.set_cursor(CursorIcon::Grabbing);
                    }
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                let pressed = self.pressed.take();
                cx.set_needs_display();
                if let Some((_, true)) = pressed
                    && let Some((stack, i, items)) = Self::index(cx)
                {
                    Self::set_drop(cx, stack, &items, None);
                    let at = Self::drop_at(cx, &items, pos.1);
                    let to = if at > i { at - 1 } else { at };
                    Self::move_item(cx, stack, i, to, true);
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(if self.hover {
                        CursorIcon::Grab
                    } else {
                        CursorIcon::Default
                    });
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_UP || *action == actions::MOVE_DOWN
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if !self.validate(action) {
            return false;
        }
        let Some((stack, i, items)) = Self::index(cx) else {
            return false;
        };
        let to = if *action == actions::MOVE_UP {
            i.checked_sub(1)
        } else {
            (i + 1 < items.len()).then_some(i + 1)
        };
        if let Some(to) = to {
            Self::move_item(cx, stack, i, to, true);
        }
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.label.as_str());
        cx.node
            .set_description("Drag, or press the Up or Down arrow, to move it");
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn item(tree: &mut WidgetTree, stack: WidgetId) -> WidgetId {
        let item = tree.add_child(
            stack,
            Panel::new(Style {
                size: taffy::Size {
                    width: Dimension::length(200.0),
                    height: Dimension::length(30.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(item, DragHandle::new("Reorder"))
    }

    /// Dragging the first item's handle past the third's middle moves it
    /// there, showing the line on the way; ↓ on the focused handle moves
    /// its item one place and the focus follows.
    #[test]
    fn a_handle_drags_its_item_and_arrows_move_it() {
        let mut tree = WidgetTree::new();
        let moves: Rc<RefCell<Vec<(usize, usize)>>> = Rc::default();
        let m = moves.clone();
        let stack =
            tree.add(ReorderStack::new(10.0).on_move(move |a, b| m.borrow_mut().push((a, b))));
        tree.set_root(stack);
        let handles: Vec<WidgetId> = (0..3).map(|_| item(&mut tree, stack)).collect();
        tree.layout((300.0, 300.0), 1.0, &mut oxide_render::TextSystem::new());
        let h0 = tree.frame(handles[0]);
        let (x, y) = (h0.x + 4.0, h0.y + 4.0);
        // Items at y 0, 40, 80 (30 tall, 10 apart): the third's middle is 95.
        tree.mouse_down((x, y), winit::event::MouseButton::Left, 1);
        tree.mouse_moved((x, 100.0));
        assert_eq!(
            tree.get_mut_quiet::<ReorderStack>(stack).unwrap().drop_at(),
            Some(3)
        );
        tree.mouse_up((x, 100.0), winit::event::MouseButton::Left);
        assert_eq!(*moves.borrow(), [(0, 2)]);
        assert_eq!(
            tree.get_mut_quiet::<ReorderStack>(stack).unwrap().drop_at(),
            None
        );
        assert_eq!(tree.focused(), Some(handles[2]), "the focus follows it");
        // ↓ from the last: nothing; ↑: one place up.
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::MOVE_UP);
        assert_eq!(*moves.borrow(), [(0, 2), (2, 1)]);
        assert_eq!(tree.focused(), Some(handles[1]));
    }
}
