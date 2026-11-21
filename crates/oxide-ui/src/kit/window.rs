//! `KitWindow`: runs a [`WidgetTree`] inside the host (`NSWindow`'s role).
//!
//! Translates winit events into kit events (click counting, drags, scroll),
//! runs the Tab key loop, keeps IME state in sync with the first responder,
//! and reports only the damaged region to the host for partial redraw.

use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, NamedKey};

use super::{Event, WidgetTree};
use crate::host::{Cx, PaintCx, View};

/// App-level hooks: the window's delegate / controller.
pub trait WindowDelegate: 'static {
    /// A key event no widget handled (menu shortcuts, actions).
    fn key_down(
        &mut self,
        tree: &mut WidgetTree,
        cx: &mut Cx,
        event: &winit::event::KeyEvent,
    ) -> bool {
        let _ = (tree, cx, event);
        false
    }

    /// Called once per frame before drawing (e.g. refresh a status bar).
    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        let _ = (tree, cx);
    }

    /// Called on the UI thread after a `Waker::wake`.
    fn wake(&mut self, tree: &mut WidgetTree, cx: &mut Cx) {
        let _ = (tree, cx);
    }
}

impl WindowDelegate for () {}

pub struct KitWindow<D: WindowDelegate = ()> {
    pub tree: WidgetTree,
    pub delegate: D,
    title: String,
    /// Debug: tint every repainted region briefly (Cmd+Shift+F to toggle
    /// in apps that wire it up), like Quartz Debug's flash screen updates.
    pub flash_repaints: bool,
    last_click: Option<(Instant, (f32, f32), u8)>,
    buttons_down: u8,
    ime_allowed: bool,
    ime_rect: Option<Rect>,
    /// `(when, rects)` of recent repaints (`None` = full), for stats.
    pub repaints: Vec<(Instant, Option<Vec<Rect>>)>,
}

impl<D: WindowDelegate> KitWindow<D> {
    pub fn new(title: impl Into<String>, tree: WidgetTree, delegate: D) -> Self {
        Self {
            tree,
            delegate,
            title: title.into(),
            flash_repaints: false,
            last_click: None,
            buttons_down: 0,
            ime_allowed: false,
            ime_rect: None,
            repaints: Vec::new(),
        }
    }

    fn sync_ime(&mut self, cx: &mut Cx) {
        let allowed = self.tree.focus_accepts_text();
        if allowed != self.ime_allowed {
            self.ime_allowed = allowed;
            cx.window.set_ime_allowed(allowed);
        }
        let rect = self.tree.focus_ime_rect();
        if rect != self.ime_rect {
            self.ime_rect = rect;
            if let Some(r) = rect {
                cx.window.set_ime_cursor_area(
                    winit::dpi::LogicalPosition::new(r.x as f64, r.y as f64),
                    winit::dpi::LogicalSize::new(r.w as f64, r.h as f64),
                );
            }
        }
    }
}

impl<D: WindowDelegate> View for KitWindow<D> {
    fn retained_backbuffer(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        if self.tree.window.is_none() {
            self.tree.window = Some(cx.window.clone());
        }
        let animating = self.tree.update(dt);
        self.sync_ime(cx);
        if self.tree.take_accessibility_dirty() {
            cx.accessibility_changed();
        }
        animating
    }

    fn paint(&mut self, cx: &mut PaintCx, ui: &Cx) {
        self.delegate.will_draw(&mut self.tree, ui);
        if cx.full {
            self.tree.invalidate_all();
        }
        self.tree.layout(cx.size, cx.scale, cx.text);
        let regions = self.tree.paint(cx.scene, cx.text);
        let drew = regions.as_ref().is_none_or(|r| !r.is_empty());
        if drew {
            self.repaints.push((Instant::now(), regions.clone()));
            if self.repaints.len() > 256 {
                self.repaints.drain(..128);
            }
        }
        if self.flash_repaints && drew {
            let rects = regions
                .clone()
                .unwrap_or_else(|| vec![Rect::new(0.0, 0.0, cx.size.0, cx.size.1)]);
            cx.scene.push_layer();
            for r in rects {
                cx.scene.quad(
                    Quad::fill(r, Color::rgba(1.0, 0.3, 0.6, 0.25))
                        .border(1.0, Color::rgba(1.0, 0.3, 0.6, 0.8)),
                );
                // Repaint the same region shortly to erase the tint.
                self.tree
                    .invalidate_at(r, Instant::now() + Duration::from_millis(150));
            }
        }
        cx.blits = self.tree.take_blits();
        cx.damage = regions;
        if let Some(at) = self.tree.next_timer() {
            cx.redraw_at(at);
        }
    }

    fn event(&mut self, cx: &mut Cx, event: &WindowEvent) {
        let handled = match event {
            WindowEvent::ModifiersChanged(m) => {
                self.tree.modifiers = m.state();
                false
            }
            WindowEvent::Focused(focused) => {
                self.tree.window_focused = *focused;
                if let Some(f) = self.tree.focused() {
                    let frame = self.tree.frame(f);
                    self.tree.invalidate(frame);
                }
                true
            }
            WindowEvent::CursorMoved { .. } => {
                let Some(pos) = cx.cursor else { return };
                self.tree.mouse_moved(pos)
            }
            WindowEvent::CursorLeft { .. } => {
                self.tree.mouse_left_window();
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(pos) = cx.cursor else { return };
                match state {
                    ElementState::Pressed => {
                        self.buttons_down += 1;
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
                        self.tree.mouse_down(pos, *button, count)
                    }
                    ElementState::Released => {
                        self.buttons_down = self.buttons_down.saturating_sub(1);
                        self.tree.mouse_up(pos, *button)
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(pos) = cx.cursor else { return };
                let (dx, dy, precise) = match delta {
                    MouseScrollDelta::PixelDelta(p) => {
                        (-(p.x as f32) / cx.scale, -(p.y as f32) / cx.scale, true)
                    }
                    MouseScrollDelta::LineDelta(x, y) => (-x * 40.0, -y * 40.0, false),
                };
                self.tree.scroll(pos, dx, dy, precise)
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                let mut handled = self.tree.key_event(&Event::KeyDown(key.clone()));
                if !handled && key.logical_key == Key::Named(NamedKey::Tab) {
                    self.tree.focus_next(self.tree.modifiers.shift_key());
                    handled = true;
                }
                if !handled {
                    handled = self.delegate.key_down(&mut self.tree, cx, key);
                }
                // Debug: Cmd+Shift+F flashes repainted regions.
                if !handled
                    && self.tree.modifiers.super_key()
                    && self.tree.modifiers.shift_key()
                    && matches!(&key.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("f"))
                {
                    self.flash_repaints = !self.flash_repaints;
                    handled = true;
                }
                handled
            }
            WindowEvent::Ime(ime) => self.tree.key_event(&Event::Ime(ime.clone())),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.tree.invalidate_all();
                true
            }
            _ => false,
        };
        self.sync_ime(cx);
        if self.tree.take_accessibility_dirty() {
            cx.accessibility_changed();
        }
        if handled || self.tree.has_damage() {
            cx.request_redraw();
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        self.delegate.wake(&mut self.tree, cx);
        if self.tree.has_damage() {
            cx.request_redraw();
        }
    }

    fn accessibility(&mut self, _cx: &Cx) -> accesskit::TreeUpdate {
        self.tree.accessibility(&self.title)
    }

    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest) {
        if self.tree.accessibility_action(&request) {
            cx.accessibility_changed();
        }
        if self.tree.has_damage() {
            cx.request_redraw();
        }
    }
}
