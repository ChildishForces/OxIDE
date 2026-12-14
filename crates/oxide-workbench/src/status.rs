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
    Label, Panel, Popup, PopupItem, PopupList, ScrollView, SearchField, TextField, draw_popup,
    scroll_view, ui_style,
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
    /// A profile's choice (D-602), by index.
    Choice(usize),
    /// A language's choice for the active file (D-906), by index.
    FileChoice(usize),
    /// The internal errors' count (S21): their dialog.
    Errors,
    /// The file's Read-only attribute (S21): toggles it.
    ReadOnly,
    /// Phones connected to the mobile companion (ADR 0026): the devices.
    Companion,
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
    /// A right-click (window px): the widgets' menu (S21).
    pub menu_at: Rc<std::cell::Cell<Option<(f32, f32)>>>,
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
            menu_at: Rc::default(),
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

    /// Each button segment: where it was drawn and its text (for
    /// keyboard focus, D-915).
    pub fn items(&self) -> Vec<(Rect, String)> {
        self.segments
            .iter()
            .zip(&self.spans)
            .filter(|(s, _)| s.button.is_some())
            .map(|(s, &(a, b))| {
                (
                    Rect::new(a, self.rows.0, b - a, self.rows.1),
                    s.text.clone(),
                )
            })
            .collect()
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

    /// Its buttons' popups hang from them: a click on the button only
    /// closes its open popup (D-1132).
    fn is_dropdown_button(&self, _frame: Rect, anchor: Rect) -> bool {
        self.items()
            .iter()
            .any(|&(r, _)| oxide_ui::kit::same_rect(r, anchor))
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
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Right,
                ..
            } => {
                self.menu_at.set(Some(*pos));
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
    /// What's typed in a searchable popup's field (D-618: Run Anything
    /// runs it), and the field and lists to set it in.
    typed: Rc<RefCell<String>>,
    search: Option<SearchParts>,
    /// The choice was made with Shift held (Shift+Enter; D-639: Run
    /// Anything debugs then, as IntelliJ's).
    alt: Rc<Cell<bool>>,
    /// Rows' inline buttons clicked (D-641): the row, the button, and
    /// whether the popup stayed open.
    inline: Rc<RefCell<Vec<(usize, usize, bool)>>>,
}

/// A searchable popup's field, scroll view and lists.
type SearchParts = (WidgetId, WidgetId, Rc<Cell<Option<SearchIds>>>);

/// The popup, its rows' values, and the row chosen.
type OpenChoices<T> = (WidgetId, Vec<T>, Rc<Cell<Option<usize>>>);

impl<T> Choices<T> {
    /// The open popup's overlay, if one's open.
    pub fn popup(&self) -> Option<WidgetId> {
        self.open.as_ref().map(|o| o.0)
    }
}

impl<T> Default for Choices<T> {
    fn default() -> Self {
        Self {
            open: None,
            focus_before: None,
            typed: Rc::default(),
            search: None,
            alt: Rc::default(),
            inline: Rc::default(),
        }
    }
}

/// A searchable popup's box (D-449, D-450): the popup's look, and the
/// keys its search field passes on: ↑↓ and Page Up/Down move the
/// selection through the list (in its scroll view, revealed) and on to
/// the footer's rows and back, Enter chooses, Escape closes.
struct ChoicesBox {
    ids: Rc<Cell<Option<SearchIds>>>,
    chosen: Rc<Cell<Option<usize>>>,
    alt: Rc<Cell<bool>>,
}

/// A searchable popup's lists: the choices (in a scroll view) and the
/// footer's, and how many choices there are (the footer's values come
/// after them).
#[derive(Clone, Copy)]
struct SearchIds {
    list: WidgetId,
    footer: WidgetId,
    choices: usize,
}

impl ChoicesBox {
    const KEYS: [Action; 7] = [
        actions::MOVE_UP,
        actions::MOVE_DOWN,
        actions::PAGE_UP,
        actions::PAGE_DOWN,
        actions::INSERT_NEWLINE,
        // Shift+Enter: chosen, Shift held (D-639).
        actions::START_NEW_LINE,
        actions::CANCEL,
    ];
}

/// Where ↑↓ go from `at` in a list of `n` rows with a footer of `f`
/// (D-450): along the list, then on to the footer and round again.
/// `at` is `(in_footer, row)`; `None` from nothing to go to.
fn step(at: (bool, usize), n: usize, f: usize, down: bool) -> Option<(bool, usize)> {
    let (in_footer, row) = at;
    let (len, other) = if in_footer { (f, n) } else { (n, f) };
    if len == 0 {
        return None;
    }
    let off_end = if down { row + 1 >= len } else { row == 0 };
    if !off_end {
        return Some((in_footer, if down { row + 1 } else { row - 1 }));
    }
    if other > 0 {
        Some((!in_footer, if down { 0 } else { other - 1 }))
    } else {
        Some((in_footer, if down { 0 } else { len - 1 }))
    }
}

impl Widget for ChoicesBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(4.0),
                right: LengthPercentage::length(4.0),
                top: LengthPercentage::length(4.0),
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
        let Some(ids) = self.ids.get() else {
            return false;
        };
        let at = |cx: &mut EventCx, id| {
            cx.widget_mut_quiet::<PopupList>(id)
                .map(|l| (l.selected_row(), l.len()))
        };
        let (Some((row, n)), Some((frow, f))) = (at(cx, ids.list), at(cx, ids.footer)) else {
            return false;
        };
        if *action == actions::INSERT_NEWLINE || *action == actions::START_NEW_LINE {
            self.alt.set(*action == actions::START_NEW_LINE);
            let pick = match (row, frow) {
                (_, Some(k)) => Some(ids.choices + k),
                (Some(_), None) => cx
                    .widget_mut_quiet::<PopupList>(ids.list)
                    .and_then(|l| l.selected_item()),
                _ => None,
            };
            if let Some(i) = pick {
                self.chosen.set(Some(i));
            }
            cx.set_needs_display();
            return true;
        }
        let down = *action == actions::MOVE_DOWN || *action == actions::PAGE_DOWN;
        let page = *action == actions::PAGE_DOWN || *action == actions::PAGE_UP;
        let now = match (row, frow) {
            (_, Some(k)) => Some((true, k)),
            (Some(r), None) => Some((false, r)),
            _ => None,
        };
        // Page Up/Down within the list; ↑↓ on to the footer and back.
        let next = match now {
            Some((false, _)) if page => None,
            Some(at) => step(at, n, f, down),
            None if n > 0 => Some((false, if down { 0 } else { n - 1 })),
            None => (f > 0).then_some((true, 0)),
        };
        match next {
            Some((true, k)) => {
                if let Some(l) = cx.widget_mut_quiet::<PopupList>(ids.list) {
                    l.select_none();
                }
                if let Some(l) = cx.widget_mut_quiet::<PopupList>(ids.footer) {
                    l.set_selected(k);
                }
            }
            Some((false, r)) => {
                if let Some(l) = cx.widget_mut_quiet::<PopupList>(ids.footer) {
                    l.select_none();
                }
                if let Some(l) = cx.widget_mut_quiet::<PopupList>(ids.list) {
                    l.set_selected(r);
                }
            }
            None => {
                if let Some(l) = cx.widget_mut_quiet::<PopupList>(ids.list) {
                    l.navigate(action);
                }
            }
        }
        // Repainted, the list's selected row scrolled into view.
        for id in [ids.list, ids.footer] {
            if let Some(f) = cx.widget_frame(id) {
                cx.invalidate(f);
            }
        }
        let frame = cx.widget_frame(ids.list);
        if let Some(r) = frame.and_then(|b| {
            cx.widget_mut_quiet::<PopupList>(ids.list)
                .and_then(|l| l.selected_rect(b))
        }) {
            cx.reveal_rect_in(ids.list, r);
        }
        cx.accessibility_changed();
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

/// A searchable popup's list's scroll view: as tall as its rows, ten at
/// most (a "No matches" row when there are none; D-450).
fn list_height(rows: usize) -> f32 {
    rows.clamp(1, SEARCH_ROWS) as f32 * oxide_ui::kit::widgets::POPUP_ROW
}

/// The rows a searchable popup shows before it scrolls.
const SEARCH_ROWS: usize = 10;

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
    /// (D-448 to D-450), focused: typing filters the rows (`placeholder`
    /// says what's searched), ↑↓ and Enter work the list. The rows are in
    /// a scroll view (by the pixel; a hairline under the field once
    /// scrolled); the last `footer` rows sit under it, past a hairline,
    /// and don't scroll.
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
        self.alt.set(false);
        let choices = rows.len() - footer.min(rows.len());
        let items: Vec<PopupItem> = rows.iter().map(|(item, _)| item.clone()).collect();
        let (main, pinned) = items.split_at(choices);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let ids: Rc<Cell<Option<SearchIds>>> = Rc::default();
        let popup = tree.show_overlay(
            ChoicesBox {
                ids: ids.clone(),
                chosen: chosen.clone(),
                alt: self.alt.clone(),
            },
            anchor,
            OverlayOptions {
                placement,
                ..Default::default()
            },
        );
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(popup);
        // The field: the kit's search field, bordered (D-450).
        let field_box = tree.add_child(
            popup,
            Panel::new(Style {
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(2.0),
                    right: LengthPercentage::length(2.0),
                    top: LengthPercentage::length(2.0),
                    bottom: LengthPercentage::length(6.0),
                },
                ..Default::default()
            }),
        );
        let i = ids.clone();
        let scroll_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let sc = scroll_cell.clone();
        self.typed = Rc::default();
        let typed = self.typed.clone();
        let field = tree.add_child(
            field_box,
            SearchField::new(placeholder).on_change(move |cx, text| {
                *typed.borrow_mut() = text.to_string();
                let (Some(ids), Some(scroll)) = (i.get(), sc.get()) else {
                    return;
                };
                // Through `widget_mut`: fewer rows, measured again.
                let rows = cx.widget_mut::<PopupList>(ids.list).map(|w| {
                    w.set_query(text.trim());
                    w.len()
                });
                if let Some(v) = cx.widget_mut::<ScrollView>(scroll) {
                    v.style.size.height = Dimension::length(list_height(rows.unwrap_or(0)));
                    v.set_offset_y(0.0);
                }
                // The footer's row chosen by Enter when nothing matches.
                if let Some(f) = cx.widget_mut_quiet::<PopupList>(ids.footer) {
                    if rows == Some(0) {
                        f.set_selected(0);
                    } else {
                        f.select_none();
                    }
                }
                for id in [ids.list, ids.footer] {
                    if let Some(f) = cx.widget_frame(id) {
                        cx.invalidate(f);
                    }
                }
                cx.accessibility_changed();
            }),
        );
        // The choices, every row in a scroll view (by the pixel).
        let (scroll, doc) = scroll_view(tree, popup, Style::default());
        if let Some(v) = tree.get_mut::<ScrollView>(scroll) {
            v.set_top_hairline(true);
            v.set_top_hairline_color(theme::MENU_BORDER);
            v.style.flex_grow = 0.0;
            v.style.flex_shrink = 0.0;
            v.style.size.height = Dimension::length(list_height(main.len()));
        }
        scroll_cell.set(Some(scroll));
        let c = chosen.clone();
        self.inline = Rc::default();
        let inl = self.inline.clone();
        let mut list = PopupList::new(main.to_vec(), 0)
            .ui_font()
            .filterable()
            .max_rows(usize::MAX / 2)
            .on_accept(move |_, i| c.set(Some(i)))
            .on_inline(move |_, i, k, keep| inl.borrow_mut().push((i, k, keep)));
        match selected {
            Some(i) if i < choices => list.set_selected(i),
            Some(_) => list.select_none(),
            None => {}
        }
        list.overlay = Some(popup);
        let list = tree.add_child(doc, list);
        // The footer: past a hairline, not scrolling (D-449).
        let line = tree.add_child(
            popup,
            Panel::new(Style {
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(1.0),
                },
                margin: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    right: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    top: oxide_ui::kit::taffy::LengthPercentageAuto::length(4.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(4.0),
                },
                ..Default::default()
            })
            .background(theme::MENU_BORDER),
        );
        let (c, i) = (chosen.clone(), ids.clone());
        let mut foot = PopupList::new(pinned.to_vec(), 0)
            .ui_font()
            .on_accept(move |_, k| c.set(Some(i.get().map_or(choices, |s| s.choices) + k)));
        if selected.is_some_and(|i| i >= choices) {
            foot.set_selected(selected.unwrap_or(0) - choices);
        } else {
            foot.select_none();
        }
        foot.overlay = Some(popup);
        let footer_id = tree.add_child(popup, foot);
        if footer == 0 {
            tree.set_hidden(footer_id, true);
            tree.set_hidden(line, true);
        }
        ids.set(Some(SearchIds {
            list,
            footer: footer_id,
            choices,
        }));
        self.focus_before = tree.focused();
        tree.set_focus(Some(field));
        // The selected row in view: the last row shown, as a list
        // scrolled to it would show it.
        if let Some(i) = selected.filter(|&i| i < choices)
            && let Some(v) = tree.get_mut_quiet::<ScrollView>(scroll)
        {
            let row = oxide_ui::kit::widgets::POPUP_ROW;
            v.set_offset_y(((i + 1) as f32 * row - list_height(choices)).max(0.0));
        }
        self.search = Some((field, scroll, ids));
        self.open = Some((popup, rows.into_iter().map(|(_, t)| t).collect(), chosen));
    }

    /// Inline buttons clicked since the last call (D-641): each row's
    /// value and the button. A click without ⌘ (Ctrl) closed the popup,
    /// so this is asked before [`Self::chosen`].
    pub fn take_inline(&mut self, tree: &mut WidgetTree) -> Vec<(T, usize)> {
        let clicks: Vec<(usize, usize, bool)> = self.inline.borrow_mut().drain(..).collect();
        let Some((popup, values, chosen)) = self.open.as_ref() else {
            return Vec::new();
        };
        let out = clicks
            .iter()
            .filter_map(|(i, k, _)| values.get(*i).cloned().map(|v| (v, *k)))
            .collect();
        // Closed: forgotten, unless by a row chosen (a click on it closes
        // the popup), which `chosen` still has to give.
        if !tree.is_overlay(*popup) && chosen.get().is_none() {
            self.open = None;
            self.give_focus_back(tree);
        }
        out
    }

    /// Whether the last choice was made with Shift+Enter (D-639).
    pub fn chosen_with_shift(&self) -> bool {
        self.alt.get()
    }

    /// Replace an open searchable popup's choices (not its footer), the
    /// query typed applied to them (D-639: Run Anything's completions
    /// follow what's typed).
    pub fn set_choices(&mut self, tree: &mut WidgetTree, rows: Vec<(PopupItem, T)>) {
        let Some((_, scroll, ids)) = self.search.clone() else {
            return;
        };
        let (Some((_, values, _)), Some(mut sid)) = (self.open.as_mut(), ids.get()) else {
            return;
        };
        let footer = values.split_off(sid.choices.min(values.len()));
        *values = rows.iter().map(|(_, t)| t.clone()).collect();
        values.extend(footer);
        sid.choices = rows.len();
        ids.set(Some(sid));
        let query = self.typed.borrow().trim().to_string();
        let n = tree.get_mut::<PopupList>(sid.list).map(|l| {
            l.set_items(rows.into_iter().map(|(i, _)| i).collect(), 0);
            l.set_query(query.clone());
            l.len()
        });
        if let Some(v) = tree.get_mut::<ScrollView>(scroll) {
            v.style.size.height = Dimension::length(list_height(n.unwrap_or(0)));
            v.set_offset_y(0.0);
        }
        if let Some(f) = tree.get_mut_quiet::<PopupList>(sid.footer) {
            if n == Some(0) {
                f.set_selected(0);
            } else {
                f.select_none();
            }
        }
        for id in [sid.list, sid.footer] {
            let r = tree.frame(id);
            tree.invalidate(r);
        }
        tree.set_needs_layout();
    }

    /// Whether a popup is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The row selected now in an open searchable popup (D-651: Commit
    /// Message History previews it in the message box).
    pub fn selected(&self, tree: &mut WidgetTree) -> Option<T> {
        let (_, _, ids) = self.search.as_ref()?;
        let sid = ids.get()?;
        let i = tree.get_mut_quiet::<PopupList>(sid.list)?.selected_item()?;
        self.open.as_ref()?.1.get(i).cloned()
    }

    /// What's typed in the searchable popup's field.
    pub fn typed(&self) -> String {
        self.typed.borrow().clone()
    }

    /// Put `text` in the open searchable popup's field, the rows filtered
    /// by it (D-618: Run Anything opened for a tool, its name typed).
    pub fn set_typed(&mut self, tree: &mut WidgetTree, text: &str) {
        let Some((field, scroll, ids)) = self.search.clone() else {
            return;
        };
        *self.typed.borrow_mut() = text.to_string();
        if let Some(f) = tree.get_mut::<SearchField>(field) {
            f.input.set_text(text);
        }
        let r = tree.frame(field);
        tree.invalidate(r);
        let Some(ids) = ids.get() else {
            return;
        };
        let rows = tree.get_mut::<PopupList>(ids.list).map(|w| {
            w.set_query(text.trim());
            w.len()
        });
        if let Some(v) = tree.get_mut::<ScrollView>(scroll) {
            v.style.size.height = Dimension::length(list_height(rows.unwrap_or(0)));
            v.set_offset_y(0.0);
        }
        if let Some(f) = tree.get_mut_quiet::<PopupList>(ids.footer) {
            if rows == Some(0) {
                f.set_selected(0);
            } else {
                f.select_none();
            }
        }
        tree.set_needs_layout();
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
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(popup);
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

    /// Whether it's open (tests).
    #[cfg(test)]
    pub fn is_open_for_tests(&self) -> bool {
        self.open.is_some()
    }

    /// Choose row `i` as a click would (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, i: usize) {
        if let Some((_, _, chosen)) = &self.open {
            chosen.set(Some(i));
        }
    }
}

/// The kinds under a prompt's field (D-752): a row each, the chosen one
/// selected; a click chooses.
struct KindList {
    kinds: Vec<String>,
    at: Rc<Cell<usize>>,
    shaped: Vec<(f32, ShapedLine)>,
}

const KIND_ROW: f32 = 24.0;

impl Widget for KindList {
    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(240.0),
                height: Dimension::length(KIND_ROW * self.kinds.len() as f32),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.shaped.first().is_none_or(|(sc, _)| *sc != s) {
            let style = ui_style(theme::UI_FONT_SIZE);
            self.shaped = self
                .kinds
                .iter()
                .map(|k| {
                    (
                        s,
                        cx.text.shape_line(k, &[], theme::UI_TEXT.get(), &style, s),
                    )
                })
                .collect();
        }
        let at = self.at.get();
        for (i, (_, line)) in self.shaped.iter().enumerate() {
            let r = Rect::new(b.x, b.y + i as f32 * KIND_ROW, b.w, KIND_ROW);
            if i == at {
                cx.scene.quad(
                    Quad::fill(r, theme::LIST_SELECTION.get())
                        .rounded(theme::metrics().toolbar_radius),
                );
            }
            let y = ((r.y + (r.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, line, (r.x + 8.0, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if let Event::MouseDown { pos, .. } = event {
            let b = cx.bounds();
            let i = ((pos.1 - b.y) / KIND_ROW).floor();
            if i >= 0.0 && (i as usize) < self.kinds.len() {
                self.at.set(i as usize);
                cx.set_needs_display();
            }
            return true;
        }
        false
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        if let Some(k) = self.kinds.get(self.at.get()) {
            cx.node.set_label(k.as_str());
        }
    }

    oxide_ui::impl_as_any!();
}

/// Go to Line:Column (⌘L), as IntelliJ's: `line` or `line:column`
/// (1-based), the caret's position as the hint. Enter goes there; Escape
/// or a click outside closes it.
#[derive(Default)]
pub struct GoToLine {
    open: Option<OpenGoTo>,
    /// The kind chosen under the field, when it offers kinds (D-752).
    kind: Option<Rc<Cell<usize>>>,
}

/// The popup, its field, and whether Enter (`true`) or Escape was pressed.
type OpenGoTo = (WidgetId, WidgetId, Rc<Cell<Option<bool>>>);

/// The popup's body: handles Enter and Escape from its field.
struct GoToLineBox {
    done: Rc<Cell<Option<bool>>>,
    /// Kinds to choose under the field (D-752): the one chosen, and how
    /// many; ↑ and ↓ move it.
    kinds: Option<(Rc<Cell<usize>>, usize)>,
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

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::INSERT_NEWLINE {
            self.done.set(Some(true));
            true
        } else if *action == actions::CANCEL {
            self.done.set(Some(false));
            true
        } else if let Some((at, n)) = &self.kinds
            && (*action == actions::MOVE_UP || *action == actions::MOVE_DOWN)
        {
            let i = at.get();
            at.set(if *action == actions::MOVE_UP {
                (i + n - 1) % n
            } else {
                (i + 1) % n
            });
            cx.set_needs_display();
            true
        } else {
            false
        }
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE
            || *action == actions::CANCEL
            || (self.kinds.is_some()
                && (*action == actions::MOVE_UP || *action == actions::MOVE_DOWN))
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
        let body = tree.add_child(
            popup,
            GoToLineBox {
                done: done.clone(),
                kinds: None,
            },
        );
        tree.add_child(body, Label::new(title).size(13.0).color(theme::UI_TEXT));
        let field = tree.add_child(body, TextField::new(hint).width(240.0));
        tree.set_focus(Some(field));
        self.open = Some((popup, field, done));
        self.kind = None;
    }

    /// [`show_titled`](Self::show_titled) with `kinds` to choose under
    /// the field (D-752), as IntelliJ's New Rust File and New Java Class:
    /// ↑ and ↓ (or a click) choose, the first to start.
    pub fn show_kinds(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        title: &str,
        hint: &str,
        kinds: Vec<String>,
    ) {
        self.show_titled(tree, anchor, title, hint);
        if kinds.is_empty() {
            return;
        }
        let Some((popup, _, _)) = &self.open else {
            return;
        };
        let Some(&body) = tree.children(*popup).first() else {
            return;
        };
        let at: Rc<Cell<usize>> = Rc::default();
        if let Some(b) = tree.get_mut_quiet::<GoToLineBox>(body) {
            b.kinds = Some((at.clone(), kinds.len()));
        }
        tree.add_child(
            body,
            KindList {
                kinds,
                at: at.clone(),
                shaped: Vec::new(),
            },
        );
        self.kind = Some(at);
    }

    /// The kind chosen under the field (D-752), once the text is taken.
    pub fn kind(&self) -> usize {
        self.kind.as_ref().map_or(0, |k| k.get())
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

    /// ↑↓ through a list and its footer (D-450): along each, on from one
    /// to the other at its ends, round again; a list alone wraps.
    #[test]
    fn the_keys_step_through_the_list_then_the_footer() {
        assert_eq!(step((false, 1), 3, 1, true), Some((false, 2)));
        assert_eq!(step((false, 2), 3, 1, true), Some((true, 0)));
        assert_eq!(step((true, 0), 3, 1, true), Some((false, 0)));
        assert_eq!(step((false, 0), 3, 1, false), Some((true, 0)));
        assert_eq!(step((true, 0), 3, 1, false), Some((false, 2)));
        // Nothing matches: the footer alone.
        assert_eq!(step((true, 0), 0, 1, true), Some((true, 0)));
        // No footer: the list wraps.
        assert_eq!(step((false, 2), 3, 0, true), Some((false, 0)));
    }

    /// A click on a status bar button whose popup is open only closes
    /// it (D-1132): the button doesn't hear it, so nothing opens it again.
    #[test]
    fn a_click_on_its_button_closes_the_popup() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(24.0),
            },
            ..Default::default()
        }));
        tree.set_root(root);
        let clicks: Rc<RefCell<Vec<Button>>> = Rc::default();
        let mut segments = Segments::new(clicks.clone());
        segments.set_segments(vec![
            Segment::button("LF", Button::LineEnding),
            Segment::button("UTF-8", Button::Encoding),
        ]);
        let bar = tree.add_child(root, segments);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.layout((400.0, 300.0), 1.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let anchor = tree
            .get_mut_quiet::<Segments>(bar)
            .and_then(|s| s.button_rect(Button::LineEnding))
            .unwrap();
        let at = (anchor.x + anchor.w / 2.0, anchor.y + anchor.h / 2.0);
        let mut c: Choices<usize> = Choices::default();
        c.show(
            &mut tree,
            anchor,
            vec![("LF".into(), 0), ("CRLF".into(), 1)],
            Some(0),
        );
        tree.layout((400.0, 300.0), 1.0, &mut text);
        assert_eq!(tree.overlays().len(), 1);
        assert!(tree.mouse_down(at, winit::event::MouseButton::Left, 1));
        tree.mouse_up(at, winit::event::MouseButton::Left);
        assert!(tree.overlays().is_empty(), "the popup closed");
        assert!(clicks.borrow().is_empty(), "and the button wasn't clicked");
        // Its neighbour still hears a click that closes the popup.
        c.show(&mut tree, anchor, vec![("LF".into(), 0)], Some(0));
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let other = tree
            .get_mut_quiet::<Segments>(bar)
            .and_then(|s| s.button_rect(Button::Encoding))
            .unwrap();
        let at = (other.x + other.w / 2.0, other.y + other.h / 2.0);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        assert!(tree.overlays().is_empty());
        assert_eq!(*clicks.borrow(), vec![Button::Encoding]);
    }

    /// A row chosen closes the popup; asking for inline clicks first (as
    /// the run widget does each frame) mustn't lose the choice: it was
    /// the title bar's configuration list choosing nothing.
    #[test]
    fn a_choice_survives_asking_for_inline_clicks_first() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let rows: Vec<(PopupItem, usize)> = (0..3)
            .map(|i| {
                (
                    PopupItem {
                        label: format!("config {i}"),
                        ..Default::default()
                    },
                    i,
                )
            })
            .collect();
        let mut c: Choices<usize> = Choices::default();
        c.show_searchable(
            &mut tree,
            Rect::new(10.0, 10.0, 100.0, 20.0),
            rows,
            Some(0),
            Placement::Below,
            "Search",
            0,
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(c.take_inline(&mut tree).is_empty());
        assert_eq!(c.chosen(&mut tree), Some(1));
        assert!(c.open.is_none(), "closed");
        // Closed without a choice: inline clicks asked for forget it.
        c.show_searchable(
            &mut tree,
            Rect::new(10.0, 10.0, 100.0, 20.0),
            vec![(PopupItem::default(), 0)],
            Some(0),
            Placement::Below,
            "Search",
            0,
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        tree.perform_action(&actions::CANCEL);
        assert!(c.take_inline(&mut tree).is_empty());
        assert!(c.open.is_none());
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
        // Shift+Enter chooses, saying so (D-639); new choices replace the
        // list and the footer's value follows them.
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
        assert!(!c.chosen_with_shift());
        let fresh: Vec<(PopupItem, usize)> = (0..3)
            .map(|i| {
                (
                    PopupItem {
                        label: format!("new {i}"),
                        ..Default::default()
                    },
                    100 + i,
                )
            })
            .collect();
        c.set_choices(&mut tree, fresh);
        tree.layout((800.0, 600.0), 1.0, &mut text);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::START_NEW_LINE);
        assert_eq!(c.chosen(&mut tree), Some(101));
        assert!(c.chosen_with_shift());
        c.show_searchable(
            &mut tree,
            at,
            rows(13),
            Some(0),
            Placement::Below,
            "Search",
            1,
        );
        let ids = c.search.as_ref().unwrap().2.get().unwrap();
        c.set_choices(&mut tree, Vec::new());
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let _ = ids;
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(c.chosen(&mut tree), Some(12), "the footer's, after no rows");
        assert!(!c.chosen_with_shift());
    }
}
