//! A split button (D-392), as JetBrains Air's New Session: an outlined,
//! rounded box holding the action (an icon and a title) and, past a thin
//! divider, a ▾ that opens a menu of alternatives. Hovering changes
//! nothing: it's an outlined control on its panel, like a field, and a
//! hover fill read as a selected row there. Not focusable (a toolbar
//! control); assistive technology sees two buttons.

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use taffy::Style;

use super::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, MouseButton, Widget};
use crate::theme;

const H: f32 = 28.0;
/// Inside the outline: the action's padding, the icon, the gap after it.
const PAD: f32 = 8.0;
const ICON: f32 = 16.0;
const GAP: f32 = 6.0;
/// The ▾ part: its width (the divider at its left edge) and icon.
const MENU_W: f32 = 24.0;
const CHEVRON: f32 = 12.0;

/// What a click hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitPart {
    Action,
    Menu,
}

pub type SplitCallback = Box<dyn FnMut(&mut EventCx, SplitPart)>;

pub struct SplitButton {
    icon: Option<Icon>,
    title: String,
    /// The ▾'s name (accessibility, its tooltip).
    menu_title: String,
    on_click: Option<SplitCallback>,
    shaped: Option<(f32, Color, ShapedLine)>,
}

impl SplitButton {
    pub fn new(icon: Option<Icon>, title: impl Into<String>) -> Self {
        Self {
            icon,
            title: title.into(),
            menu_title: "More".into(),
            on_click: None,
            shaped: None,
        }
    }

    /// The ▾'s name, e.g. "Choose the agent".
    pub fn menu_titled(mut self, title: impl Into<String>) -> Self {
        self.menu_title = title.into();
        self
    }

    /// Called with the part clicked: the action, or the ▾ (show the
    /// menu under the button's frame).
    pub fn on_click(mut self, f: impl FnMut(&mut EventCx, SplitPart) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// A new icon (through `tree.get_mut`, which repaints it).
    pub fn set_icon(&mut self, icon: Option<Icon>) {
        self.icon = icon;
    }

    /// A new title (through `tree.get_mut`, which measures it again).
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.shaped = None;
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    fn line(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> &ShapedLine {
        let color = theme::UI_TEXT.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(s, c, _)| *s != scale || *c != color)
        {
            let style = ui_style(theme::UI_FONT_SIZE);
            let line = text.shape_line(&self.title, &[], color, &style, scale);
            self.shaped = Some((scale, color, line));
        }
        &self.shaped.as_ref().unwrap().2
    }

    /// The ▾ part of `b`.
    fn menu_rect(b: Rect) -> Rect {
        Rect::new(b.x + b.w - MENU_W, b.y, MENU_W, b.h)
    }
}

impl Widget for SplitButton {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: taffy::Dimension::auto(),
                height: taffy::Dimension::length(H),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let icon = if self.icon.is_some() { ICON + GAP } else { 0.0 };
        let text = self.line(cx.text, cx.scale).width / cx.scale;
        (PAD + icon + text + PAD + MENU_W, H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let edge = theme::POPUP_BORDER.get();
        cx.scene.quad(
            Quad::fill(b, Color::TRANSPARENT)
                .rounded(5.0)
                .border(1.0, edge),
        );
        // The divider: 1 device px, 16 px tall, centred.
        let m = Self::menu_rect(b);
        let dx = (m.x * s).round() / s;
        cx.scene.quad(Quad::fill(
            Rect::new(dx, b.y + (b.h - 16.0) / 2.0, 1.0 / s, 16.0),
            edge,
        ));
        let mut x = b.x + PAD;
        if let Some(icon) = &self.icon {
            let y = ((b.y + (b.h - ICON) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), ICON, 1.0);
            x += ICON + GAP;
        }
        let line = self.line(cx.text, s).clone();
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &line, (x, y));
        let cy = ((m.y + (m.h - CHEVRON) / 2.0) * s).round() / s;
        let cx_ = ((m.x + (m.w - CHEVRON) / 2.0) * s).round() / s;
        cx.text.paint_icon(
            cx.scene,
            crate::icons::chevron_down(),
            (cx_, cy),
            CHEVRON,
            0.8,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let part = if pos.0 >= Self::menu_rect(cx.bounds()).x {
                    SplitPart::Menu
                } else {
                    SplitPart::Action
                };
                if let Some(f) = &mut self.on_click {
                    f(cx, part);
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.title.clone());
        let b = cx.bounds;
        let m = Self::menu_rect(b);
        for (k, (label, r)) in [
            (self.title.clone(), Rect::new(b.x, b.y, b.w - MENU_W, b.h)),
            (self.menu_title.clone(), m),
        ]
        .into_iter()
        .enumerate()
        {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            n.set_label(label);
            n.set_bounds(cx.rect(r));
            n.add_action(accesskit::Action::Click);
            if k == 1 {
                n.set_has_popup(accesskit::HasPopup::Menu);
            }
            cx.add_virtual_child(k as u32, n);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        if action != accesskit::Action::Click {
            return false;
        }
        let part = match virtual_child {
            Some(1) => SplitPart::Menu,
            _ => SplitPart::Action,
        };
        if let Some(f) = &mut self.on_click {
            f(cx, part);
        }
        true
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;

    /// A click on the action and one on the ▾ say which they hit;
    /// hovering repaints nothing.
    #[test]
    fn parts_are_told_apart_and_hover_changes_nothing() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let hits = Rc::new(RefCell::new(Vec::new()));
        let h = hits.clone();
        let id = tree.add_child(
            root,
            SplitButton::new(None, "New Session").on_click(move |_, p| h.borrow_mut().push(p)),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 100.0), 1.0, &mut text);
        let f = tree.frame(id);
        assert!(f.w > MENU_W + 2.0 * PAD && f.h == H, "{f:?}");
        tree.mouse_down((f.x + 10.0, f.y + 10.0), MouseButton::Left, 1);
        tree.mouse_up((f.x + 10.0, f.y + 10.0), MouseButton::Left);
        tree.mouse_down((f.x + f.w - 8.0, f.y + 10.0), MouseButton::Left, 1);
        tree.mouse_up((f.x + f.w - 8.0, f.y + 10.0), MouseButton::Left);
        assert_eq!(*hits.borrow(), [SplitPart::Action, SplitPart::Menu]);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        tree.mouse_moved((f.x + 10.0, f.y + 10.0));
        tree.mouse_moved((f.x + 20.0, f.y + 12.0));
        assert_eq!(
            tree.paint(&mut scene, &mut text),
            Some(vec![]),
            "no hover repaint"
        );
    }
}
