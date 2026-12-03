//! A group of radio buttons (`NSButton` with the radio style in a group;
//! IntelliJ's `JBRadioButton`s in a `ButtonGroup`): one of several options,
//! each a round mark and a title, stacked or in a row.
//!
//! The group is one focus stop, as on macOS: Tab reaches it, the arrows
//! move the choice (Up and Left back, Down and Right on), and the chosen
//! option's mark shows the focus border (D-276). A click picks an option.
//! A change repaints only the two marks involved.

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::Style;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use crate::theme;

const MARK: f32 = 14.0;
const DOT: f32 = 6.0;
const GAP: f32 = 6.0;
const ROW: f32 = 22.0;
/// Between options in a row.
const ACROSS: f32 = 16.0;

/// Called with the newly chosen option.
pub type RadioCallback = Box<dyn FnMut(&mut EventCx, usize)>;

pub struct RadioGroup {
    options: Vec<String>,
    selected: usize,
    horizontal: bool,
    label: String,
    on_change: Option<RadioCallback>,
    /// Each title shaped at a scale (a theme switch reshapes them).
    shaped: Option<(f32, Vec<ShapedLine>)>,
    focus: crate::kit::focus::FocusBorder,
}

impl RadioGroup {
    pub fn new(options: Vec<String>, selected: usize) -> Self {
        let options: Vec<String> = options.into_iter().map(crate::i18n::tr_owned).collect();
        let selected = selected.min(options.len().saturating_sub(1));
        Self {
            options,
            selected,
            horizontal: false,
            label: "Options".into(),
            on_change: None,
            shaped: None,
            focus: Default::default(),
        }
    }

    /// Options side by side instead of stacked.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    /// Its name to accessibility (what the choice is of).
    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Called with the option after the user picks one.
    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Choose an option without calling `on_change` (through
    /// `tree.get_mut`, which repaints it).
    pub fn set_selected(&mut self, i: usize) {
        if i < self.options.len() {
            self.selected = i;
        }
    }

    fn lines(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> &[ShapedLine] {
        if self.shaped.as_ref().is_none_or(|(s, _)| *s != scale) {
            let style = ui_style(theme::UI_FONT_SIZE);
            let lines = self
                .options
                .iter()
                .map(|o| text.shape_line(o, &[], theme::TEXT.get(), &style, scale))
                .collect();
            self.shaped = Some((scale, lines));
        }
        &self.shaped.as_ref().unwrap().1
    }

    /// Each option's rect within `b`, from its title's width (logical px).
    fn rows(&self, b: Rect, widths: &[f32]) -> Vec<Rect> {
        let mut x = b.x;
        widths
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let full = MARK + GAP + w;
                if self.horizontal {
                    let r = Rect::new(x, b.y, full, ROW);
                    x += full + ACROSS;
                    r
                } else {
                    Rect::new(b.x, b.y + i as f32 * ROW, full.max(b.w), ROW)
                }
            })
            .collect()
    }

    fn widths(&self) -> Vec<f32> {
        match &self.shaped {
            Some((s, lines)) => lines.iter().map(|l| l.width / s).collect(),
            None => vec![0.0; self.options.len()],
        }
    }

    /// Option `i`'s mark, with room for its focus border.
    fn mark_area(&self, b: Rect, i: usize) -> Rect {
        let r = self.rows(b, &self.widths())[i];
        let m = Self::mark(r);
        Rect::new(m.x - 2.0, m.y - 2.0, m.w + 4.0, m.h + 4.0)
    }

    fn mark(row: Rect) -> Rect {
        Rect::new(row.x, row.y + (row.h - MARK) / 2.0, MARK, MARK)
    }

    fn pick(&mut self, cx: &mut EventCx, i: usize) {
        if i == self.selected || i >= self.options.len() {
            return;
        }
        let b = cx.bounds();
        let (old, new) = (self.mark_area(b, self.selected), self.mark_area(b, i));
        self.selected = i;
        cx.set_needs_display_in(old);
        cx.set_needs_display_in(new);
        cx.accessibility_changed();
        if let Some(f) = &mut self.on_change {
            f(cx, i);
        }
    }

    fn at(&self, b: Rect, pos: (f32, f32)) -> Option<usize> {
        self.rows(b, &self.widths())
            .iter()
            .position(|r| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h)
    }
}

impl Widget for RadioGroup {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let s = cx.scale;
        let widths: Vec<f32> = self.lines(cx.text, s).iter().map(|l| l.width / s).collect();
        let n = widths.len() as f32;
        if self.horizontal {
            let w: f32 = widths.iter().map(|w| MARK + GAP + w).sum();
            (w + ACROSS * (n - 1.0).max(0.0), ROW)
        } else {
            let w = widths.iter().fold(0.0f32, |a, w| a.max(MARK + GAP + w));
            (w, ROW * n)
        }
    }

    fn accepts_focus(&self) -> bool {
        !self.options.is_empty()
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let lines = self.lines(cx.text, s).to_vec();
        let widths: Vec<f32> = lines.iter().map(|l| l.width / s).collect();
        for (i, row) in self.rows(b, &widths).into_iter().enumerate() {
            let m = Self::mark(row);
            if i == self.selected {
                cx.scene
                    .quad(Quad::fill(m, theme::CHECKED.get()).rounded(MARK / 2.0));
                self.focus.draw(cx, m, MARK / 2.0, theme::CHECKED.get());
                let off = (MARK - DOT) / 2.0;
                let dot = Rect::new(m.x + off, m.y + off, DOT, DOT);
                cx.scene
                    .quad(Quad::fill(dot, theme::TEXT_ON_ACCENT.get()).rounded(DOT / 2.0));
            } else {
                cx.scene.quad(
                    Quad::fill(m, theme::CHECKBOX.get())
                        .rounded(MARK / 2.0)
                        .border(1.0, theme::CHECKBOX_BORDER.get()),
                );
            }
            let line = &lines[i];
            let y = ((row.y + (row.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, line, (row.x + MARK + GAP, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                cx.request_focus();
                true
            }
            Event::MouseUp { pos, .. } => {
                if let Some(i) = self.at(cx.bounds(), *pos) {
                    self.pick(cx, i);
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                let r = self.mark_area(cx.bounds(), self.selected);
                cx.set_needs_display_in(r);
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use actions::*;
        let last = self.options.len().saturating_sub(1);
        let to = if *action == MOVE_UP || *action == MOVE_LEFT {
            self.selected.saturating_sub(1)
        } else if *action == MOVE_DOWN || *action == MOVE_RIGHT {
            (self.selected + 1).min(last)
        } else {
            return false;
        };
        self.pick(cx, to);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        use actions::*;
        [MOVE_UP, MOVE_DOWN, MOVE_LEFT, MOVE_RIGHT].contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::RadioGroup);
        cx.node.set_label(self.label.as_str());
        if let Some(o) = self.options.get(self.selected) {
            cx.node.set_value(o.as_str());
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::WidgetTree;

    fn group(tree: &mut WidgetTree, horizontal: bool) -> (crate::kit::WidgetId, Rc<Cell<usize>>) {
        let got = Rc::new(Cell::new(usize::MAX));
        let g = got.clone();
        let mut r = RadioGroup::new(vec!["Prose".into(), "Code".into(), "All".into()], 0)
            .on_change(move |_, i| g.set(i));
        if horizontal {
            r = r.horizontal();
        }
        let root = tree.add(crate::kit::widgets::Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            align_items: taffy::AlignItems::FLEX_START,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, r);
        tree.layout((400.0, 200.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.set_focus(Some(id));
        (id, got)
    }

    #[test]
    fn arrows_move_the_choice_and_stop_at_the_ends() {
        let mut tree = WidgetTree::new();
        let (id, got) = group(&mut tree, false);
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(got.get(), 1);
        tree.perform_action(&actions::MOVE_RIGHT);
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(tree.get_mut_quiet::<RadioGroup>(id).unwrap().selected(), 2);
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::MOVE_LEFT);
        tree.perform_action(&actions::MOVE_UP);
        assert_eq!(tree.get_mut_quiet::<RadioGroup>(id).unwrap().selected(), 0);
    }

    #[test]
    fn stacked_and_side_by_side_measure_as_laid_out() {
        let mut tree = WidgetTree::new();
        let (id, _) = group(&mut tree, false);
        assert_eq!(tree.frame(id).h, 3.0 * ROW, "one row each");
        let mut tree = WidgetTree::new();
        let (id, _) = group(&mut tree, true);
        assert_eq!(tree.frame(id).h, ROW, "one row for all");
    }
}
