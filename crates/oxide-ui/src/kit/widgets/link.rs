//! A link (D-239): text in the link colour, an optional icon before it,
//! a pointing hand over it, and a click callback; as IntelliJ's hyperlinks
//! in empty states and hints ("run configuration", "Debugging code").
//! Made `focusable`, Tab reaches it and Return or Space follows it, with
//! the focus ring around it (D-276); assistive technology can follow any
//! link (its Click action).

use oxide_render::{Color, Icon, Rect, ShapedLine, TextStyle};
use taffy::Style;
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use crate::kit::widgets::basic::{Callback, ui_style};
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

/// IntelliJ's link blue.
pub const LINK: crate::theme::Token = theme::LINK;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 4.0;
/// The focus ring's distance outside the text.
const RING: f32 = 2.0;

pub struct Link {
    text: String,
    icon: Option<Icon>,
    style: TextStyle,
    on_click: Option<Callback>,
    shaped: Option<(f32, ShapedLine)>,
    focusable: bool,
    focus: crate::kit::focus::FocusBorder,
}

impl Link {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: crate::i18n::tr_owned(text.into()),
            icon: None,
            style: ui_style(theme::UI_FONT_SIZE),
            on_click: None,
            shaped: None,
            focusable: false,
            focus: Default::default(),
        }
    }

    /// Reached by Tab and followed by Return or Space, as a link standing
    /// for a control (a plugin's Homepage).
    pub fn focusable(mut self) -> Self {
        self.focusable = true;
        self
    }

    fn click(&mut self, cx: &mut EventCx) {
        if let Some(f) = &mut self.on_click {
            f(cx);
        }
    }

    /// Room around the text for the focus ring, inside the bounds
    /// (D-276): the ring's width and a pixel's gap; none unless focusable.
    fn pad(&self) -> f32 {
        if self.focusable { RING + 1.0 } else { 0.0 }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// An icon before the text (a help mark).
    pub fn icon(mut self, icon: &Icon) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    pub fn on_click(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    fn lead(&self) -> f32 {
        if self.icon.is_some() {
            ICON + ICON_GAP
        } else {
            0.0
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> ShapedLine {
        if self.shaped.as_ref().is_none_or(|(s, _)| *s != scale) {
            let line = text.shape_line(&self.text, &[], LINK.get(), &self.style, scale);
            self.shaped = Some((scale, line));
        }
        self.shaped.as_ref().unwrap().1.clone()
    }
}

impl Widget for Link {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
        // The UI font may have changed with it (D-591).
        if theme::is_ui_font(&self.style.family) {
            self.style.family = theme::ui_font().into();
        }
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn accepts_focus(&self) -> bool {
        self.focusable
    }

    /// Return follows a focused link.
    fn perform(&mut self, cx: &mut EventCx, action: &crate::kit::Action) -> bool {
        if self.focusable && *action == crate::kit::actions::INSERT_NEWLINE {
            self.click(cx);
            return true;
        }
        false
    }

    fn validate(&self, action: &crate::kit::Action) -> bool {
        self.focusable && *action == crate::kit::actions::INSERT_NEWLINE
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let line = self.shaped(cx.text, cx.scale);
        let pad = 2.0 * self.pad();
        (
            self.lead() + line.width / cx.scale + pad,
            (line.height / cx.scale).max(if self.icon.is_some() { ICON } else { 0.0 }) + pad,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let outer = cx.bounds();
        let p = self.pad();
        let b = Rect::new(
            outer.x + p,
            outer.y + p,
            outer.w - 2.0 * p,
            outer.h - 2.0 * p,
        );
        let s = cx.scale;
        let line = self.shaped(cx.text, s);
        if let Some(icon) = &self.icon {
            let y = b.y + (b.h - ICON) / 2.0;
            cx.text.paint_icon(cx.scene, icon, (b.x, y), ICON, 1.0);
        }
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &line, (b.x + self.lead(), y));
        if self.focusable {
            // Nothing at rest: a link has no border.
            self.focus.draw(cx, outer, 3.0, Color::TRANSPARENT);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Pointer);
                }
                true
            }
            Event::MouseExited => {
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { .. } => {
                self.click(cx);
                true
            }
            Event::MouseUp { .. } => true,
            // Space is unmapped, so it arrives raw. A shortcut with Space
            // that nothing handled (Ctrl+Space with no editor) comes back
            // raw too, and isn't a press of the link. Held down, it's
            // followed once (the rest taken, so they go nowhere else).
            Event::KeyDown(k)
                if self.focusable
                    && matches!(k.logical_key, Key::Named(NamedKey::Space))
                    && cx.modifiers().is_empty() =>
            {
                if !k.repeat {
                    self.click(cx);
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.text.as_str());
        cx.node.add_action(accesskit::Action::Click);
        if self.focusable {
            cx.node.add_action(accesskit::Action::Focus);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        if action != accesskit::Action::Click {
            return false;
        }
        self.click(cx);
        true
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::widgets::Panel;
    use crate::kit::{WidgetTree, actions};

    /// A focusable link takes the focus and Return follows it; any link
    /// follows assistive technology's Click; a plain one isn't focusable.
    #[test]
    fn a_link_is_followed_from_the_keyboard_and_assistive_technology() {
        let clicks = Rc::new(Cell::new(0));
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let c = clicks.clone();
        let id = tree.add_child(
            root,
            Link::new("Homepage")
                .focusable()
                .on_click(move |_| c.set(c.get() + 1)),
        );
        let plain = tree.add_child(root, Link::new("Docs"));
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((400.0, 100.0), 2.0, &mut ts);
        tree.set_focus(Some(id));
        assert_eq!(tree.focused(), Some(id));
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(clicks.get(), 1);
        tree.accessibility_action(&accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: accesskit::NodeId(id.index as u64),
            data: None,
        });
        assert_eq!(clicks.get(), 2);
        tree.set_focus(Some(plain));
        assert_ne!(tree.focused(), Some(plain));
    }
}
