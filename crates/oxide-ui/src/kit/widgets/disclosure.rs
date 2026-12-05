//! A disclosure header (D-1061): the row that opens and closes a section
//! of an accordion (AppKit's disclosure triangle with its title, SwiftUI's
//! `DisclosureGroup` label): a chevron, a title, and a muted detail cut
//! with "…" to fit (a summary of what's inside). A click, Space or Enter
//! opens or closes it; it says which through `on_toggle`, and the owner
//! shows or hides the section's content (`view::disclosure_section`).

use oxide_render::{Color, Quad, ShapedLine};
use taffy::{Dimension, LengthPercentageAuto, Style};
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

/// Its height.
pub const DISCLOSURE_ROW: f32 = 28.0;
const CHEVRON: f32 = 16.0;
const PAD: f32 = 6.0;
const GAP: f32 = 6.0;
const DETAIL_GAP: f32 = 12.0;

/// `text` shaped whole if it fits `room` (logical px), else cut with "…".
fn fit(
    text: &mut oxide_render::TextSystem,
    s: &str,
    room: f32,
    color: Color,
    style: &oxide_render::TextStyle,
    scale: f32,
) -> ShapedLine {
    let whole = text.shape_line(s, &[], color, style, scale);
    if whole.width / scale <= room {
        whole
    } else {
        super::popup::elide(text, s, room, color, false, style, scale)
    }
}

/// Called with whether it's open now.
pub type DisclosureCallback = Box<dyn FnMut(&mut EventCx, bool)>;

pub struct Disclosure {
    title: String,
    /// Shown, muted, while the title is empty.
    placeholder: String,
    detail: String,
    open: bool,
    hover: bool,
    on_toggle: Option<DisclosureCallback>,
    /// The title and the detail as last shaped: scale, colour, width
    /// (the detail's room), line.
    shaped_title: Option<(f32, Color, f32, ShapedLine)>,
    shaped_detail: Option<(f32, Color, f32, ShapedLine)>,
    focus: crate::kit::focus::FocusBorder,
}

impl Disclosure {
    pub fn new(title: impl Into<String>, open: bool) -> Self {
        Self {
            title: title.into(),
            placeholder: String::new(),
            detail: String::new(),
            open,
            hover: false,
            on_toggle: None,
            shaped_title: None,
            shaped_detail: None,
            focus: Default::default(),
        }
    }

    /// Muted text after the title: what the section holds.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Shown, muted, while the title is empty ("Unnamed step").
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = crate::i18n::tr_owned(text.into());
        self
    }

    pub fn on_toggle(mut self, f: impl FnMut(&mut EventCx, bool) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }

    pub fn set_on_toggle(&mut self, f: impl FnMut(&mut EventCx, bool) + 'static) {
        self.on_toggle = Some(Box::new(f));
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open or closed, without calling `on_toggle` (its owner's change).
    /// Repaint it: the chevron turns.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    /// Repaint it after these.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.shaped_title = None;
    }

    pub fn set_placeholder(&mut self, text: impl Into<String>) {
        self.placeholder = crate::i18n::tr_owned(text.into());
        self.shaped_title = None;
    }

    pub fn set_detail(&mut self, detail: impl Into<String>) {
        self.detail = detail.into();
        self.shaped_detail = None;
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    fn toggle(&mut self, cx: &mut EventCx) {
        self.open = !self.open;
        cx.set_needs_display();
        cx.accessibility_changed();
        let open = self.open;
        if let Some(f) = &mut self.on_toggle {
            f(cx, open);
        }
    }
}

impl Widget for Disclosure {
    fn theme_changed(&mut self) {
        self.shaped_title = None;
        self.shaped_detail = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(DISCLOSURE_ROW),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, DISCLOSURE_ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.hover {
            cx.scene
                .quad(Quad::fill(b, theme::HOVER.get()).rounded(4.0));
        }
        let chevron = if self.open {
            crate::icons::chevron_down()
        } else {
            crate::icons::chevron_right()
        };
        cx.text.paint_icon(
            cx.scene,
            chevron,
            (b.x + PAD, b.y + (b.h - CHEVRON) / 2.0),
            CHEVRON,
            1.0,
        );
        let x = b.x + PAD + CHEVRON + GAP;
        // The title, bold (or the placeholder, muted).
        let (text, color) = if self.title.is_empty() {
            (self.placeholder.as_str(), theme::TEXT_MUTED.get())
        } else {
            (self.title.as_str(), theme::UI_TEXT.get())
        };
        let room = (b.x + b.w - PAD - x).max(0.0);
        if self
            .shaped_title
            .as_ref()
            .is_none_or(|(sc, c, w, _)| *sc != s || *c != color || *w != room)
        {
            let mut st = ui_style(theme::UI_FONT_SIZE);
            st.weight = 600.0;
            let line = fit(cx.text, text, room, color, &st, s);
            self.shaped_title = Some((s, color, room, line));
        }
        let title = self.shaped_title.as_ref().unwrap().3.clone();
        let y = ((b.y + (b.h - title.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &title, (x, y));
        // The detail in what's left.
        let dx = x + title.width / s + DETAIL_GAP;
        let room = b.x + b.w - PAD - dx;
        if !self.detail.is_empty() && room > 24.0 {
            let color = theme::TEXT_MUTED.get();
            if self
                .shaped_detail
                .as_ref()
                .is_none_or(|(sc, c, w, _)| *sc != s || *c != color || *w != room)
            {
                let st = ui_style(theme::UI_FONT_SIZE);
                let line = fit(cx.text, &self.detail, room, color, &st, s);
                self.shaped_detail = Some((s, color, room, line));
            }
            let line = self.shaped_detail.as_ref().unwrap().3.clone();
            let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &line, (dx, y));
        }
        self.focus.draw(cx, b, 4.0, Color::TRANSPARENT);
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
                cx.request_focus();
                true
            }
            Event::MouseUp { pos, .. } => {
                let b = cx.bounds();
                if pos.0 >= b.x && pos.0 < b.x + b.w && pos.1 >= b.y && pos.1 < b.y + b.h {
                    self.toggle(cx);
                }
                true
            }
            Event::KeyDown(k)
                if matches!(
                    k.logical_key,
                    Key::Named(NamedKey::Space) | Key::Named(NamedKey::Enter)
                ) =>
            {
                self.toggle(cx);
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
        cx.node.set_role(accesskit::Role::DisclosureTriangle);
        let label = if self.title.is_empty() {
            &self.placeholder
        } else {
            &self.title
        };
        cx.node.set_label(label.as_str());
        if !self.detail.is_empty() {
            cx.node.set_description(self.detail.as_str());
        }
        cx.node.set_expanded(self.open);
        cx.node.add_action(accesskit::Action::Click);
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        if action == accesskit::Action::Click {
            self.toggle(cx);
            return true;
        }
        false
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A click opens it and says so; another closes it; the owner's
    /// change doesn't call back.
    #[test]
    fn a_click_opens_and_closes_it() {
        let mut tree = WidgetTree::new();
        let said: Rc<RefCell<Vec<bool>>> = Rc::default();
        let s = said.clone();
        let d = tree.add(
            Disclosure::new("Build", false)
                .detail("make release")
                .on_toggle(move |_, open| s.borrow_mut().push(open)),
        );
        tree.set_root(d);
        tree.layout((300.0, 100.0), 1.0, &mut oxide_render::TextSystem::new());
        for _ in 0..2 {
            tree.mouse_down((20.0, 10.0), winit::event::MouseButton::Left, 1);
            tree.mouse_up((20.0, 10.0), winit::event::MouseButton::Left);
        }
        assert_eq!(*said.borrow(), [true, false]);
        tree.get_mut_quiet::<Disclosure>(d).unwrap().set_open(true);
        assert!(tree.get_mut_quiet::<Disclosure>(d).unwrap().is_open());
        assert_eq!(said.borrow().len(), 2);
    }
}
