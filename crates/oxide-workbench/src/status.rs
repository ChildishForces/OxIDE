//! The status bar's right side (D-146), IntelliJ's widgets: background
//! work and problems, then the caret's `line:column`, the line separator
//! (`LF`), the encoding (`UTF-8`) and the indent (`4 spaces`), then the
//! active profiles. The file's segments are buttons: the position opens
//! Go to Line:Column (⌘L); the others a popup to change them (line
//! separators convert the file, the indent applies to editing it, a BOM
//! is added or removed).
//!
//! Also here: those popups (`Choices`) and the Go to Line:Column popup.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Popup, PopupItem, PopupList, TextField, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

/// What clicking a segment does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Position,
    LineEnding,
    Encoding,
    Indent,
    /// The current Git branch (D-156).
    Branch,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub text: String,
    /// `None`: just text.
    pub button: Option<Button>,
}

impl Segment {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            button: None,
        }
    }

    pub fn button(text: impl Into<String>, button: Button) -> Self {
        Self {
            text: text.into(),
            button: Some(button),
        }
    }
}

/// Padding each side of a segment, and its hover pill (as the
/// breadcrumbs', D-148).
const PAD: f32 = 9.0;

/// A row of segments, sized to its content; buttons highlight on hover.
pub struct Segments {
    segments: Vec<Segment>,
    shaped: Vec<(f32, ShapedLine)>,
    /// Each segment's x range (window px), as last drawn.
    spans: Vec<(f32, f32)>,
    rows: (f32, f32),
    hover: Option<usize>,
    /// Buttons clicked, for the owner.
    pub clicks: Rc<RefCell<Vec<Button>>>,
}

impl Segments {
    pub fn new(clicks: Rc<RefCell<Vec<Button>>>) -> Self {
        Self {
            segments: Vec::new(),
            shaped: Vec::new(),
            spans: Vec::new(),
            rows: (0.0, 0.0),
            hover: None,
            clicks,
        }
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Replace the segments (through `get_mut`, which relays out and
    /// repaints the bar).
    pub fn set_segments(&mut self, segments: Vec<Segment>) {
        self.segments = segments;
        self.shaped.clear();
        self.hover = None;
    }

    /// Where `button`'s segment was drawn (window px), to show its popup
    /// against.
    pub fn button_rect(&self, button: Button) -> Option<Rect> {
        let i = self
            .segments
            .iter()
            .position(|s| s.button == Some(button))?;
        let &(a, b) = self.spans.get(i)?;
        Some(Rect::new(a, self.rows.0, b - a, self.rows.1))
    }

    fn shape(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped.len() == self.segments.len()
            && self.shaped.first().is_none_or(|(s, _)| *s == scale)
        {
            return;
        }
        let style = ui_style(12.0);
        self.shaped = self
            .segments
            .iter()
            .map(|s| {
                (
                    scale,
                    text.shape_line(&s.text, &[], theme::TEXT_MUTED.get(), &style, scale),
                )
            })
            .collect();
    }

    fn at(&self, x: f32) -> Option<usize> {
        self.spans
            .iter()
            .position(|&(a, b)| x >= a && x < b)
            .filter(|&i| self.segments[i].button.is_some())
    }
}

impl Widget for Segments {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.shape(cx.text, cx.scale);
        let w: f32 = self
            .shaped
            .iter()
            .map(|(s, l)| PAD + l.width / s + PAD)
            .sum();
        (w, 20.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.shape(cx.text, s);
        self.rows = (b.y, b.h);
        self.spans.clear();
        let mut x = b.x;
        for i in 0..self.segments.len() {
            let line = self.shaped[i].1.clone();
            let w = PAD + line.width / s + PAD;
            if self.hover == Some(i) {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(
                            x,
                            b.y + ((b.h - crate::breadcrumbs::PILL) / 2.0).floor(),
                            w,
                            crate::breadcrumbs::PILL,
                        ),
                        oxide_ui::theme::FILL_HOVER.get(),
                    )
                    .rounded(3.0),
                );
            }
            let y = b.y + (b.h - line.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &line, (((x + PAD) * s).round() / s, y));
            self.spans.push((x, x + w));
            x += w;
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
                if let Some(b) = self.at(pos.0).and_then(|i| self.segments[i].button) {
                    self.clicks.borrow_mut().push(b);
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        let all: Vec<&str> = self.segments.iter().map(|s| s.text.as_str()).collect();
        cx.node.set_label(all.join(", "));
    }

    oxide_ui::impl_as_any!();
}

/// A popup of choices above a status segment, the current one selected.
pub struct Choices<T> {
    open: Option<OpenChoices<T>>,
}

/// The popup, its rows' values, and the row chosen.
type OpenChoices<T> = (WidgetId, Vec<T>, Rc<Cell<Option<usize>>>);

impl<T> Default for Choices<T> {
    fn default() -> Self {
        Self { open: None }
    }
}

impl<T: Clone> Choices<T> {
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(String, T)>,
        selected: Option<usize>,
    ) {
        let rows = rows
            .into_iter()
            .map(|(label, t)| {
                (
                    PopupItem {
                        label,
                        ..Default::default()
                    },
                    t,
                )
            })
            .collect();
        self.show_items(tree, anchor, rows, selected, Placement::Above);
    }

    /// The popup with full items (icons, details), placed as asked.
    pub fn show_items(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(PopupItem, T)>,
        selected: Option<usize>,
        placement: Placement,
    ) {
        self.show_list(tree, anchor, rows, selected, placement, None);
    }

    /// [`show_items`](Self::show_items) with a search line at the top
    /// (D-448): typing filters the rows; `placeholder` says what's
    /// searched.
    pub fn show_searchable(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(PopupItem, T)>,
        selected: Option<usize>,
        placement: Placement,
        placeholder: &str,
    ) {
        self.show_list(tree, anchor, rows, selected, placement, Some(placeholder));
    }

    fn show_list(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(PopupItem, T)>,
        selected: Option<usize>,
        placement: Placement,
        search: Option<&str>,
    ) {
        self.close(tree);
        let items = rows.iter().map(|(item, _)| item.clone()).collect();
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement,
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .on_accept(move |_, i| c.set(Some(i)));
        if let Some(placeholder) = search {
            list = list.searchable(placeholder);
        }
        if let Some(i) = selected {
            list.set_selected(i);
        }
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        self.open = Some((popup, rows.into_iter().map(|(_, t)| t).collect(), chosen));
    }

    /// The choice made, once (the popup closes).
    pub fn chosen(&mut self, tree: &mut WidgetTree) -> Option<T> {
        let (popup, values, chosen) = self.open.as_ref()?;
        if let Some(i) = chosen.get() {
            let v = values.get(i).cloned();
            let popup = *popup;
            self.open = None;
            tree.close_overlay(popup);
            return v;
        }
        if !tree.is_overlay(*popup) {
            self.open = None;
        }
        None
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }
}

/// Go to Line:Column (⌘L), as IntelliJ's: `line` or `line:column`
/// (1-based), the caret's position as the hint. Enter goes there; Escape
/// or a click outside closes it.
#[derive(Default)]
pub struct GoToLine {
    open: Option<OpenGoTo>,
}

/// The popup, its field, and whether Enter (`true`) or Escape was pressed.
type OpenGoTo = (WidgetId, WidgetId, Rc<Cell<Option<bool>>>);

/// The popup's body: handles Enter and Escape from its field.
struct GoToLineBox {
    done: Rc<Cell<Option<bool>>>,
}

impl Widget for GoToLineBox {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(12.0);
        Style {
            flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
            gap: oxide_ui::kit::taffy::Size {
                width: p,
                height: LengthPercentage::length(8.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::INSERT_NEWLINE {
            self.done.set(Some(true));
            true
        } else if *action == actions::CANCEL {
            self.done.set(Some(false));
            true
        } else {
            false
        }
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE || *action == actions::CANCEL
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Go to Line:Column");
    }

    oxide_ui::impl_as_any!();
}

impl GoToLine {
    /// Show it under `anchor` (the top of the editor), `hint` the caret's
    /// `line:column`.
    pub fn show(&mut self, tree: &mut WidgetTree, anchor: Rect, hint: &str) {
        self.show_titled(tree, anchor, "Go to Line:Column", hint);
    }

    /// The same popup for another question (a new branch's name, D-156):
    /// `title` above a field with `hint` as its placeholder.
    pub fn show_titled(&mut self, tree: &mut WidgetTree, anchor: Rect, title: &str, hint: &str) {
        self.close(tree);
        let popup = tree.show_overlay(
            Popup { padding: 0.0 },
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                ..Default::default()
            },
        );
        let done: Rc<Cell<Option<bool>>> = Rc::default();
        let body = tree.add_child(popup, GoToLineBox { done: done.clone() });
        tree.add_child(body, Label::new(title).size(13.0).color(theme::UI_TEXT));
        let field = tree.add_child(body, TextField::new(hint).width(240.0));
        tree.set_focus(Some(field));
        self.open = Some((popup, field, done));
    }

    /// [`show_titled`](Self::show_titled) with `text` already in the
    /// field (a file's name to rename, D-244), `selected` (bytes) selected
    /// (the name without its extension, D-248).
    pub fn show_titled_with(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        title: &str,
        hint: &str,
        text: &str,
        selected: std::ops::Range<usize>,
    ) {
        self.show_titled(tree, anchor, title, hint);
        if let Some((_, field, _)) = &self.open
            && let Some(f) = tree.get_mut::<TextField>(*field)
        {
            f.set_text(text);
            f.select(selected);
        }
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Once Enter is pressed: the (0-based) line and column typed, if they
    /// parse (the popup closes either way). `None` until then, and if
    /// dismissed.
    pub fn take(&mut self, tree: &mut WidgetTree) -> Option<(usize, usize)> {
        parse_line_col(&self.take_text(tree)?)
    }

    /// Once Enter is pressed: the text typed (the popup closes). `None`
    /// until then, and if dismissed.
    pub fn take_text(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let (popup, field, done) = self.open.as_ref()?;
        let (popup, field) = (*popup, *field);
        match done.get() {
            Some(go) => {
                let text = tree
                    .get_mut_quiet::<TextField>(field)
                    .map(|f| f.text().to_string())
                    .unwrap_or_default();
                self.open = None;
                tree.close_overlay(popup);
                go.then_some(text)
            }
            None => {
                if !tree.is_overlay(popup) {
                    self.open = None;
                }
                None
            }
        }
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }
}

/// `"13"` or `"13:19"` (1-based, as shown) → 0-based line and column.
pub fn parse_line_col(text: &str) -> Option<(usize, usize)> {
    let mut parts = text.trim().splitn(2, [':', ',']);
    let line: usize = parts.next()?.trim().parse().ok()?;
    let col: usize = match parts.next() {
        Some(c) if !c.trim().is_empty() => c.trim().parse().ok()?,
        _ => 1,
    };
    Some((line.max(1) - 1, col.max(1) - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_and_column_parse_one_based() {
        assert_eq!(parse_line_col("13"), Some((12, 0)));
        assert_eq!(parse_line_col(" 13:19 "), Some((12, 18)));
        assert_eq!(parse_line_col("13:"), Some((12, 0)));
        assert_eq!(parse_line_col("0"), Some((0, 0)));
        assert_eq!(parse_line_col("x"), None);
    }
}
