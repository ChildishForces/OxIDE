//! The title bar's branch widget (D-257), IntelliJ's New UI: at the left
//! of the title bar, after the window's own controls, the Git branch (a
//! branch icon, its name, a chevron); a click opens the branches popup
//! under it. Hidden outside a repository.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use oxide_ui::theme;

/// The insets, left and right (`MainToolbar.Dropdown`'s, as the run
/// widget's chooser).
const PAD: (f32, f32) = (10.0, 6.0);
const ICON: f32 = 16.0;
const GAP: f32 = 6.0;

fn font() -> f32 {
    if theme::compact() { 12.0 } else { 13.0 }
}

pub struct BranchWidget {
    /// The branch shown (`None`: no repository; the widget is empty).
    name: Option<String>,
    hover: bool,
    shaped: Option<((f32, f32), String, ShapedLine)>,
    width: f32,
    /// Clicked: where it was (window px), for the popup to open under it.
    clicked: Rc<Cell<Option<Rect>>>,
}

impl BranchWidget {
    pub fn new(clicked: Rc<Cell<Option<Rect>>>) -> Self {
        Self {
            name: None,
            hover: false,
            shaped: None,
            width: 0.0,
            clicked,
        }
    }

    /// Show `name` (`None` outside a repository); true if that changed
    /// (re-measure and repaint it then).
    pub fn set(&mut self, name: Option<String>) -> bool {
        if self.name == name {
            return false;
        }
        self.name = name;
        true
    }
}

impl Widget for BranchWidget {
    fn style(&self) -> Style {
        // Left-aligned over the title bar, past the window's controls.
        Style {
            position: Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(oxide_ui::title_bar_leading_inset()),
                right: LengthPercentageAuto::auto(),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let Some(name) = &self.name else {
            return (0.0, 0.0);
        };
        let line = cx
            .text
            .shape_line(name, &[], theme::UI_TEXT, &ui_style(font()), cx.scale);
        self.width = (PAD.0 + ICON + GAP + line.width / cx.scale + GAP + 12.0 + PAD.1).round();
        (self.width, theme::metrics().run_widget)
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.name.as_ref().map(|_| "Git Branch".into())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let Some(name) = self.name.clone() else {
            return;
        };
        let r = cx.bounds();
        let s = cx.scale;
        if self
            .shaped
            .as_ref()
            .is_none_or(|(key, l, _)| *key != (s, font()) || *l != name)
        {
            let line = cx
                .text
                .shape_line(&name, &[], theme::UI_TEXT, &ui_style(font()), s);
            self.shaped = Some(((s, font()), name, line));
        }
        if self.hover {
            cx.scene.quad(
                Quad::fill(r, Color::rgba(1.0, 1.0, 1.0, 0.08))
                    .rounded(theme::metrics().toolbar_radius),
            );
        }
        let iy = r.y + (r.h - ICON) / 2.0;
        let mut x = r.x + PAD.0;
        cx.text
            .paint_icon(cx.scene, oxide_ui::icons::vcs_branch(), (x, iy), ICON, 1.0);
        x += ICON + GAP;
        if let Some((_, _, line)) = &self.shaped {
            let y = r.y + ((r.h - line.height / s) / 2.0 * s).round() / s;
            cx.text.paint_line(cx.scene, line, (x, y));
            x += line.width / s + GAP;
        }
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::chevron_down(),
            (x - 2.0, iy),
            ICON,
            0.8,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.name.is_none() {
            return false;
        }
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(Some(cx.bounds()));
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } | Event::MouseMoved { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        if let Some(n) = &self.name {
            cx.node.set_label(format!("Git branch: {n}"));
        }
    }

    oxide_ui::impl_as_any!();
}
