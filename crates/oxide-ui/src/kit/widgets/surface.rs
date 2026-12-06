//! A surface's view (D-333): shows a [`Surface`](oxide_render::Surface)'s
//! latest frame, made elsewhere (a live preview's host process), and
//! sends the input it gets back to whoever makes the frames.
//!
//! - **Size:** the frame is in its producer's pixels at its scale (a 2×
//!   frame of a 390 pt wide view is 780 px). It's shown at its own size in
//!   points, centred; smaller if it doesn't fit (never larger), keeping its
//!   aspect ratio. A thin border rounds it off on the background.
//! - **Input** in the frame's points (as the producer lays out): mouse
//!   down, drag, up, moves, scrolls, keys and typed text. ⌘ keys aren't
//!   taken: they stay the IDE's shortcuts. Clicking focuses it.
//! - **Redraw** only when told a frame arrived ([`SurfaceView::frame_arrived`])
//!   or its layout changes: no polling (idle stays at 0% CPU).
//! - **Or a native layer** ([`SurfaceView::set_layer`], D-347): the
//!   producer's own layer, shown by the platform's compositor where the
//!   frame would go. Every frame it draws shows, and none passes through
//!   us; the frames are only for where that isn't possible (headless
//!   snapshots, other platforms).

use oxide_render::{Color, Quad, Rect, SurfaceId};
use taffy::Style;
use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use crate::kit::{AccessCx, DrawCx, Event, EventCx, Ime, NativeLayer, Widget};
use crate::theme;

/// What the view got, in the frame's points.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceInput {
    MouseDown {
        x: f32,
        y: f32,
        /// 0 left, 1 right, 2 middle.
        button: u8,
        clicks: u8,
    },
    MouseUp {
        x: f32,
        y: f32,
        button: u8,
    },
    MouseDragged {
        x: f32,
        y: f32,
    },
    MouseMoved {
        x: f32,
        y: f32,
    },
    MouseExited,
    /// Points; positive `dy` scrolls content up (towards the end).
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        precise: bool,
    },
    /// A key: its name (`Enter`, `ArrowLeft`, `a`), the text it types if
    /// any, and the modifiers held (bits: 1 shift, 2 control, 4 option,
    /// 8 command).
    Key {
        key: String,
        text: Option<String>,
        modifiers: u8,
    },
    /// Text from an input method.
    Text(String),
    Focus(bool),
}

pub type OnInput = Box<dyn FnMut(&SurfaceInput)>;

/// The room kept round the frame, each side (D-353).
pub const MARGIN: f32 = 24.0;

pub struct SurfaceView {
    surface: Option<SurfaceId>,
    /// The frame's size in pixels and its scale.
    frame: (u32, u32),
    frame_scale: f32,
    /// A native layer shown instead: its id and size in points.
    layer: Option<(u32, (f32, f32))>,
    /// Dimmed (the frame is out of date: a build is under way).
    dim: bool,
    /// The device's screen corners' radius in the frame's points (an
    /// iPhone's, D-393); 0: the frame's own small rounding.
    corner: f32,
    /// The frame is a window in its room, its edges and shadow drawn in
    /// (a Mac's preview, D-1067): no hairline round it.
    staged: bool,
    label: String,
    on_input: Option<OnInput>,
    /// Where the frame was last drawn (window px), for mapping input.
    shown: Rect,
    /// The pointer's last position (scrolls go where it is).
    mouse: (f32, f32),
}

impl SurfaceView {
    pub fn new() -> Self {
        Self {
            surface: None,
            frame: (0, 0),
            frame_scale: 1.0,
            layer: None,
            dim: false,
            corner: 0.0,
            staged: false,
            label: String::new(),
            on_input: None,
            shown: Rect::default(),
            mouse: (0.0, 0.0),
        }
    }

    /// What it shows, for accessibility ("Preview of Card").
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn on_input(mut self, f: impl FnMut(&SurfaceInput) + 'static) -> Self {
        self.on_input = Some(Box::new(f));
        self
    }

    /// Show `surface` (`None`: nothing).
    pub fn set_surface(&mut self, surface: Option<SurfaceId>) {
        self.surface = surface;
    }

    /// A new frame arrived: its size in pixels and its scale. Call through
    /// `tree.get_mut` (which redraws the view).
    pub fn frame_arrived(&mut self, width: u32, height: u32, scale: f32) {
        self.frame = (width, height);
        self.frame_scale = scale.max(0.1);
    }

    /// Show the native layer `id` (its size in points) instead of the
    /// frames; `None`: the frames again. Call through `tree.get_mut`.
    pub fn set_layer(&mut self, layer: Option<(u32, f32, f32)>) {
        self.layer = layer.map(|(id, w, h)| (id, (w, h)));
    }

    pub fn has_layer(&self) -> bool {
        self.layer.is_some()
    }

    /// The device's screen corners' radius in the frame's points (0 for
    /// square screens): the frame is shown rounded so, scaled with it.
    /// Through `tree.get_mut` (repaints it).
    pub fn set_corner_radius(&mut self, radius: f32) {
        self.corner = radius.max(0.0);
    }

    pub fn corner_radius(&self) -> f32 {
        self.corner
    }

    /// The radius the frame is drawn with in `shown` (window px).
    fn shown_radius(&self, shown: Rect) -> f32 {
        let (fw, _) = self.frame_points();
        if self.corner > 0.0 && fw > 0.0 {
            self.corner * shown.w / fw
        } else {
            3.0
        }
    }

    /// Whether the frame is a window in its room, with its own edges
    /// (D-1067): drawn without the hairline. Through `tree.get_mut`.
    pub fn set_staged(&mut self, staged: bool) {
        self.staged = staged;
    }

    pub fn set_dimmed(&mut self, dim: bool) {
        self.dim = dim;
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    /// The frame's size in points.
    pub fn frame_points(&self) -> (f32, f32) {
        if let Some((_, size)) = self.layer {
            return size;
        }
        (
            self.frame.0 as f32 / self.frame_scale,
            self.frame.1 as f32 / self.frame_scale,
        )
    }

    /// Where the frame goes in `bounds`: its own size in points, centred,
    /// smaller to fit (`MARGIN` in from the edges), never larger. Whole
    /// device pixels.
    pub fn frame_rect(&self, bounds: Rect, scale: f32) -> Rect {
        let (fw, fh) = self.frame_points();
        if fw <= 0.0 || fh <= 0.0 {
            return Rect::default();
        }
        let room = (
            (bounds.w - 2.0 * MARGIN).max(1.0),
            (bounds.h - 2.0 * MARGIN).max(1.0),
        );
        let zoom = (room.0 / fw).min(room.1 / fh).min(1.0);
        let (w, h) = (fw * zoom, fh * zoom);
        let snap = |v: f32| (v * scale).round() / scale;
        Rect::new(
            snap(bounds.x + (bounds.w - w) / 2.0),
            snap(bounds.y + (bounds.h - h) / 2.0),
            snap(w),
            snap(h),
        )
    }

    /// Window px → the frame's points (clamped inside it).
    fn to_frame(&self, pos: (f32, f32)) -> (f32, f32) {
        let r = self.shown;
        let (fw, fh) = self.frame_points();
        if r.w <= 0.0 || r.h <= 0.0 {
            return (0.0, 0.0);
        }
        (
            ((pos.0 - r.x) / r.w * fw).clamp(0.0, fw),
            ((pos.1 - r.y) / r.h * fh).clamp(0.0, fh),
        )
    }

    fn inside(&self, pos: (f32, f32)) -> bool {
        let r = self.shown;
        pos.0 >= r.x && pos.1 >= r.y && pos.0 < r.x + r.w && pos.1 < r.y + r.h
    }

    fn send(&mut self, input: SurfaceInput) {
        if let Some(f) = &mut self.on_input {
            f(&input);
        }
    }
}

impl Default for SurfaceView {
    fn default() -> Self {
        Self::new()
    }
}

fn button(b: MouseButton) -> u8 {
    match b {
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        _ => 0,
    }
}

/// A key's name, as the producer reads it.
fn key_name(key: &Key) -> Option<String> {
    Some(match key {
        Key::Named(n) => match n {
            NamedKey::Enter => "Enter",
            NamedKey::Tab => "Tab",
            NamedKey::Space => "Space",
            NamedKey::Backspace => "Backspace",
            NamedKey::Delete => "Delete",
            NamedKey::Escape => "Escape",
            NamedKey::ArrowLeft => "ArrowLeft",
            NamedKey::ArrowRight => "ArrowRight",
            NamedKey::ArrowUp => "ArrowUp",
            NamedKey::ArrowDown => "ArrowDown",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::PageUp => "PageUp",
            NamedKey::PageDown => "PageDown",
            _ => return None,
        }
        .to_string(),
        Key::Character(c) => c.to_string(),
        _ => return None,
    })
}

impl Widget for SurfaceView {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let r = self.frame_rect(b, cx.scale);
        self.shown = r;
        let shows = r.w > 0.0 && r.h > 0.0 && (self.surface.is_some() || self.layer.is_some());
        if !shows {
            return;
        }
        // A native layer goes over it (the platform's), laid out by its
        // producer in all its room: nothing to draw.
        if self.layer.is_some() {
            return;
        }
        // A hairline around it, then the frame, dimmed while out of date;
        // rounded as the device's screen is.
        let radius = self.shown_radius(r);
        if !self.staged {
            cx.scene.quad(
                Quad::fill(
                    Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0),
                    Color::TRANSPARENT,
                )
                .border(1.0, theme::BORDER.get())
                .rounded(radius + 1.0),
            );
        }
        if let Some(id) = self.surface {
            cx.scene
                .surface(id, r, if self.dim { 0.5 } else { 1.0 }, radius);
        }
    }

    fn native_layer(&self, frame: Rect, scale: f32) -> Option<NativeLayer> {
        let (id, size) = self.layer?;
        let rect = self.frame_rect(frame, scale);
        (rect.w > 0.0 && rect.h > 0.0).then_some(NativeLayer {
            id,
            rect,
            size,
            opacity: if self.dim { 0.5 } else { 1.0 },
            corner_radius: self.corner,
        })
    }

    fn overdraw(&self) -> f32 {
        0.0
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        Some(self.shown)
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                button: b,
                click_count,
            } if self.inside(*pos) => {
                cx.request_focus();
                let (x, y) = self.to_frame(*pos);
                self.send(SurfaceInput::MouseDown {
                    x,
                    y,
                    button: button(*b),
                    clicks: *click_count,
                });
                true
            }
            Event::MouseUp { pos, button: b } => {
                let (x, y) = self.to_frame(*pos);
                self.send(SurfaceInput::MouseUp {
                    x,
                    y,
                    button: button(*b),
                });
                true
            }
            Event::MouseDragged { pos } => {
                let (x, y) = self.to_frame(*pos);
                self.send(SurfaceInput::MouseDragged { x, y });
                true
            }
            Event::MouseMoved { pos } if self.inside(*pos) => {
                self.mouse = *pos;
                let (x, y) = self.to_frame(*pos);
                self.send(SurfaceInput::MouseMoved { x, y });
                true
            }
            Event::MouseExited => {
                self.send(SurfaceInput::MouseExited);
                false
            }
            Event::Scroll { dx, dy, precise } => {
                let (x, y) = self.to_frame(self.mouse);
                self.send(SurfaceInput::Scroll {
                    x,
                    y,
                    dx: *dx,
                    dy: *dy,
                    precise: *precise,
                });
                true
            }
            Event::KeyDown(k) => {
                let m = cx.modifiers();
                // ⌘ keys stay the IDE's.
                if m.super_key() {
                    return false;
                }
                let Some(key) = key_name(&k.logical_key) else {
                    return false;
                };
                let modifiers = u8::from(m.shift_key())
                    | u8::from(m.control_key()) << 1
                    | u8::from(m.alt_key()) << 2;
                self.send(SurfaceInput::Key {
                    key,
                    text: k.text.as_ref().map(|t| t.to_string()),
                    modifiers,
                });
                true
            }
            Event::Ime(Ime::Commit(text)) => {
                self.send(SurfaceInput::Text(text.clone()));
                true
            }
            Event::FocusGained => {
                self.send(SurfaceInput::Focus(true));
                false
            }
            Event::FocusLost => {
                self.send(SurfaceInput::Focus(false));
                false
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(self.label.as_str());
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_show_at_their_size_or_smaller_centred() {
        let mut v = SurfaceView::new();
        v.frame_arrived(780, 400, 2.0);
        assert_eq!(v.frame_points(), (390.0, 200.0));
        // Room enough: its own size, centred.
        let r = v.frame_rect(Rect::new(0.0, 0.0, 600.0, 400.0), 2.0);
        assert_eq!(r, Rect::new(105.0, 100.0, 390.0, 200.0));
        // Too narrow: smaller, aspect kept.
        let r = v.frame_rect(Rect::new(0.0, 0.0, 195.0 + 2.0 * MARGIN, 400.0), 2.0);
        assert!(
            (r.w - 195.0).abs() < 0.6 && (r.h - 100.0).abs() < 0.6,
            "{r:?}"
        );
        // Input maps back into the frame's points.
        v.shown = Rect::new(10.0, 20.0, 195.0, 100.0);
        assert_eq!(v.to_frame((10.0 + 97.5, 20.0 + 50.0)), (195.0, 100.0));
        assert!(!v.inside((9.0, 20.0)));
    }

    #[test]
    fn a_native_layer_goes_where_the_frame_would() {
        let mut v = SurfaceView::new();
        let bounds = Rect::new(0.0, 0.0, 600.0, 400.0);
        assert_eq!(v.native_layer(bounds, 2.0), None);
        v.set_layer(Some((7, 390.0, 200.0)));
        v.set_dimmed(true);
        assert_eq!(
            v.native_layer(bounds, 2.0),
            Some(NativeLayer {
                id: 7,
                rect: Rect::new(105.0, 100.0, 390.0, 200.0),
                size: (390.0, 200.0),
                opacity: 0.5,
                corner_radius: 0.0,
            })
        );
        // A device's rounded screen (D-393): the layer in its own points,
        // a frame scaled with it (half size: half the radius).
        v.set_corner_radius(62.0);
        assert_eq!(v.native_layer(bounds, 2.0).unwrap().corner_radius, 62.0);
        let half = Rect::new(0.0, 0.0, 195.0, 100.0);
        assert_eq!(v.shown_radius(half), 31.0);
        v.set_corner_radius(0.0);
        assert_eq!(v.shown_radius(half), 3.0, "square screens: the frame's own");
        // Input maps by its size.
        assert_eq!(v.frame_points(), (390.0, 200.0));
        v.set_layer(None);
        assert_eq!(v.native_layer(bounds, 2.0), None);
    }

    #[test]
    fn keys_have_names() {
        assert_eq!(
            key_name(&Key::Named(NamedKey::Enter)).as_deref(),
            Some("Enter")
        );
        assert_eq!(key_name(&Key::Character("a".into())).as_deref(), Some("a"));
        assert_eq!(key_name(&Key::Named(NamedKey::F1)), None);
    }
}
