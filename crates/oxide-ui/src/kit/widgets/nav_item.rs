//! A sidebar's item (D-399, D-431): an icon and a title, a fill when
//! hovered and a stronger one when it's the page shown. The style guide's
//! and the Documentation window's page lists.

use oxide_render::{Color, Icon, Quad, ShapedLine};
use taffy::{Dimension, Size, Style};
use winit::window::CursorIcon;

use crate::kit::widgets::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

type Click = Box<dyn FnMut(&mut EventCx)>;

pub const NAV_ROW: f32 = 28.0;

/// A page in the sidebar: an icon and a title; a fill when hovered and a
/// stronger one when it's the page shown.
pub struct NavItem {
    title: String,
    icon: &'static Icon,
    selected: bool,
    hover: bool,
    on_click: Click,
    shaped: Option<(f32, Color, ShapedLine)>,
}

impl NavItem {
    pub fn new(
        title: &str,
        icon: &'static Icon,
        on_click: impl FnMut(&mut EventCx) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            icon,
            selected: false,
            hover: false,
            on_click: Box::new(on_click),
            shaped: None,
        }
    }

    /// Show it as the page shown (or not); its title is shaped again
    /// (the selected one is heavier). Whether it changed.
    pub fn set_selected(&mut self, on: bool) -> bool {
        let changed = self.selected != on;
        self.selected = on;
        if changed {
            self.shaped = None;
        }
        changed
    }
}

impl Widget for NavItem {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(NAV_ROW),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, NAV_ROW)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.selected {
            cx.scene
                .quad(Quad::fill(b, theme::LIST_SELECTION.get()).rounded(6.0));
        } else if self.hover {
            cx.scene
                .quad(Quad::fill(b, theme::HOVER_STRONG.get()).rounded(6.0));
        }
        cx.text.paint_icon(
            cx.scene,
            self.icon,
            (b.x + 8.0, b.y + (b.h - 16.0) / 2.0),
            16.0,
            1.0,
        );
        let color = theme::UI_TEXT.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(sc, c, _)| *sc != s || *c != color)
        {
            let mut st = ui_style(13.0);
            if self.selected {
                st.weight = 500.0;
            }
            let line = cx.text.shape_line(&self.title, &[], color, &st, s);
            self.shaped = Some((s, color, line));
        }
        let line = &self.shaped.as_ref().unwrap().2;
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        let line = line.clone();
        cx.text.paint_line(cx.scene, &line, (b.x + 32.0, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if !self.hover {
                    self.hover = true;
                    cx.set_needs_display();
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Pointer);
                }
                true
            }
            Event::MouseExited => {
                self.hover = false;
                cx.set_needs_display();
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { .. } => {
                (self.on_click)(cx);
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.title.as_str());
        if self.selected {
            cx.node.set_selected(true);
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    crate::impl_as_any!();
}
