//! A link (D-239): text in the link colour, an optional icon before it,
//! a pointing hand over it, and a click callback; as IntelliJ's hyperlinks
//! in empty states and hints ("run configuration", "Debugging code").

use oxide_render::{Icon, ShapedLine, TextStyle};
use taffy::Style;
use winit::window::CursorIcon;

use crate::kit::widgets::basic::{Callback, ui_style};
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

/// IntelliJ's link blue.
pub const LINK: crate::theme::Token = theme::LINK;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 4.0;

pub struct Link {
    text: String,
    icon: Option<Icon>,
    style: TextStyle,
    on_click: Option<Callback>,
    shaped: Option<(f32, ShapedLine)>,
}

impl Link {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: crate::i18n::tr_owned(text.into()),
            icon: None,
            style: ui_style(theme::UI_FONT_SIZE),
            on_click: None,
            shaped: None,
        }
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

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let line = self.shaped(cx.text, cx.scale);
        (
            self.lead() + line.width / cx.scale,
            (line.height / cx.scale).max(if self.icon.is_some() { ICON } else { 0.0 }),
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let line = self.shaped(cx.text, s);
        if let Some(icon) = &self.icon {
            let y = b.y + (b.h - ICON) / 2.0;
            cx.text.paint_icon(cx.scene, icon, (b.x, y), ICON, 1.0);
        }
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &line, (b.x + self.lead(), y));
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
                if let Some(f) = &mut self.on_click {
                    f(cx);
                }
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.text.as_str());
        cx.node.add_action(accesskit::Action::Click);
    }

    crate::impl_as_any!();
}
