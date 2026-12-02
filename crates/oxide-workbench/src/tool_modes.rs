//! Tool windows' view modes (D-917), IntelliJ's Options ▸ View Mode:
//!
//! - **Dock Pinned:** in its place beside the editors (the default).
//! - **Dock Unpinned:** in its place, hidden once the focus leaves it.
//! - **Undock:** over the editors at its side, not taking their room;
//!   hidden once the focus leaves it.
//! - **Float:** in a window of its own above the IDE's, moving with it.
//! - **Window:** in a window of its own the IDE's window can come in front
//!   of, which stays where it's put (on another screen too).
//!
//! An undocked, floating or windowed tool window is an overlay in the main
//! window's tree (its widgets keep their ids), its content moved into a
//! [`FloatFrame`] that's resized by its edges and moved by the tool
//! window's header.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;
use winit::window::CursorIcon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    DockPinned,
    DockUnpinned,
    Undock,
    Float,
    Window,
}

impl ViewMode {
    pub const ALL: [ViewMode; 5] = [
        ViewMode::DockPinned,
        ViewMode::DockUnpinned,
        ViewMode::Undock,
        ViewMode::Float,
        ViewMode::Window,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ViewMode::DockPinned => "Dock Pinned",
            ViewMode::DockUnpinned => "Dock Unpinned",
            ViewMode::Undock => "Undock",
            ViewMode::Float => "Float",
            ViewMode::Window => "Window",
        }
    }

    /// Its name in the remembered layout.
    pub fn key(self) -> &'static str {
        match self {
            ViewMode::DockPinned => "dock_pinned",
            ViewMode::DockUnpinned => "dock_unpinned",
            ViewMode::Undock => "undock",
            ViewMode::Float => "float",
            ViewMode::Window => "window",
        }
    }

    pub fn from_key(key: &str) -> Option<ViewMode> {
        ViewMode::ALL.into_iter().find(|m| m.key() == key)
    }

    /// Shown over the editors or in a window of its own, not in its place.
    pub fn floats(self) -> bool {
        matches!(self, ViewMode::Undock | ViewMode::Float | ViewMode::Window)
    }

    /// Hidden once the focus leaves it.
    pub fn hides_on_focus_loss(self) -> bool {
        matches!(self, ViewMode::DockUnpinned | ViewMode::Undock)
    }

    /// Where its overlay is drawn.
    pub fn overlay_window(self) -> oxide_ui::kit::OverlayWindow {
        match self {
            ViewMode::Window => oxide_ui::kit::OverlayWindow::Detached,
            ViewMode::Float => oxide_ui::kit::OverlayWindow::Auto,
            _ => oxide_ui::kit::OverlayWindow::InWindow,
        }
    }
}

/// How far in from its edges a [`FloatFrame`] is resized.
const EDGE: f32 = 5.0;
/// The smallest a floating tool window gets.
pub const MIN: (f32, f32) = (160.0, 100.0);

/// Which edges a resize moves: left, top, right, bottom.
type Edges = (bool, bool, bool, bool);

/// The frame around a floating tool window's content: an island with a
/// border, its size `rect`'s (shared with the workbench, which places
/// it); its edges and corners resize it.
pub struct FloatFrame {
    pub rect: Rc<Cell<Rect>>,
    /// Set when a resize changed `rect` (the workbench moves the overlay
    /// and remembers it).
    pub changed: Rc<Cell<bool>>,
    title: String,
    /// The resize under way: its edges, where it started and the rect then.
    resizing: Option<(Edges, (f32, f32), Rect)>,
}

impl FloatFrame {
    pub fn new(rect: Rc<Cell<Rect>>, changed: Rc<Cell<bool>>, title: String) -> Self {
        Self {
            rect,
            changed,
            title,
            resizing: None,
        }
    }

    fn edges(&self, b: Rect, pos: (f32, f32)) -> Edges {
        (
            pos.0 < b.x + EDGE,
            pos.1 < b.y + EDGE,
            pos.0 >= b.x + b.w - EDGE,
            pos.1 >= b.y + b.h - EDGE,
        )
    }

    fn cursor(e: Edges) -> CursorIcon {
        match e {
            (true, true, ..) | (_, _, true, true) => CursorIcon::NwseResize,
            (true, _, _, true) | (_, true, true, _) => CursorIcon::NeswResize,
            (true, ..) | (_, _, true, _) => CursorIcon::EwResize,
            _ => CursorIcon::NsResize,
        }
    }
}

/// `start` resized by the mouse moving `d` along `e`'s edges, no smaller
/// than [`MIN`].
pub fn resized(start: Rect, e: Edges, d: (f32, f32)) -> Rect {
    let mut r = start;
    if e.2 {
        r.w = (start.w + d.0).max(MIN.0);
    }
    if e.3 {
        r.h = (start.h + d.1).max(MIN.1);
    }
    if e.0 {
        r.w = (start.w - d.0).max(MIN.0);
        r.x = start.x + start.w - r.w;
    }
    if e.1 {
        r.h = (start.h - d.1).max(MIN.1);
        r.y = start.y + start.h - r.h;
    }
    r
}

impl Widget for FloatFrame {
    fn style(&self) -> Style {
        let r = self.rect.get();
        Style {
            display: oxide_ui::kit::taffy::Display::Flex,
            flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(r.w),
                height: Dimension::length(r.h),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentage::length(1.0),
                right: oxide_ui::kit::taffy::LengthPercentage::length(1.0),
                top: oxide_ui::kit::taffy::LengthPercentage::length(1.0),
                bottom: oxide_ui::kit::taffy::LengthPercentage::length(1.0),
            },
            ..Default::default()
        }
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    /// Its edges over the content's.
    fn claims(&self, pos: (f32, f32)) -> bool {
        let r = self.rect.get();
        let e = self.edges(r, pos);
        e.0 || e.1 || e.2 || e.3
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let radius = theme::metrics().island_radius;
        cx.scene.quad(
            Quad::fill(b, theme::PANEL.get())
                .rounded(radius)
                .border(1.0, theme::BORDER_STRONG.get()),
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if let Event::MouseMoved { pos } = event {
                    let e = self.edges(b, *pos);
                    if let Some(w) = cx.window() {
                        w.set_cursor(if e.0 || e.1 || e.2 || e.3 {
                            Self::cursor(e)
                        } else {
                            CursorIcon::Default
                        });
                    }
                }
                true
            }
            Event::MouseExited => {
                if self.resizing.is_none()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                let e = self.edges(b, *pos);
                if e.0 || e.1 || e.2 || e.3 {
                    self.resizing = Some((e, *pos, self.rect.get()));
                }
                true
            }
            Event::MouseDragged { pos } => {
                if let Some((e, from, start)) = self.resizing {
                    let r = resized(start, e, (pos.0 - from.0, pos.1 - from.1));
                    if r != self.rect.get() {
                        self.rect.set(r);
                        self.changed.set(true);
                        cx.set_needs_measure();
                        cx.set_needs_display();
                    }
                }
                true
            }
            Event::MouseUp { .. } => {
                self.resizing = None;
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Window);
        cx.node.set_label(self.title.as_str());
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_resizing() {
        for m in ViewMode::ALL {
            assert_eq!(ViewMode::from_key(m.key()), Some(m));
        }
        assert!(ViewMode::Float.floats() && !ViewMode::DockUnpinned.floats());
        assert!(ViewMode::Undock.hides_on_focus_loss() && !ViewMode::Float.hides_on_focus_loss());
        let r = Rect::new(100.0, 100.0, 400.0, 300.0);
        // The bottom right corner: wider and taller.
        assert_eq!(
            resized(r, (false, false, true, true), (50.0, 20.0)),
            Rect::new(100.0, 100.0, 450.0, 320.0)
        );
        // The left edge: the right edge stays.
        assert_eq!(
            resized(r, (true, false, false, false), (30.0, 0.0)),
            Rect::new(130.0, 100.0, 370.0, 300.0)
        );
        // No smaller than the least.
        let small = resized(r, (true, true, false, false), (1000.0, 1000.0));
        assert_eq!((small.w, small.h), MIN);
        assert_eq!(small.x + small.w, 500.0);
    }
}
