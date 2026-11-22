//! A tool-window stripe button: an icon (or a short label) in a rounded square,
//! highlighted while its tool window is shown. Clicking sends the tool
//! window's toggle action along the responder chain.

use oxide_render::{Color, Icon, Quad};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

pub const SIZE: f32 = 28.0;

pub struct StripeButton {
    label: String,
    icon: Option<Icon>,
    title: String,
    action: Action,
    pub selected: bool,
    /// Set before the action goes out, so the toggle knows it was a click.
    clicked: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    /// Its shortcut, as shown in its tooltip (`⌘1`; D-164).
    keys: Option<String>,
}

impl StripeButton {
    pub fn new(label: &str, title: &str, action: Action) -> Self {
        Self {
            label: label.to_string(),
            icon: None,
            title: title.to_string(),
            action,
            selected: false,
            clicked: None,
            keys: None,
        }
    }

    /// The shortcut its tooltip shows (`cmd+1`).
    pub fn keys(mut self, keys: Option<&str>) -> Self {
        self.keys = keys
            .and_then(oxide_ui::kit::Keystroke::parse)
            .map(|k| k.display_mac());
        self
    }

    pub fn on_click(mut self, flag: std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        self.clicked = Some(flag);
        self
    }

    pub fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
        self
    }
}

impl Widget for StripeButton {
    /// Its tool window's name and shortcut, as IntelliJ's (D-164).
    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(match &self.keys {
            Some(k) => format!("{}  {k}", self.title),
            None => self.title.clone(),
        })
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(SIZE),
                height: Dimension::length(SIZE),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let bg = if self.selected {
            Some(Color::hex(0x4e5254))
        } else if cx.is_hovered() {
            Some(Color::hex(0x45494a))
        } else {
            None
        };
        if let Some(bg) = bg {
            cx.scene.quad(Quad::fill(b, bg).rounded(6.0));
        }
        let s = cx.scale;
        if let Some(icon) = &self.icon {
            // At its own size (20 for IntelliJ's stripe icons), centred on
            // device pixels.
            let size = icon.size().0.min(b.w);
            let x = ((b.x + (b.w - size) / 2.0) * s).round() / s;
            let y = ((b.y + (b.h - size) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), size, 1.0);
            return;
        }
        let color = if self.selected {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let line = cx
            .text
            .shape_line(&self.label, &[], color, &ui_style(11.0), s);
        let x = b.x + (b.w - line.width / s) / 2.0;
        let y = b.y + (b.h - line.height / s) / 2.0;
        cx.text
            .paint_line(cx.scene, &line, ((x * s).round() / s, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                if let Some(c) = &self.clicked {
                    c.set(true);
                }
                cx.dispatch_action(self.action.clone());
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.as_str());
        cx.node.set_toggled(if self.selected {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        });
    }

    oxide_ui::impl_as_any!();
}
