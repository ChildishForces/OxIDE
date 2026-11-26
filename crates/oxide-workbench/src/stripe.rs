//! A tool-window stripe button: an icon (or a short label) in a rounded square,
//! highlighted while its tool window is shown. Clicking sends the tool
//! window's toggle action along the responder chain; dragging it moves the
//! tool window, as IntelliJ's (D-383): the button reports where it's
//! dragged and dropped, and [`DockPreview`] shows where it would go.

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
    /// Where drags are reported (D-383), where the press was, and whether
    /// it has become a drag.
    drags: Option<Drags>,
    pressed: Option<(f32, f32)>,
    dragging: bool,
}

/// A stripe button's drag (D-383), for the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum StripeDrag {
    /// Dragged to a point (window px): its tool window's action, its icon.
    Move(Action, (f32, f32)),
    /// Let go there.
    Drop(Action, (f32, f32)),
    /// Its window's header dragged (D-395): to a point, and whether it
    /// was let go there. It can land on a stripe, as a button does, or
    /// over the window, where the nearest place takes it.
    Header(Action, (f32, f32), bool),
}

pub type Drags = std::rc::Rc<std::cell::RefCell<Vec<StripeDrag>>>;

/// How far the mouse moves with the button down before it's a drag.
const DRAG_START: f32 = 4.0;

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
            drags: None,
            pressed: None,
            dragging: false,
        }
    }

    /// Report drags to `drags` (D-383).
    pub fn on_drag(mut self, drags: Drags) -> Self {
        self.drags = Some(drags);
        self
    }

    /// Its icon (the drag's picture).
    pub fn icon_ref(&self) -> Option<&Icon> {
        self.icon.as_ref()
    }

    /// Its short label, for a button without an icon.
    pub fn label(&self) -> &str {
        &self.label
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

impl StripeButton {
    fn toggle(&mut self, cx: &mut EventCx) {
        if let Some(c) = &self.clicked {
            c.set(true);
        }
        cx.dispatch_action(self.action.clone());
    }
}

/// What a stripe button's drag would do (D-383), drawn over the window:
/// where its window would dock (a tinted area), where its button would go
/// (a line in the stripe), and the button itself under the pointer. The
/// mouse goes through it.
pub struct DockPreview {
    pub icon: Option<Icon>,
    pub label: String,
    /// The pointer (window px).
    pub at: (f32, f32),
    /// The line where the button would go, and the area it would dock to;
    /// none where it can't go.
    pub slot: Option<Rect>,
    pub area: Option<Rect>,
}

impl Widget for DockPreview {
    fn hit_testable(&self) -> bool {
        false
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let accent = theme::ACCENT.get();
        if let Some(a) = self.area {
            cx.scene.quad(
                Quad::fill(a, accent.with_alpha(0.10))
                    .rounded(theme::metrics().island_radius)
                    .border(1.0, accent.with_alpha(0.6)),
            );
        }
        if let Some(l) = self.slot {
            cx.scene.quad(Quad::fill(l, accent).rounded(1.0));
        }
        // The button, under the pointer.
        let (w, h) = theme::metrics().stripe_button;
        let b = Rect::new(self.at.0 - w / 2.0, self.at.1 - h / 2.0, w, h);
        let m = theme::metrics();
        let inner = Rect::new(b.x + 4.0, b.y + 4.0, b.w - 8.0, b.h - 8.0);
        cx.scene.quad(
            Quad::fill(inner, theme::STRIPE_SELECTED.get().with_alpha(0.85))
                .rounded(m.stripe_radius),
        );
        let s = cx.scale;
        if let Some(icon) = &self.icon {
            let size = m.stripe_icon.min(inner.w);
            let x = ((inner.x + (inner.w - size) / 2.0) * s).round() / s;
            let y = ((inner.y + (inner.h - size) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), size, 0.9);
        } else {
            let line = cx
                .text
                .shape_line(&self.label, &[], theme::TEXT.get(), &ui_style(11.0), s);
            let x = inner.x + (inner.w - line.width / s) / 2.0;
            let y = inner.y + (inner.h - line.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &line, (x, y));
        }
    }

    oxide_ui::impl_as_any!();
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
            // A click toggles its window on release; a drag moves the
            // window instead (D-383).
            Event::MouseDown { pos, .. } => {
                self.pressed = Some(*pos);
                self.dragging = false;
                if self.drags.is_none() {
                    self.toggle(cx);
                }
                true
            }
            Event::MouseDragged { pos } => {
                let (Some(start), Some(drags)) = (self.pressed, &self.drags) else {
                    return true;
                };
                if !self.dragging
                    && ((pos.0 - start.0).powi(2) + (pos.1 - start.1).powi(2)).sqrt() >= DRAG_START
                {
                    self.dragging = true;
                }
                if self.dragging {
                    drags
                        .borrow_mut()
                        .push(StripeDrag::Move(self.action.clone(), *pos));
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                let was = self.pressed.take();
                if self.drags.is_none() || was.is_none() {
                    return true;
                }
                if std::mem::take(&mut self.dragging) {
                    if let Some(d) = &self.drags {
                        d.borrow_mut()
                            .push(StripeDrag::Drop(self.action.clone(), *pos));
                    }
                    cx.set_needs_display();
                } else {
                    self.toggle(cx);
                }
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
