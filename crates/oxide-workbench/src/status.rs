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
use oxide_ui::kit::widgets::{
    Label, Panel, Popup, PopupItem, PopupList, SearchField, TextField, draw_popup, ui_style,
};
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
    /// What had the focus before a searchable popup took it (its field),
    /// given back when it closes (D-449).
    focus_before: Option<WidgetId>,
}

/// The popup, its rows' values, and the row chosen.
type OpenChoices<T> = (WidgetId, Vec<T>, Rc<Cell<Option<usize>>>);

impl<T> Default for Choices<T> {
    fn default() -> Self {
        Self {
            open: None,
            focus_before: None,
        }
    }
}

/// A searchable popup's box (D-449): the popup's look, and the keys its
/// search field passes on: ↑↓ and Page Up/Down move the list's
/// selection, Enter chooses it, Escape closes.
struct ChoicesBox {
    list: Rc<Cell<Option<WidgetId>>>,
    chosen: Rc<Cell<Option<usize>>>,
}

impl ChoicesBox {
    const KEYS: [Action; 6] = [
        actions::MOVE_UP,
        actions::MOVE_DOWN,
        actions::PAGE_UP,
        actions::PAGE_DOWN,
        actions::INSERT_NEWLINE,
        actions::CANCEL,
    ];
}

impl Widget for ChoicesBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(4.0),
                right: LengthPercentage::length(4.0),
                top: LengthPercentage::length(2.0),
                bottom: LengthPercentage::length(4.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        draw_popup(cx.scene, cx.bounds());
    }

    /// The shadow draws outside the frame.
    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        24.0
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if !Self::KEYS.contains(action) {
            return false;
        }
        if *action == actions::CANCEL {
            let me = cx.id();
            cx.close_overlay(me);
            return true;
        }
        let Some(list) = self.list.get() else {
            return false;
        };
        let Some(l) = cx.widget_mut_quiet::<PopupList>(list) else {
            return false;
        };
        if *action == actions::INSERT_NEWLINE {
            if let Some(i) = l.selected_item() {
                self.chosen.set(Some(i));
            }
            cx.set_needs_display();
            return true;
        }
        if l.navigate(action) {
            if let Some(f) = cx.widget_frame(list) {
                cx.invalidate(f);
            }
            cx.accessibility_changed();
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        Self::KEYS.contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
    }

    oxide_ui::impl_as_any!();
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
        self.show_list(tree, anchor, rows, selected, placement);
    }

    /// [`show_items`](Self::show_items) with a search field at the top
    /// (D-448, D-449), focused: typing filters the rows (`placeholder`
    /// says what's searched), ↑↓ and Enter work the list. The last
    /// `footer` rows are pinned under a hairline, out of the scrolling.
    #[allow(clippy::too_many_arguments)]
    pub fn show_searchable(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(PopupItem, T)>,
        selected: Option<usize>,
        placement: Placement,
        placeholder: &str,
        footer: usize,
    ) {
        self.close(tree);
        let items = rows.iter().map(|(item, _)| item.clone()).collect();
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let list_id: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let popup = tree.show_overlay(
            ChoicesBox {
                list: list_id.clone(),
                chosen: chosen.clone(),
            },
            anchor,
            OverlayOptions {
                placement,
                ..Default::default()
            },
        );
        // The field (the text input component, bare as the Branches
        // popup's), then the list under it.
        let field_box = tree.add_child(
            popup,
            Panel::new(Style {
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(2.0),
                    right: LengthPercentage::length(2.0),
                    top: LengthPercentage::length(2.0),
                    bottom: LengthPercentage::length(2.0),
                },
                ..Default::default()
            }),
        );
        let l = list_id.clone();
        let field = tree.add_child(
            field_box,
            SearchField::new(placeholder)
                .bare()
                .on_change(move |cx, text| {
                    let Some(list) = l.get() else { return };
                    // Through `widget_mut`: fewer rows, measured again.
                    if let Some(w) = cx.widget_mut::<PopupList>(list) {
                        w.set_query(text.trim());
                    }
                    if let Some(f) = cx.widget_frame(list) {
                        cx.invalidate(f);
                    }
                    cx.accessibility_changed();
                }),
        );
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .filterable()
            .footer(footer)
            .scroll_hairline()
            .on_accept(move |_, i| c.set(Some(i)));
        if let Some(i) = selected {
            list.set_selected(i);
        }
        list.overlay = Some(popup);
        list_id.set(Some(tree.add_child(popup, list)));
        self.focus_before = tree.focused();
        tree.set_focus(Some(field));
        self.open = Some((popup, rows.into_iter().map(|(_, t)| t).collect(), chosen));
    }

    fn show_list(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(PopupItem, T)>,
        selected: Option<usize>,
        placement: Placement,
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
            self.give_focus_back(tree);
            return v;
        }
        if !tree.is_overlay(*popup) {
            self.open = None;
            self.give_focus_back(tree);
        }
        None
    }

    /// A searchable popup closed: the focus back where it was (its field
    /// had it), unless something else took it since.
    fn give_focus_back(&mut self, tree: &mut WidgetTree) {
        if let Some(f) = self.focus_before.take()
            && tree.focused().is_none()
        {
            tree.set_focus(Some(f));
        }
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
            self.give_focus_back(tree);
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

    /// A searchable popup (D-449): its field takes the focus, ↑↓ and Enter
    /// still work the list (↑ from the top wraps to the pinned footer),
    /// Escape closes, and the focus goes back where it was.
    #[test]
    fn a_searchable_popup_keeps_the_keys_and_gives_the_focus_back() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let editor = tree.add_child(root, TextField::new(""));
        tree.set_focus(Some(editor));
        let mut text = oxide_render::TextSystem::new();
        let rows = |n: usize| -> Vec<(PopupItem, usize)> {
            (0..n)
                .map(|i| {
                    (
                        PopupItem {
                            label: format!("config {i}"),
                            ..Default::default()
                        },
                        i,
                    )
                })
                .collect()
        };
        let mut c: Choices<usize> = Choices::default();
        let at = Rect::new(10.0, 10.0, 100.0, 20.0);
        c.show_searchable(
            &mut tree,
            at,
            rows(13),
            Some(0),
            Placement::Below,
            "Search",
            1,
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let field = tree.focused().expect("the field");
        assert!(
            tree.get_mut::<SearchField>(field).is_some(),
            "the field has the focus"
        );
        // ↓ moves the list's selection; ↑ from the top wraps to the footer.
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(c.chosen(&mut tree), Some(12), "the footer's value");
        assert_eq!(tree.focused(), Some(editor), "the focus back");
        // Escape closes, the focus back too.
        c.show_searchable(
            &mut tree,
            at,
            rows(13),
            Some(0),
            Placement::Below,
            "Search",
            1,
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::CANCEL);
        assert_eq!(c.chosen(&mut tree), None);
        assert!(c.open.is_none(), "closed");
        assert_eq!(tree.focused(), Some(editor));
    }
}
