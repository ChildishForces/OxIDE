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
