//! A row of icon buttons (IntelliJ's toolbars: a tool window's, or a
//! list's add, remove, move up and down): 16 px icons on 26 px buttons, a
//! hover fill, tooltips with each button's name, and disabled buttons
//! dimmed. A click calls `on_click` with the button's index.

use oxide_render::{Color, Icon, Quad, Rect};
use taffy::{Dimension, Style};

use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};

/// Called with the clicked button's index.
pub type OnClick = Box<dyn FnMut(&mut EventCx, usize)>;

const BTN: f32 = 26.0;
const GAP: f32 = 2.0;

pub struct IconBar {
    /// Icon, name (the tooltip), enabled.
    buttons: Vec<(Icon, String, bool)>,
    hover: Option<usize>,
    on_click: Option<OnClick>,
    /// Where it was drawn (window px), for tooltips.
    bounds: Rect,
}

impl IconBar {
    pub fn new(buttons: Vec<(Icon, String)>) -> Self {
        Self {
            buttons: buttons.into_iter().map(|(i, n)| (i, n, true)).collect(),
            hover: None,
            on_click: None,
            bounds: Rect::default(),
        }
    }

    pub fn on_click(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// Enable or disable button `i`; returns its rect if that changed
    /// (repaint it).
    pub fn set_enabled(&mut self, i: usize, enabled: bool) -> Option<Rect> {
        let b = self.buttons.get_mut(i)?;
        if b.2 == enabled {
            return None;
        }
        b.2 = enabled;
        Some(self.rect(self.bounds, i))
    }

    fn rect(&self, b: Rect, i: usize) -> Rect {
        Rect::new(
            b.x + i as f32 * (BTN + GAP),
            b.y + (b.h - BTN) / 2.0,
            BTN,
            BTN,
        )
    }

    fn at(&self, b: Rect, pos: (f32, f32)) -> Option<usize> {
        (0..self.buttons.len()).find(|&i| {
            let r = self.rect(b, i);
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        })
    }
}

impl Widget for IconBar {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(BTN + 2.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let n = self.buttons.len() as f32;
        ((n * (BTN + GAP) - GAP).max(0.0), BTN + 2.0)
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        self.at(self.bounds, pos).map(|i| self.buttons[i].1.clone())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        for (i, (icon, _, enabled)) in self.buttons.iter().enumerate() {
            let r = self.rect(b, i);
            if *enabled && self.hover == Some(i) {
                cx.scene
                    .quad(Quad::fill(r, Color::rgba(1.0, 1.0, 1.0, 0.08)).rounded(4.0));
            }
            let opacity = if *enabled { 1.0 } else { 0.35 };
            cx.text.paint_icon(
                cx.scene,
                icon,
                (r.x + (r.w - 16.0) / 2.0, r.y + (r.h - 16.0) / 2.0),
                16.0,
                opacity,
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let h = self.at(b, *pos);
                if h != self.hover {
                    for r in [self.hover, h].into_iter().flatten() {
                        cx.set_needs_display_in(self.rect(b, r));
                    }
                    self.hover = h;
                }
                true
            }
            Event::MouseExited => {
                if let Some(h) = self.hover.take() {
                    cx.set_needs_display_in(self.rect(b, h));
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.at(b, *pos).filter(|&i| self.buttons[i].2)
                    && let Some(f) = &mut self.on_click
                {
                    f(cx, i);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
    }

    crate::impl_as_any!();
}
