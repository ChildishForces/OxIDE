//! A tool-window stripe button: an icon (or a short label) in a rounded square,
//! highlighted while its tool window is shown. Clicking sends the tool
//! window's toggle action along the responder chain.

use oxide_render::{Icon, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// A button's icon (or label) while the window is in the background, as
/// RustRover's (D-249: measured 0.52–0.60 of the focused contrast).
const INACTIVE_OPACITY: f32 = 0.55;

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
    /// In the right stripe: its highlight's insets are mirrored (D-188).
    right: bool,
    /// A count over its icon (unread notifications, D-326).
    badge: Option<String>,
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
            right: false,
            badge: None,
        }
    }

    /// In the right stripe.
    /// On the right stripe or not (moved there, D-241); repaint after.
    /// Show `count` over the icon (OpenIDEA's badge; "99+" past 99), or
    /// nothing for 0. Whether it changed (repaint then).
    pub fn set_badge(&mut self, count: usize) -> bool {
        let badge = match count {
            0 => None,
            n if n > 99 => Some("99+".to_string()),
            n => Some(n.to_string()),
        };
        std::mem::replace(&mut self.badge, badge.clone()) != badge
    }

    pub fn set_right(&mut self, right: bool) {
        self.right = right;
    }

    pub fn right(mut self, right: bool) -> Self {
        self.right = right;
        self
    }

    /// The highlight in `b`: IntelliJ's button less its icon padding, on
    /// the islands' side of the stripe (D-188).
    fn highlight(&self, b: Rect) -> Rect {
        let (top, left, bottom, right) = theme::metrics().stripe_inset;
        let (left, right) = if self.right {
            (right, left)
        } else {
            (left, right)
        };
        Rect::new(
            b.x + left,
            b.y + top,
            b.w - left - right,
            b.h - top - bottom,
        )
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
    /// IntelliJ's larger stripe tooltip, beside the button (D-240).
    fn rail_tooltip(&self) -> bool {
        true
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(match &self.keys {
            Some(k) => format!("{}  {k}", self.title),
            None => self.title.clone(),
        })
    }

    fn style(&self) -> Style {
        // IntelliJ's `StripeToolbar.Button.size` (D-188).
        let (w, h) = theme::metrics().stripe_button;
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = self.highlight(cx.bounds());
        // Dimmed while the window is in the background (D-249).
        let opacity = if cx.is_window_focused() {
            1.0
        } else {
            INACTIVE_OPACITY
        };
        let m = theme::metrics();
        let bg = if self.selected {
            Some(oxide_ui::theme::STRIPE_SELECTED)
        } else if cx.is_hovered() {
            Some(oxide_ui::theme::STRIPE_HOVER)
        } else {
            None
        };
        if let Some(bg) = bg {
            // The highlight dims with the icon (D-249).
            let bg = bg.get();
            let bg = bg.with_alpha(bg.a * opacity);
            cx.scene.quad(Quad::fill(b, bg).rounded(m.stripe_radius));
        }
        let s = cx.scale;
        if let Some(icon) = &self.icon {
            // IntelliJ's stripe icon size (20, compact 16), centred on
            // device pixels.
            let size = m.stripe_icon.min(b.w);
            let x = ((b.x + (b.w - size) / 2.0) * s).round() / s;
            let y = ((b.y + (b.h - size) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), size, opacity);
            // OpenIDEA's badge: 13 px tall, `#40434a`, 9 px semibold
            // `#d1d3d9`, 10 px in from the icon's left, 5 px above it.
            if let Some(text) = &self.badge {
                let style = oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(9.0)
                };
                let l =
                    cx.text
                        .shape_line(text, &[], oxide_ui::theme::UI_TEXT_LABEL.get(), &style, s);
                let w = (l.width / s + 6.0).max(13.0);
                // Over the icon: a layer draws its quads before its icons.
                cx.scene.push_layer();
                let r = oxide_render::Rect::new(x + 10.0, (y - 5.0).max(b.y), w, 13.0);
                cx.scene.quad(
                    Quad::fill(r, oxide_ui::theme::STRIPE_BADGE.with_alpha(opacity)).rounded(6.5),
                );
                cx.text.paint_line(
                    cx.scene,
                    &l,
                    (
                        ((r.x + (r.w - l.width / s) / 2.0) * s).round() / s,
                        ((r.y + (r.h - l.height / s) / 2.0) * s).round() / s,
                    ),
                );
            }
            return;
        }
        let color = if self.selected {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let color = color.get();
        let color = color.with_alpha(color.a * opacity);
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
