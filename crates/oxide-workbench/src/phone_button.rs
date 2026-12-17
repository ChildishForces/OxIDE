//! The title bar's phone button (D-1797498707): how the mobile companion
//! (ADR 0026) stands, at a glance, left of the run widget while Settings ▸
//! Tools ▸ Mobile Devices is on. A phone with a dot: filled green while a
//! phone is connected, a ring while it listens for one, amber (the phone
//! dimmed) when it should listen and doesn't. The tooltip says which phone,
//! or why not; a click opens the devices.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// How the companion stands while it's turned on in Settings.
#[derive(Clone, Debug, PartialEq)]
pub enum PhoneStatus {
    Starting,
    /// Listening, no phone connected; whether any is paired.
    Waiting {
        paired: bool,
    },
    /// The connected phones' names, in order.
    Connected(Vec<String>),
    /// Not listening though it's on: why, as a sentence.
    Stopped(String),
}

impl PhoneStatus {
    /// The tooltip, and what a screen reader says.
    pub fn text(&self) -> String {
        match self {
            Self::Starting => "Starting to listen for phones…".into(),
            Self::Waiting { paired: true } => "No phone connected".into(),
            Self::Waiting { paired: false } => "No phone paired".into(),
            Self::Connected(names) => match names.as_slice() {
                [a] => format!("{a} is connected"),
                [a, b] => format!("{a} and {b} are connected"),
                n => format!("{} phones are connected", n.len()),
            },
            Self::Stopped(why) => why.clone(),
        }
    }

    /// The one `OXIDE_SNAPSHOT_PHONE` names, for snapshots and the
    /// documentation's screenshots, which never listen.
    pub fn stand_in(name: &str) -> Option<Self> {
        Some(match name {
            "connected" => Self::Connected(vec!["My iPhone".into()]),
            "waiting" => Self::Waiting { paired: true },
            "stopped" => Self::Stopped("Turned off: no phone connected for a while.".into()),
            _ => return None,
        })
    }
}

/// The dot's diameter, and the gap to the phone.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 1.5;
/// The phone's left and right edges and its bottom in its 16 px icon.
const PHONE: (f32, f32, f32) = (3.5, 12.5, 15.0);

pub struct PhoneButton {
    status: PhoneStatus,
    hover: bool,
    pressed: bool,
    clicked: Rc<Cell<bool>>,
}

impl PhoneButton {
    pub fn new(clicked: Rc<Cell<bool>>) -> Self {
        Self {
            status: PhoneStatus::Starting,
            hover: false,
            pressed: false,
            clicked,
        }
    }

    pub fn status(&self) -> &PhoneStatus {
        &self.status
    }

    /// Show this (reach it through `tree.get_mut`, which repaints it).
    pub fn set_status(&mut self, status: PhoneStatus) {
        self.status = status;
    }
}

impl Widget for PhoneButton {
    /// As the run widget's buttons beside it.
    fn style(&self) -> Style {
        let s = theme::metrics().run_widget;
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(s),
                height: Dimension::length(s),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.status.text())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let m = theme::metrics();
        let fill = if self.pressed {
            Some(theme::PRESSED)
        } else if self.hover {
            Some(theme::ICON_HOVER)
        } else {
            None
        };
        if let Some(fill) = fill {
            cx.scene
                .quad(Quad::fill(b, fill.get()).rounded(m.toolbar_radius));
        }
        let snap = |v: f32| (v * s).round() / s;
        let size = m.toolbar_icon;
        let k = size / 16.0;
        // The phone and its dot, centered together.
        let w = (PHONE.1 - PHONE.0) * k + DOT_GAP + DOT;
        let x = snap(b.x + (b.w - w) / 2.0 - PHONE.0 * k);
        let y = snap(b.y + (b.h - size) / 2.0);
        let stopped = matches!(self.status, PhoneStatus::Stopped(_));
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::phone(),
            (x, y),
            size,
            if stopped { 0.5 } else { 1.0 },
        );
        let dot = Rect::new(
            snap(x + PHONE.1 * k + DOT_GAP),
            snap(y + PHONE.2 * k - DOT),
            DOT,
            DOT,
        );
        let filled = |c: theme::Token| Quad::fill(dot, c.get());
        let quad = match self.status {
            PhoneStatus::Connected(_) => filled(theme::SUCCESS),
            PhoneStatus::Stopped(_) => filled(theme::WARNING),
            PhoneStatus::Waiting { .. } | PhoneStatus::Starting => {
                Quad::fill(dot, Color::TRANSPARENT).border(1.0, theme::TEXT_MUTED.get())
            }
        };
        cx.scene.quad(quad.rounded(DOT / 2.0));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                if !self.hover {
                    self.pressed = false;
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.pressed = true;
                self.clicked.set(true);
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } => {
                self.pressed = false;
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { .. } | Event::MouseMoved { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node
            .set_label(format!("Mobile devices: {}", self.status.text()));
        cx.node.set_has_popup(accesskit::HasPopup::Dialog);
    }

    oxide_ui::impl_as_any!();
}
