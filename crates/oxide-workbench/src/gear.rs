//! The title bar's gear (D-327), OpenIDEA's "IDE and Project Settings"
//! (IntelliJ's main toolbar gear): at the title bar's right end, after the
//! run widget; a click opens its menu under it: Settings…, Theme ▸ (the
//! themes, D-339; Appearance…), Keymap ▸ (the keymaps, Configure Keymap…), View
//! Mode ▸ (Full Screen).

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// What the menu's rows do (its ids).
pub const SETTINGS: usize = 0;
pub const APPEARANCE: usize = 1;
pub const CONFIGURE_KEYMAP: usize = 2;
pub const FULL_SCREEN: usize = 3;
/// The keymaps (S19): this plus their index in
/// `keymap_page::preset_names` (0: the built-in one).
pub const KEYMAP_PRESET: usize = 50;
/// The themes (D-339): this plus their index in `themes::all()`.
pub const THEME: usize = 100;

/// The gap to the run widget (OpenIDEA's 12 px).
pub const GAP: f32 = 12.0;

/// The right stripe's buttons' highlight (their inset mirrored: D-188),
/// from the window's right edge: its right inset and width.
fn rail() -> (f32, f32) {
    let m = theme::metrics();
    let (_, inner, _, outer) = m.stripe_inset;
    (inner, m.stripe_button.0 - inner - outer)
}

/// The button's side: as the right stripe's highlights (30 px, 24
/// compact), so it lines up with the icons under it (D-327).
pub fn size() -> f32 {
    rail().1
}

/// Its right edge from the title bar's: the stripe's highlights'.
pub fn right() -> f32 {
    rail().0
}

/// Between the Agents button and the gear (S26).
pub const AGENTS_GAP: f32 = 4.0;

/// The run widget's right edge from the title bar's: left of the Agents
/// button and the gear.
pub fn run_widget_right() -> f32 {
    right() + 2.0 * size() + AGENTS_GAP + GAP
}

pub struct Gear {
    /// The Agents button (S26, the main toolbar's agent widget) rather
    /// than the gear: left of the gear, its icon the agents'.
    agents: bool,
    hover: bool,
    pressed: bool,
    /// Its menu is open: it looks hovered.
    pub open: bool,
    clicked: Rc<Cell<Option<Rect>>>,
}

impl Gear {
    pub fn new(clicked: Rc<Cell<Option<Rect>>>) -> Self {
        Self {
            agents: false,
            hover: false,
            pressed: false,
            open: false,
            clicked,
        }
    }

    /// The Agents button (S26): New Session, presets, recent sessions,
    /// Ask Agent.
    pub fn agents(clicked: Rc<Cell<Option<Rect>>>) -> Self {
        Self {
            agents: true,
            ..Self::new(clicked)
        }
    }

    fn title(&self) -> &'static str {
        if self.agents {
            "Agents"
        } else {
            "IDE and Project Settings"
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
                right: LengthPercentageAuto::length(if self.agents {
                    right() + s + AGENTS_GAP
                } else {
                    right()
                }),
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
        Some(self.title().into())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let fill = if self.pressed {
            Some(theme::PRESSED)
        } else if self.hover || self.open {
            Some(theme::HOVER_STRONG)
        } else {
            None
        };
        if let Some(fill) = fill {
            cx.scene
                .quad(Quad::fill(b, fill.get()).rounded(theme::metrics().stripe_radius));
        }
        let icon = theme::metrics().toolbar_icon;
        let x = ((b.x + (b.w - icon) / 2.0) * s).round() / s;
        let y = ((b.y + (b.h - icon) / 2.0) * s).round() / s;
        // OpenIDEA's `--fg-secondary`: a little under the icons' grey.
        cx.text.paint_icon(
            cx.scene,
            if self.agents {
                oxide_ui::icons::tool_window_agents()
            } else {
                oxide_ui::icons::general_settings()
            },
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
        cx.node.set_label(self.title());
        cx.node.set_has_popup(accesskit::HasPopup::Menu);
    }

    oxide_ui::impl_as_any!();
}
