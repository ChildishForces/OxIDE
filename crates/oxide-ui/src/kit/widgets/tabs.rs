//! A tab bar (editor tabs): titles with a modified dot, a close button on
//! hover or selection, tabs as rounded pills floating free of the bar's
//! edges (the selected one filled), a plain border below the bar, and
//! horizontal scrolling when tabs overflow.
//!
//! The bar only shows tabs and reports clicks (`on_select`, `on_close`);
//! the owner (e.g. the workbench's editor area) changes the model through
//! `tree.get_mut_quiet::<TabBar>(id)` and the `set_*` methods, which return
//! the rects to repaint, so selection and hover changes repaint two tabs,
//! not the bar.

use oxide_render::{Color, Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

pub const TAB_BAR_HEIGHT: f32 = 34.0;
const PAD: f32 = 12.0;
const CLOSE: f32 = 16.0;
const GAP: f32 = 6.0;
/// Tabs float free of the bar's edges as rounded pills (D-109): inset this
/// much top and bottom, this far apart, and from the bar's left.
const INSET: f32 = 5.0;
const SPACING: f32 = 4.0;
const LEFT: f32 = 6.0;
const RADIUS: f32 = 6.0;
const SELECTED: Color = Color::hex(0x43474a);
const HOVER: Color = Color::hex(0x36393b);

#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    pub title: String,
    pub modified: bool,
}

/// Called with the tab index.
pub type TabCallback = Box<dyn FnMut(&mut EventCx, usize)>;

pub struct TabBar {
    tabs: Vec<TabItem>,
    selected: Option<usize>,
    hover: Option<usize>,
    hover_close: Option<usize>,
    /// Horizontal scroll, logical px.
    scroll: f32,
    /// Per tab: (x offset from the bar's left before scrolling, width),
    /// and the shaped title; computed when drawn.
    layout: Vec<(f32, f32)>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
    bounds: Rect,
    on_select: Option<TabCallback>,
    on_close: Option<TabCallback>,
    /// In a row with other things (a tool window's title, D-130): as tall
    /// as its parent, sharing its width, no background or border.
    inline: bool,
}

impl Default for TabBar {
    fn default() -> Self {
        Self::new()
    }
}

impl TabBar {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            selected: None,
            hover: None,
            hover_close: None,
            scroll: 0.0,
            layout: Vec::new(),
            shaped: Vec::new(),
            bounds: Rect::default(),
            on_select: None,
            on_close: None,
            inline: false,
        }
    }

    /// For a row shared with other things, e.g. a tool window's title
    /// accessory: as tall as the row, taking the width left, drawn over
    /// the row's own background with no border below.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    pub fn on_select(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    pub fn on_close(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_close = Some(Box::new(f));
        self
    }

    pub fn tabs(&self) -> &[TabItem] {
        &self.tabs
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Replace all tabs; returns the bar's rect to repaint.
    pub fn set_tabs(&mut self, tabs: Vec<TabItem>, selected: Option<usize>) -> Rect {
        self.shaped = vec![None; tabs.len()];
        self.tabs = tabs;
        self.selected = selected.filter(|&i| i < self.tabs.len());
        self.hover = None;
        self.hover_close = None;
        self.layout.clear();
        self.bounds
    }

    /// Change one tab's title or modified dot; returns what to repaint.
    pub fn set_tab(&mut self, i: usize, item: TabItem) -> Rect {
        if self.tabs.get(i) == Some(&item) {
            return Rect::default();
        }
        let width_changes = self.tabs.get(i).is_none_or(|t| t.title != item.title);
        if let Some(t) = self.tabs.get_mut(i) {
            *t = item;
        }
        if let Some(s) = self.shaped.get_mut(i) {
            *s = None;
        }
        if width_changes {
            self.layout.clear();
            self.bounds // later tabs move
        } else {
            self.tab_rect(i)
        }
    }

    /// Select a tab; returns the rects to repaint (old and new tab).
    pub fn set_selected(&mut self, i: Option<usize>) -> Vec<Rect> {
        let i = i.filter(|&i| i < self.tabs.len());
        if i == self.selected {
            return Vec::new();
        }
        let old = self.selected;
        self.selected = i;
        let mut rects: Vec<Rect> = [old, i]
            .into_iter()
            .flatten()
            .map(|t| self.tab_rect(t))
            .collect();
        // Keep the selected tab in view.
        if let Some(i) = i
            && let Some(&(x, w)) = self.layout.get(i)
        {
            let view = self.bounds.w;
            let before = self.scroll;
            if x - self.scroll < 0.0 {
                self.scroll = x;
            } else if x + w - self.scroll > view {
                self.scroll = x + w - view;
            }
            if self.scroll != before {
                rects = vec![self.bounds];
            }
        }
        rects
    }

    fn total_width(&self) -> f32 {
        self.layout.last().map_or(0.0, |&(x, w)| x + w)
    }

    /// The tab's pill: its rect inset from the bar's edges.
    fn pill_rect(&self, i: usize) -> Rect {
        let r = self.tab_rect(i);
        if self.inline {
            return Rect::new(r.x, r.y + 3.0, r.w, r.h - 6.0);
        }
        Rect::new(r.x, r.y + INSET, r.w, r.h - 2.0 * INSET - 1.0)
    }

    /// The tab's rect in window coordinates (as last drawn): its slot, the
    /// bar's full height (what repaints and takes clicks).
    pub fn tab_rect(&self, i: usize) -> Rect {
        match self.layout.get(i) {
            Some(&(x, w)) => Rect::new(
                self.bounds.x + x - self.scroll,
                self.bounds.y,
                w,
                self.bounds.h,
            ),
            None => self.bounds,
        }
    }

    fn close_rect(&self, i: usize) -> Rect {
        let t = self.pill_rect(i);
        Rect::new(
            t.x + t.w - PAD - CLOSE + 4.0,
            t.y + (t.h - CLOSE) / 2.0,
            CLOSE,
            CLOSE,
        )
    }

    fn tab_at(&self, pos: (f32, f32)) -> Option<usize> {
        (0..self.layout.len()).find(|&i| {
            let r = self.tab_rect(i);
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        })
    }

    fn in_close(&self, i: usize, pos: (f32, f32)) -> bool {
        let r = self.close_rect(i);
        pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
    }

    fn shows_close(&self, i: usize) -> bool {
        self.selected == Some(i) || self.hover == Some(i)
    }

    /// Shape titles and lay tabs out (draw time, when a text system exists).
    fn ensure_layout(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped.len() != self.tabs.len() {
            self.shaped = vec![None; self.tabs.len()];
            self.layout.clear();
        }
        if self.layout.len() == self.tabs.len()
            && self
                .shaped
                .iter()
                .all(|s| s.as_ref().is_some_and(|(s, _)| *s == scale))
        {
            return;
        }
        let style = ui_style(theme::UI_FONT_SIZE);
        let mut x = LEFT;
        self.layout.clear();
        for (i, tab) in self.tabs.iter().enumerate() {
            let line = match &self.shaped[i] {
                Some((s, l)) if *s == scale => l.clone(),
                _ => {
                    let l = text.shape_line(&tab.title, &[], theme::TEXT, &style, scale);
                    self.shaped[i] = Some((scale, l.clone()));
                    l
                }
            };
            let w = PAD + line.width / scale + GAP + CLOSE + PAD;
            self.layout.push((x, w.round()));
            x += w.round() + SPACING;
        }
    }
}

impl Widget for TabBar {
    fn style(&self) -> Style {
        if self.inline {
            // As wide as its tabs (so what follows sits after them),
            // shrinking (and scrolling) when the row runs out of room.
            return Style {
                flex_grow: 0.0,
                flex_shrink: 1.0,
                min_size: taffy::Size {
                    width: taffy::LengthPercentageAuto::length(0.0),
                    height: taffy::LengthPercentageAuto::auto(),
                },
                size: taffy::Size {
                    width: Dimension::auto(),
                    height: Dimension::percent(1.0),
                },
                ..Default::default()
            };
        }
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(TAB_BAR_HEIGHT),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        if !self.inline {
            return (0.0, TAB_BAR_HEIGHT);
        }
        self.ensure_layout(cx.text, cx.scale);
        let w = self.layout.last().map_or(0.0, |(x, w)| x + w + LEFT);
        (w, 26.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let scale = cx.scale;
        self.ensure_layout(cx.text, scale);
        if !self.inline {
            cx.scene.quad(Quad::fill(b, theme::BG));
            // A plain border separates the bar from what's below.
            cx.scene.quad(Quad::fill(
                Rect::new(b.x, b.y + b.h - 1.0, b.w, 1.0),
                theme::SHELL,
            ));
        }
        for i in 0..self.tabs.len() {
            let r = self.tab_rect(i);
            if r.x + r.w < b.x || r.x > b.x + b.w {
                continue;
            }
            let selected = self.selected == Some(i);
            let pill = self.pill_rect(i);
            if selected {
                cx.scene.quad(Quad::fill(pill, SELECTED).rounded(RADIUS));
            } else if self.hover == Some(i) {
                cx.scene.quad(Quad::fill(pill, HOVER).rounded(RADIUS));
            }
            if let Some((_, line)) = &self.shaped[i] {
                let line = line.clone();
                let y = pill.y + (pill.h - line.height / scale) / 2.0;
                let x = (r.x + PAD) * scale;
                cx.text.paint_line(cx.scene, &line, (x.round() / scale, y));
            }
            // Close button (hover/selected) or modified dot.
            let c = self.close_rect(i);
            if self.shows_close(i) {
                if self.hover_close == Some(i) {
                    cx.scene
                        .quad(Quad::fill(c, Color::hex(0x5a5e60)).rounded(3.0));
                }
                let (cxm, cym) = (c.x + c.w / 2.0, c.y + c.h / 2.0);
                let col = theme::TEXT_MUTED;
                // An × from two thin bars isn't possible without rotation;
                // use the glyph, as the checkbox does.
                let line = cx.text.shape_line("×", &[], col, &ui_style(14.0), scale);
                cx.text.paint_line(
                    cx.scene,
                    &line,
                    (
                        cxm - line.width / scale / 2.0,
                        cym - line.height / scale / 2.0,
                    ),
                );
            } else if self.tabs[i].modified {
                let d = 6.0;
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(c.x + (c.w - d) / 2.0, c.y + (c.h - d) / 2.0, d, d),
                        theme::TEXT_MUTED,
                    )
                    .rounded(d / 2.0),
                );
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let hover = self.tab_at(*pos);
                // Hovering a tab shows its close button, so it can be hovered.
                let hover_close = hover.filter(|&i| self.in_close(i, *pos));
                if (hover, hover_close) != (self.hover, self.hover_close) {
                    for i in [self.hover, hover].into_iter().flatten() {
                        cx.set_needs_display_in(self.tab_rect(i));
                    }
                    self.hover = hover;
                    self.hover_close = hover_close;
                }
                true
            }
            Event::MouseExited => {
                if let Some(i) = self.hover.take() {
                    cx.set_needs_display_in(self.tab_rect(i));
                }
                self.hover_close = None;
                true
            }
            Event::MouseDown { pos, button, .. } => {
                let Some(i) = self.tab_at(*pos) else {
                    return true;
                };
                let close = *button == MouseButton::Middle
                    || (*button == MouseButton::Left
                        && self.shows_close(i)
                        && self.in_close(i, *pos));
                let cb = if close {
                    &mut self.on_close
                } else {
                    &mut self.on_select
                };
                if let Some(f) = cb {
                    f(cx, i);
                }
                true
            }
            Event::Scroll { dx, dy, .. } => {
                let max = (self.total_width() - self.bounds.w).max(0.0);
                // Vertical wheels scroll tabs too, as in IntelliJ.
                let d = if dx.abs() > dy.abs() { *dx } else { *dy };
                let s = cx.scale();
                let to = ((self.scroll + d).clamp(0.0, max) * s).round() / s;
                if to != self.scroll {
                    self.scroll = to;
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TabList);
        for (i, tab) in self.tabs.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::Tab);
            n.set_label(tab.title.as_str());
            if self.selected == Some(i) {
                n.set_selected(true);
            }
            let r = self.tab_rect(i);
            n.set_bounds(cx.rect(r));
            cx.add_virtual_child(i as u32, n);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;

    fn bar(
        log: Rc<RefCell<Vec<String>>>,
    ) -> (WidgetTree, crate::kit::WidgetId, oxide_render::TextSystem) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let (a, b) = (log.clone(), log);
        let id = tree.add_child(
            root,
            TabBar::new()
                .on_select(move |_, i| a.borrow_mut().push(format!("select {i}")))
                .on_close(move |_, i| b.borrow_mut().push(format!("close {i}"))),
        );
        let tabs = ["main.rs", "lib.rs", "state.rs"]
            .iter()
            .map(|t| TabItem {
                title: t.to_string(),
                modified: false,
            })
            .collect();
        tree.get_mut::<TabBar>(id).unwrap().set_tabs(tabs, Some(0));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((600.0, 400.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        (tree, id, text)
    }

    #[test]
    fn clicks_select_and_close_and_selection_repaints_two_tabs() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _) = bar(log.clone());
        let r1 = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1);
        assert!(r1.w > 40.0 && r1.x > 0.0, "laid out: {r1:?}");
        // Click the middle of tab 1's title: select.
        tree.mouse_down((r1.x + 15.0, r1.y + r1.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((r1.x + 15.0, r1.y + r1.h / 2.0), MouseButton::Left);
        // Middle-click tab 2: close.
        let r2 = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(2);
        tree.mouse_down((r2.x + 15.0, r2.y + 10.0), MouseButton::Middle, 1);
        assert_eq!(*log.borrow(), ["select 1", "close 2"]);

        let rects = tree
            .get_mut_quiet::<TabBar>(id)
            .unwrap()
            .set_selected(Some(1));
        assert_eq!(rects.len(), 2, "old and new tab only");
        assert_eq!(
            tree.get_mut_quiet::<TabBar>(id).unwrap().selected(),
            Some(1)
        );
        assert!(
            tree.get_mut_quiet::<TabBar>(id)
                .unwrap()
                .set_selected(Some(1))
                .is_empty()
        );
    }

    #[test]
    fn the_close_button_of_the_selected_tab_closes_it() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _) = bar(log.clone());
        let c = tree.get_mut_quiet::<TabBar>(id).unwrap().close_rect(0);
        tree.mouse_down((c.x + c.w / 2.0, c.y + c.h / 2.0), MouseButton::Left, 1);
        assert_eq!(*log.borrow(), ["close 0"]);
    }
}
