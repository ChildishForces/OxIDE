//! Secondary windows (ADR 0013): native windows besides the main one, for
//! popups the user moves anywhere (Find and Replace in Files), each with a
//! widget tree of its own.
//!
//! The main tree keeps them (`WidgetTree::open_window`, `window_mut`), so
//! app code that has the main tree reaches theirs. `KitWindow` paints them
//! and routes each window's events, keys and IME to its tree; the host
//! makes and drops the native windows. An action a secondary window
//! doesn't handle goes to the app's delegate, never to the main window's
//! widgets (⌘A in the popup mustn't select all in the editor behind it).

use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_render::Rect;

use super::WidgetTree;

/// A secondary window's id (never reused).
pub type WinId = u64;

/// How a secondary window looks and where it opens.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSpec {
    pub title: String,
    /// Where on the screen (logical px; the main window's screen
    /// coordinates) and how big. A width or height of 0 isn't allowed.
    pub frame: Rect,
    /// The smallest size it can be resized to.
    pub min_size: (f32, f32),
    pub style: WindowStyle,
}

/// What a secondary window's frame is (D-324).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WindowStyle {
    /// IntelliJ's popup windows (D-201): no system frame, see-through
    /// corners, the system's shadow from its pixels; dragged by its header,
    /// resized by `WindowFrame`.
    #[default]
    Popup,
    /// A titled window (OpenIDEA's Settings): the system's frame and
    /// buttons, its title bar transparent over the content and
    /// `title_bar` tall (macOS: the traffic lights centred in it, laid out
    /// as the main window's); the zoom button off unless `maximizable`.
    /// The content draws its own header there, keeping clear of the
    /// buttons (`title_bar_leading_inset`).
    Titled { title_bar: f32, maximizable: bool },
    /// A popup overlay of the main window's tree in a window of its own
    /// (D-427): borderless, see-through corners and the system's shadow
    /// as `Popup`, but never key or main (the IDE's window keeps the keys),
    /// a child of the IDE's window; the mouse goes through it unless
    /// `hit_test`.
    Overlay { hit_test: bool, detached: bool },
}

/// Input state of a window's tree (click counting, buttons, IME).
#[derive(Default)]
pub(crate) struct Input {
    pub last_click: Option<(Instant, (f32, f32), u8)>,
    pub buttons_down: u8,
    pub ime_allowed: bool,
    pub ime_rect: Option<Rect>,
}

impl Input {
    /// A press at `pos`: its click count (1 to 3, cycling), as AppKit's.
    pub fn click(&mut self, pos: (f32, f32)) -> u8 {
        let now = Instant::now();
        let count = match self.last_click {
            Some((t, p, n))
                if now.duration_since(t) < Duration::from_millis(400)
                    && (p.0 - pos.0).abs() < 4.0
                    && (p.1 - pos.1).abs() < 4.0 =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, pos, count));
        count
    }
}

pub struct SecondaryWindow {
    pub id: WinId,
    pub spec: WindowSpec,
    pub tree: WidgetTree,
    /// Its frame on screen now (moved or resized by the user).
    pub frame: Rect,
    /// It has had keyboard focus since it opened.
    pub was_focused: bool,
    pub(crate) input: Input,
    /// The native window, once the host made it; asked for already.
    pub(crate) native: Option<Arc<winit::window::Window>>,
    pub(crate) requested: bool,
    pub(crate) cursor: Option<(f32, f32)>,
    pub(crate) scale: f32,
}

impl SecondaryWindow {
    pub(crate) fn new(id: WinId, spec: WindowSpec) -> Self {
        Self {
            id,
            frame: spec.frame,
            spec,
            tree: WidgetTree::new(),
            was_focused: false,
            input: Input::default(),
            native: None,
            requested: false,
            cursor: None,
            scale: 1.0,
        }
    }

    /// Its size (logical px).
    pub fn size(&self) -> (f32, f32) {
        (self.frame.w, self.frame.h)
    }

    /// Move it by the user's drag of a header (the OS takes over until
    /// the button's released).
    pub fn begin_drag(&self) {
        if let Some(w) = &self.native {
            let _ = w.drag_window();
        }
    }

    pub fn focus(&self) {
        if let Some(w) = &self.native {
            w.focus_window();
        }
    }
}

/// What the host must do for the windows (made by `KitWindow`).
#[derive(Clone, Debug, PartialEq)]
pub enum WindowRequest {
    Open(WinId, WindowSpec),
    Close(WinId),
}

/// Which edges a resize moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Edges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl Edges {
    fn any(self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    fn cursor(self) -> winit::window::CursorIcon {
        use winit::window::CursorIcon as C;
        match (self.left, self.right, self.top, self.bottom) {
            (true, _, true, _) | (_, true, _, true) => C::NwseResize,
            (true, _, _, true) | (_, true, true, _) => C::NeswResize,
            (true, _, _, _) | (_, true, _, _) => C::EwResize,
            _ => C::NsResize,
        }
    }
}

/// A secondary window's root that looks like an in-window popup (ADR
/// 0013): no system frame or shadow; its content (the popup, which draws
/// its own border and shadow) is inset by `margin` of transparent room,
/// and a band around the content's edges resizes the window.
pub struct WindowFrame {
    margin: f32,
    min: (f32, f32),
    bounds: Rect,
    /// Resizing: the edges, where the press was on screen, and the
    /// window's frame then (logical px).
    grab: Option<(Edges, (f32, f32), Rect)>,
    hover: Edges,
}

/// How far into and out of the content's edge the resize band reaches.
const BAND_IN: f32 = 4.0;
const BAND_OUT: f32 = 6.0;

impl WindowFrame {
    pub fn new(margin: f32, min: (f32, f32)) -> Self {
        Self {
            margin,
            min,
            bounds: Rect::default(),
            grab: None,
            hover: Edges::default(),
        }
    }

    /// The edges of the content near `pos` (window px).
    fn edges_at(&self, pos: (f32, f32)) -> Edges {
        let b = self.bounds;
        let c = Rect::new(
            b.x + self.margin,
            b.y + self.margin,
            b.w - 2.0 * self.margin,
            b.h - 2.0 * self.margin,
        );
        let near = |v: f32, edge: f32| v > edge - BAND_OUT && v < edge + BAND_IN;
        let near_end = |v: f32, edge: f32| v > edge - BAND_IN && v < edge + BAND_OUT;
        let within_x = pos.0 > c.x - BAND_OUT && pos.0 < c.x + c.w + BAND_OUT;
        let within_y = pos.1 > c.y - BAND_OUT && pos.1 < c.y + c.h + BAND_OUT;
        Edges {
            left: within_y && near(pos.0, c.x),
            right: within_y && near_end(pos.0, c.x + c.w),
            top: within_x && near(pos.1, c.y),
            bottom: within_x && near_end(pos.1, c.y + c.h),
        }
    }
}

/// The window's content origin and size on screen, in UI units (the OS's
/// points divided by the zoom), as the pointer's positions are.
fn screen_frame(w: &winit::window::Window) -> Option<Rect> {
    let s = w.scale_factor();
    let p = w.inner_position().ok()?.to_logical::<f64>(s);
    let size = w.inner_size().to_logical::<f64>(s);
    use crate::zoom::from_os;
    Some(Rect::new(
        from_os(p.x),
        from_os(p.y),
        from_os(size.width),
        from_os(size.height),
    ))
}

impl super::Widget for WindowFrame {
    fn style(&self) -> taffy::Style {
        let m = taffy::LengthPercentage::length(self.margin);
        taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            size: taffy::Size {
                width: taffy::Dimension::percent(1.0),
                height: taffy::Dimension::percent(1.0),
            },
            padding: taffy::Rect {
                left: m,
                right: m,
                top: m,
                bottom: m,
            },
            ..Default::default()
        }
    }

    /// Transparent: the content draws itself.
    fn draw(&mut self, cx: &mut super::DrawCx) {
        self.bounds = cx.bounds();
    }

    /// The resize band takes presses before the content under it.
    fn claims(&self, pos: (f32, f32)) -> bool {
        self.edges_at(pos).any()
    }

    fn event(&mut self, cx: &mut super::EventCx, event: &super::Event) -> bool {
        use super::Event;
        self.bounds = cx.bounds();
        match event {
            Event::MouseMoved { pos } if self.grab.is_none() => {
                let e = self.edges_at(*pos);
                if e != self.hover {
                    self.hover = e;
                    if let Some(w) = cx.window() {
                        w.set_cursor(if e.any() {
                            e.cursor()
                        } else {
                            winit::window::CursorIcon::Default
                        });
                    }
                }
                true
            }
            Event::MouseExited if self.grab.is_none() => {
                if self.hover.any()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                self.hover = Edges::default();
                true
            }
            Event::MouseDown { pos, .. } => {
                let e = self.edges_at(*pos);
                let Some(frame) = cx.window().and_then(screen_frame) else {
                    return false;
                };
                if !e.any() {
                    return false;
                }
                self.grab = Some((e, (frame.x + pos.0, frame.y + pos.1), frame));
                true
            }
            Event::MouseDragged { pos } => {
                let (Some((e, start, from)), Some(w)) = (self.grab, cx.window()) else {
                    return false;
                };
                let Some(now) = screen_frame(w) else {
                    return true;
                };
                // Where the mouse is on screen, from where it was pressed.
                let (dx, dy) = (now.x + pos.0 - start.0, now.y + pos.1 - start.1);
                let mut f = from;
                if e.right {
                    f.w = (from.w + dx).max(self.min.0);
                }
                if e.bottom {
                    f.h = (from.h + dy).max(self.min.1);
                }
                if e.left {
                    f.w = (from.w - dx).max(self.min.0);
                    f.x = from.x + from.w - f.w;
                }
                if e.top {
                    f.h = (from.h - dy).max(self.min.1);
                    f.y = from.y + from.h - f.h;
                }
                if (f.x, f.y) != (now.x, now.y) {
                    w.set_outer_position(winit::dpi::LogicalPosition::new(
                        crate::zoom::to_os(f.x),
                        crate::zoom::to_os(f.y),
                    ));
                }
                if (f.w, f.h) != (now.w, now.h) {
                    let _ = w.request_inner_size(winit::dpi::LogicalSize::new(
                        crate::zoom::to_os(f.w),
                        crate::zoom::to_os(f.h),
                    ));
                }
                true
            }
            Event::MouseUp { .. } => self.grab.take().is_some(),
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut super::AccessCx) {
        cx.node.set_role(accesskit::Role::Window);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_round_the_content_resizes() {
        let mut f = WindowFrame::new(18.0, (100.0, 100.0));
        f.bounds = Rect::new(0.0, 0.0, 436.0, 336.0);
        // The content is 18..418 × 18..318.
        assert_eq!(
            f.edges_at((200.0, 200.0)),
            Edges::default(),
            "inside: the content's"
        );
        assert_eq!(
            f.edges_at((5.0, 200.0)),
            Edges::default(),
            "the shadow, far out"
        );
        let left = f.edges_at((17.0, 200.0));
        assert!(left.left && !left.top && !left.right && !left.bottom);
        let corner = f.edges_at((419.0, 319.0));
        assert!(corner.right && corner.bottom);
        assert_eq!(corner.cursor(), winit::window::CursorIcon::NwseResize);
        assert_eq!(
            f.edges_at((200.0, 20.0)).cursor(),
            winit::window::CursorIcon::NsResize
        );
    }
}
