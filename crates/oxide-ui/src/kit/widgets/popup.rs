//! Popup container and list (IntelliJ's lookup / `NSMenu`-style popups).
//! Show them with `WidgetTree::show_overlay`.

use std::ops::Range;

use oxide_render::{Color, Quad, Rect, ShapedLine};
use taffy::{FlexDirection, LengthPercentage, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use crate::theme;

/// How far a popup's shadow spreads (a popup window's more, D-199).
const SHADOW: f32 = 20.0;
const RADIUS: f32 = 6.0;
/// Room a popup's shadow needs around it: a popup in a window of its own
/// (ADR 0013) is inset by this.
pub const SHADOW_MARGIN: f32 = FRAMED_BLUR + 8.0;
/// A popup window's shadow (D-200: smaller than D-199's 20).
const FRAMED_BLUR: f32 = 15.0;
pub const POPUP_ROW: f32 = 22.0;

/// A popup's look at `b`: its soft shadow (reaching `SHADOW_MARGIN`
/// beyond), rounded background and border. For widgets that are a popup
/// themselves (one in a window of its own, ADR 0013).
pub fn draw_popup(scene: &mut oxide_render::Scene, b: Rect) {
    scene.quad(
        Quad::fill(
            Rect::new(b.x, b.y + 3.0, b.w, b.h),
            Color::rgba(0.0, 0.0, 0.0, 0.45),
        )
        .rounded(RADIUS)
        .blur(14.0 * 0.7),
    );
    scene.quad(
        Quad::fill(b, theme::POPUP)
            .rounded(RADIUS)
            .border(1.0, theme::BORDER),
    );
}

/// A popup in a window of its own (ADR 0013), as IntelliJ's popup windows
/// look: a wider, lighter shadow, then a hard near-black outer edge with a
/// lighter 1 px highlight inside it (D-199). Content goes 2 px in.
pub fn draw_framed_popup(scene: &mut oxide_render::Scene, b: Rect) {
    scene.quad(
        Quad::fill(
            Rect::new(b.x, b.y + 4.0, b.w, b.h),
            Color::rgba(0.0, 0.0, 0.0, 0.34),
        )
        .rounded(RADIUS)
        .blur(FRAMED_BLUR),
    );
    // The outer edge, then the highlight just inside it.
    scene.quad(
        Quad::fill(b, theme::POPUP)
            .rounded(RADIUS)
            .border(1.0, Color::rgba(0.0, 0.0, 0.0, 0.9)),
    );
    scene.quad(
        Quad::fill(
            Rect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0),
            Color::rgba(0.0, 0.0, 0.0, 0.0),
        )
        .rounded(RADIUS - 1.0)
        .border(1.0, Color::hex(0x4e5157)),
    );
}

/// A rounded, bordered panel with a soft shadow, sized to its content.
pub struct Popup {
    pub padding: f32,
}

impl Default for Popup {
    fn default() -> Self {
        Self { padding: 4.0 }
    }
}

impl Widget for Popup {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(self.padding);
        Style {
            flex_direction: FlexDirection::Column,
            padding: taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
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
        SHADOW + 4.0
    }

    crate::impl_as_any!();
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupItem {
    pub label: String,
    /// Right-aligned secondary text (type, location…).
    pub detail: String,
    /// Matched bytes of `label` to highlight (overrides the list's prefix
    /// highlight when set).
    pub matches: Vec<Range<usize>>,
    /// Muted text right after the label (e.g. `(…)`, an import's origin).
    pub label_detail: String,
    /// A one-letter kind badge and its colour.
    pub badge: Option<(char, Color)>,
    /// An icon before the label (a file, a symbol), 16 px.
    pub icon: Option<oxide_render::Icon>,
}

const ICON: f32 = 16.0;

pub type OnAccept = Box<dyn FnMut(&mut EventCx, usize)>;

/// A keyboard-driven list for popups. Handles the actions `moveUp`/`moveDown`
/// (wrapping), `pageUp`/`pageDown`, `insertNewline`/`insertTab` (accept) and
/// `cancelOperation` (close). Raw keys aren't handled, so typing continues
/// to the focused widget (it keeps filtering in the editor, like IntelliJ's
/// lookup).
pub struct PopupList {
    items: Vec<PopupItem>,
    /// Byte range of each label to highlight (the matched prefix).
    highlight: usize,
    pub selected: usize,
    first: usize,
    max_rows: usize,
    width: f32,
    on_accept: Option<OnAccept>,
    /// The overlay to close on Escape/accept (the enclosing popup).
    pub overlay: Option<crate::kit::WidgetId>,
    /// (label, detail, label detail, badge letter) per item.
    shaped: Vec<(
        ShapedLine,
        ShapedLine,
        Option<ShapedLine>,
        Option<ShapedLine>,
    )>,
    shaped_scale: f32,
    /// Labels in the UI font rather than the editor's (navigation popups).
    ui_font: bool,
}

impl PopupList {
    pub fn new(items: Vec<PopupItem>, highlight: usize) -> Self {
        Self {
            items,
            highlight,
            selected: 0,
            first: 0,
            max_rows: 10,
            width: 0.0,
            on_accept: None,
            overlay: None,
            shaped: Vec::new(),
            shaped_scale: 0.0,
            ui_font: false,
        }
    }

    /// Labels in the UI font (files, symbols), not the editor's.
    pub fn ui_font(mut self) -> Self {
        self.ui_font = true;
        self
    }

    /// Show up to `rows` rows before scrolling (default 10).
    pub fn max_rows(mut self, rows: usize) -> Self {
        self.max_rows = rows.max(1);
        self
    }

    pub fn on_accept(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_accept = Some(Box::new(f));
        self
    }

    pub fn items(&self) -> &[PopupItem] {
        &self.items
    }

    /// Replace the items (e.g. the filter changed). Resets the selection.
    pub fn set_items(&mut self, items: Vec<PopupItem>, highlight: usize) {
        self.items = items;
        self.highlight = highlight;
        self.selected = 0;
        self.first = 0;
        self.shaped.clear();
    }

    /// Select `row` (e.g. the server's preselected item), scrolled into
    /// view. For use before the list is shown or with a repaint after.
    pub fn set_selected(&mut self, row: usize) {
        if row < self.items.len() {
            self.selected = row;
            if row >= self.first + self.max_rows {
                self.first = row + 1 - self.max_rows;
            }
        }
    }

    fn visible_rows(&self) -> usize {
        self.items.len().min(self.max_rows)
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        Rect::new(
            b.x,
            b.y + (row - self.first.min(row)) as f32 * POPUP_ROW,
            b.w,
            POPUP_ROW,
        )
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        if self.items.is_empty() || row == self.selected {
            return;
        }
        let b = cx.bounds();
        let old = self.selected;
        self.selected = row;
        let first = self.first;
        if row < self.first {
            self.first = row;
        } else if row >= self.first + self.max_rows {
            self.first = row + 1 - self.max_rows;
        }
        if self.first != first {
            cx.set_needs_display();
        } else {
            cx.set_needs_display_in(self.row_rect(b, old));
            cx.set_needs_display_in(self.row_rect(b, row));
        }
        cx.accessibility_changed();
    }

    fn accept(&mut self, cx: &mut EventCx) {
        if self.items.is_empty() {
            return;
        }
        let i = self.selected;
        if let Some(f) = &mut self.on_accept {
            f(cx, i);
        }
        if let Some(o) = self.overlay {
            cx.close_overlay(o);
        }
    }

    fn shape(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped_scale == scale && self.shaped.len() == self.items.len() {
            return;
        }
        let style = ui_style(theme::UI_FONT_SIZE);
        let mono = if self.ui_font {
            style.clone()
        } else {
            oxide_render::TextStyle {
                family: theme::MONO_FONT.into(),
                size: theme::UI_FONT_SIZE,
                line_height: 1.3,
                cell_grid: false,
                weight: 400.0,
            }
        };
        self.shaped = self
            .items
            .iter()
            .map(|it| {
                let hl: Vec<(Range<usize>, Color)> = if !it.matches.is_empty() {
                    it.matches
                        .iter()
                        .map(|r| (r.clone(), theme::KEYWORD))
                        .collect()
                } else if self.highlight > 0 {
                    std::iter::once((0..self.highlight.min(it.label.len()), theme::KEYWORD))
                        .collect()
                } else {
                    Vec::new()
                };
                (
                    text.shape_line(&it.label, &hl, theme::TEXT, &mono, scale),
                    text.shape_line(&it.detail, &[], theme::TEXT_MUTED, &style, scale),
                    (!it.label_detail.is_empty()).then(|| {
                        text.shape_line(&it.label_detail, &[], theme::TEXT_MUTED, &mono, scale)
                    }),
                    it.badge.map(|(c, _)| {
                        let small = ui_style(10.0);
                        text.shape_line(&c.to_string(), &[], theme::BG, &small, scale)
                    }),
                )
            })
            .collect();
        self.shaped_scale = scale;
        let badges = self
            .items
            .iter()
            .any(|i| i.badge.is_some() || i.icon.is_some());
        self.width = self
            .shaped
            .iter()
            .map(|(l, d, ld, _)| (l.width + d.width + ld.as_ref().map_or(0.0, |x| x.width)) / scale)
            .fold(0.0, f32::max)
            + 56.0
            + if badges { 22.0 } else { 0.0 };
    }
}

impl Widget for PopupList {
    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.shape(cx.text, cx.scale);
        (
            self.width.clamp(220.0, 640.0),
            self.visible_rows() as f32 * POPUP_ROW,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.shape(cx.text, s);
        for row in self.first..(self.first + self.max_rows).min(self.items.len()) {
            let r = self.row_rect(b, row);
            if row == self.selected {
                cx.scene.quad(Quad::fill(r, theme::SELECTION).rounded(4.0));
            }
            let (label, detail, label_detail, letter) = &self.shaped[row];
            let y = r.y + (POPUP_ROW - label.height / s) / 2.0;
            let mut x = r.x + 8.0;
            if let (Some((_, color)), Some(letter)) = (self.items[row].badge, letter) {
                let br = Rect::new(x, r.y + (POPUP_ROW - 14.0) / 2.0, 14.0, 14.0);
                cx.scene.quad(Quad::fill(br, color).rounded(3.0));
                let lx = br.x + (14.0 - letter.width / s) / 2.0;
                let ly = br.y + (14.0 - letter.height / s) / 2.0;
                cx.text.paint_line(cx.scene, letter, (lx, ly));
                x += 22.0;
            } else if let Some(icon) = &self.items[row].icon {
                let iy = r.y + (POPUP_ROW - ICON) / 2.0;
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    ((x * s).round() / s, (iy * s).round() / s),
                    ICON,
                    1.0,
                );
                x += 22.0;
            } else if self
                .items
                .iter()
                .any(|i| i.badge.is_some() || i.icon.is_some())
            {
                x += 22.0;
            }
            let dx = r.x + r.w - 8.0 - detail.width / s;
            // The label and its detail stop short of the right-aligned
            // detail (a long line of code, a long import path).
            let room = if detail.width > 0.0 {
                dx - 12.0
            } else {
                r.x + r.w - 8.0
            };
            cx.scene
                .push_clip(Rect::new(x, r.y, (room - x).max(0.0), r.h));
            cx.text.paint_line(cx.scene, label, (x, y));
            if let Some(ld) = label_detail {
                cx.text.paint_line(cx.scene, ld, (x + label.width / s, y));
            }
            cx.scene.pop_clip();
            cx.text.paint_line(cx.scene, detail, (dx, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let row = self.first + ((pos.1 - b.y) / POPUP_ROW).max(0.0) as usize;
                if row < self.items.len() {
                    self.select(cx, row);
                    self.accept(cx);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.items.len();
        if n == 0 {
            return false;
        }
        if *action == actions::MOVE_DOWN {
            self.select(cx, (self.selected + 1) % n);
        } else if *action == actions::MOVE_UP {
            self.select(cx, (self.selected + n - 1) % n);
        } else if *action == actions::PAGE_DOWN {
            self.select(cx, (self.selected + self.max_rows).min(n - 1));
        } else if *action == actions::PAGE_UP {
            self.select(cx, self.selected.saturating_sub(self.max_rows));
        } else if *action == actions::INSERT_NEWLINE || *action == actions::INSERT_TAB {
            self.accept(cx);
        } else if *action == actions::CANCEL {
            if let Some(o) = self.overlay {
                cx.close_overlay(o);
            }
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        !self.items.is_empty()
            && [
                actions::MOVE_DOWN,
                actions::MOVE_UP,
                actions::PAGE_DOWN,
                actions::PAGE_UP,
                actions::INSERT_NEWLINE,
                actions::INSERT_TAB,
                actions::CANCEL,
            ]
            .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Completions");
        cx.node.set_size_of_set(self.items.len());
        let b = cx.bounds;
        for row in self.first..(self.first + self.max_rows).min(self.items.len()) {
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label(format!(
                "{} {}",
                self.items[row].label, self.items[row].detail
            ));
            n.set_selected(row == self.selected);
            n.set_position_in_set(row + 1);
            n.set_bounds(cx.rect(self.row_rect(b, row)));
            cx.add_virtual_child(row as u32, n);
        }
    }

    crate::impl_as_any!();
}
