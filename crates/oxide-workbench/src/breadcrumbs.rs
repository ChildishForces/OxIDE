//! Breadcrumbs (D-143), IntelliJ's navigation bar in the status bar: the
//! project, the folders and the file, then the symbols around the caret
//! (`mod api` › `impl Display for Todo` › `fmt()`), separated by chevrons.
//! Clicking a symbol goes to it. It repaints only when what it shows
//! changes or the mouse moves between crumbs.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// One crumb: its text, an icon, and the line it goes to (symbols).
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    pub text: String,
    pub icon: Option<Icon>,
    pub line: Option<usize>,
}

const ICON: f32 = 14.0;
const CHEVRON: f32 = 12.0;
const PAD: f32 = 4.0;

pub struct Breadcrumbs {
    crumbs: Vec<Crumb>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
    /// Each crumb's x range (window px), as last drawn.
    spans: Vec<(f32, f32)>,
    hover: Option<usize>,
    /// Clicked crumbs, for the owner.
    pub clicks: Rc<RefCell<Vec<usize>>>,
}

impl Breadcrumbs {
    pub fn new(clicks: Rc<RefCell<Vec<usize>>>) -> Self {
        Self {
            crumbs: Vec::new(),
            shaped: Vec::new(),
            spans: Vec::new(),
            hover: None,
            clicks,
        }
    }

    pub fn crumbs(&self) -> &[Crumb] {
        &self.crumbs
    }

    /// Replace the crumbs; returns whether anything changed (repaint it
    /// through `get_mut`).
    pub fn set_crumbs(&mut self, crumbs: Vec<Crumb>) -> bool {
        if crumbs == self.crumbs {
            return false;
        }
        self.shaped = vec![None; crumbs.len()];
        self.crumbs = crumbs;
        self.hover = None;
        true
    }

    fn at(&self, x: f32) -> Option<usize> {
        self.spans.iter().position(|&(a, b)| x >= a && x < b)
    }
}

impl Widget for Breadcrumbs {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(12.0);
        let last = self.crumbs.len().saturating_sub(1);
        let mut x = b.x;
        self.spans.clear();
        for i in 0..self.crumbs.len() {
            let crumb = self.crumbs[i].clone();
            let color = if i == last {
                theme::UI_TEXT
            } else {
                theme::UI_TEXT_SECONDARY
            };
            let line = match &self.shaped[i] {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let l = cx.text.shape_line(&crumb.text, &[], color, &style, s);
                    self.shaped[i] = Some((s, l.clone()));
                    l
                }
            };
            let icon_w = if crumb.icon.is_some() {
                ICON + 4.0
            } else {
                0.0
            };
            let w = PAD + icon_w + line.width / s + PAD;
            if self.hover == Some(i) && crumb.line.is_some() {
                cx.scene.quad(
                    Quad::fill(Rect::new(x, b.y + 4.0, w, b.h - 8.0), Color::hex(0x393b40))
                        .rounded(4.0),
                );
            }
            let mut tx = x + PAD;
            if let Some(icon) = &crumb.icon {
                let y = b.y + (b.h - ICON) / 2.0;
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    ((tx * s).round() / s, (y * s).round() / s),
                    ICON,
                    1.0,
                );
                tx += ICON + 4.0;
            }
            let y = b.y + (b.h - line.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &line, ((tx * s).round() / s, y));
            self.spans.push((x, x + w));
            x += w;
            if i < last {
                let y = b.y + (b.h - CHEVRON) / 2.0;
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::chevron_right(),
                    ((x * s).round() / s, (y * s).round() / s),
                    CHEVRON,
                    0.8,
                );
                x += CHEVRON;
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                let hover = self.at(pos.0);
                if hover != self.hover {
                    self.hover = hover;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.at(pos.0) {
                    self.clicks.borrow_mut().push(i);
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Navigation);
        let path: Vec<&str> = self.crumbs.iter().map(|c| c.text.as_str()).collect();
        cx.node.set_label(path.join(" › "));
    }

    oxide_ui::impl_as_any!();
}
