//! The title bar's gear (D-327), OpenIDEA's "IDE and Project Settings"
//! (IntelliJ's main toolbar gear): at the title bar's right end, after the
//! run widget; a click opens its menu under it: Settings…, Theme ▸ (the
//! themes, Appearance…), Keymap ▸ (the keymaps, Configure Keymap…), View
//! Mode ▸ (Full Screen).

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// What the menu's rows do (its ids).
pub const SETTINGS: usize = 0;
pub const APPEARANCE: usize = 1;
pub const CONFIGURE_KEYMAP: usize = 2;
pub const FULL_SCREEN: usize = 3;
/// The one theme and keymap there are: chosen already.
pub const THEME_DARK: usize = 4;
pub const KEYMAP_MACOS: usize = 5;

/// From the title bar's right edge (as the run widget was), and the gap
/// to the run widget (OpenIDEA's 12 px).
pub const RIGHT: f32 = 10.0;
pub const GAP: f32 = 12.0;

/// The button's side: the toolbar's (30 px, 26 compact).
pub fn size() -> f32 {
    theme::metrics().run_widget
}

pub struct Gear {
    hover: bool,
    pressed: bool,
    /// Its menu is open: it looks hovered.
    pub open: bool,
    clicked: Rc<Cell<Option<Rect>>>,
}

impl Gear {
    pub fn new(clicked: Rc<Cell<Option<Rect>>>) -> Self {
        Self {
            hover: false,
            pressed: false,
            open: false,
            clicked,
        }
    }
}

impl Widget for Gear {
    fn style(&self) -> Style {
        let s = size();
        Style {
            position: Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::auto(),
                right: LengthPercentageAuto::length(RIGHT),
                top: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(s),
                height: Dimension::length(s),
            },
            align_self: Some(oxide_ui::kit::taffy::AlignItems::CENTER),
            ..Default::default()
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some("IDE and Project Settings".into())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let fill = if self.pressed {
            Some(0x29)
        } else if self.hover || self.open {
            Some(0x17)
        } else {
            None
        };
        if let Some(a) = fill {
            cx.scene.quad(
                Quad::fill(b, Color::rgba(1.0, 1.0, 1.0, a as f32 / 255.0))
                    .rounded(theme::metrics().toolbar_radius),
            );
        }
        let icon = theme::metrics().toolbar_icon;
        let x = ((b.x + (b.w - icon) / 2.0) * s).round() / s;
        let y = ((b.y + (b.h - icon) / 2.0) * s).round() / s;
        // OpenIDEA's `--fg-secondary`: a little under the icons' grey.
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::general_settings(),
            (x, y),
            icon,
            if self.hover || self.open { 1.0 } else { 0.8 },
        );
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
                self.clicked.set(Some(cx.bounds()));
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
        cx.node.set_label("IDE and Project Settings");
        cx.node.set_has_popup(accesskit::HasPopup::Menu);
    }

    oxide_ui::impl_as_any!();
}
