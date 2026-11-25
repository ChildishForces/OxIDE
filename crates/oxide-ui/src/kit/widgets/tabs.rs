//! A tab bar (editor and tool window tabs), in IntelliJ's New UI design
//! (D-131): each tab an icon and a title, then a spinner while it's
//! working, then a close button (on the selected and hovered tab) or a
//! modified dot. The selected tab is an outlined pill: grey, or blue while
//! the bar's group has the keyboard focus if the owner says so
//! (`set_focused`: editor tabs; tool window tabs stay grey, as RustRover's
//! terminal, D-146). A plain border runs below the
//! bar; tabs scroll horizontally when they overflow.
//!
//! The bar only shows tabs and reports clicks (`on_select`, `on_close`);
//! the owner (e.g. the workbench's editor area) changes the model through
//! `tree.get_mut_quiet::<TabBar>(id)` and the `set_*` methods, which return
//! the rects to repaint, so selection and hover changes repaint two tabs,
//! not the bar.

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

pub const TAB_BAR_HEIGHT: f32 = 38.0;
/// Inside a pill: padding left and right, the icon and gaps.
const PAD: f32 = 8.0;
const PAD_RIGHT: f32 = 6.0;
const ICON: f32 = 16.0;
const CLOSE: f32 = 16.0;
const GAP: f32 = 6.0;
const SPINNER: f32 = 12.0;
/// Pills are this tall (IntelliJ's 28), this far apart, from the bar's left.
const PILL: f32 = 28.0;
/// The small variant's (tool window titles, D-137): less vertical padding,
/// a little more before the title; the same font.
const PILL_SMALL: f32 = 22.0;
const PAD_SMALL: f32 = 10.0;
const SPACING: f32 = 4.0;
const LEFT: f32 = 6.0;
const RADIUS: f32 = 6.0;
/// The selected tab (sampled from IntelliJ's New UI dark), and with focus.
const SELECTED: crate::theme::Token = theme::TAB_SELECTED;
const SELECTED_BORDER: crate::theme::Token = theme::TAB_SELECTED_BORDER;
const FOCUSED: crate::theme::Token = theme::TAB_FOCUSED;
const FOCUSED_BORDER: crate::theme::Token = theme::TAB_FOCUSED_BORDER;
const HOVER: crate::theme::Token = theme::TAB_HOVER;
/// The spinner: dots, and how long each step shows.
const DOTS: usize = 8;
const STEP: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabItem {
    pub title: String,
    pub modified: bool,
    /// Shown before the title (a file type's icon).
    pub icon: Option<oxide_render::Icon>,
    /// Something is running for it: a spinner before the close button.
    pub working: bool,
    /// The title's colour, if not the default (a file's VCS status).
    pub color: Option<crate::theme::Paint>,
    /// Shown when the mouse rests on it (a file's full path, D-230).
    pub tooltip: Option<String>,
}

/// Called with the tab index.
pub type TabCallback = Box<dyn FnMut(&mut EventCx, usize)>;

/// Called with the tab index and where it was right-clicked (window px).
pub type TabMenuCallback = Box<dyn FnMut(&mut EventCx, usize, (f32, f32))>;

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
    /// A right-click on a tab: its context menu (D-230).
    on_menu: Option<TabMenuCallback>,
    /// In a row with other things (a tool window's title, D-130): as tall
    /// as its parent, sharing its width, no background or border.
    inline: bool,
    /// The bar's group has the keyboard focus: the selected tab is blue.
    focused: bool,
    /// Smaller pills (tool window titles), as IntelliJ's small tabs.
    small: bool,
    /// When spinners started (their phase).
    epoch: std::time::Instant,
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
            on_menu: None,
            inline: false,
            focused: false,
            small: false,
            epoch: std::time::Instant::now(),
        }
    }

    /// Whether the bar's group (its editor, its terminal) has the keyboard
    /// focus; returns what to repaint (the selected tab).
    pub fn set_focused(&mut self, focused: bool) -> Vec<Rect> {
        if focused == self.focused {
            return Vec::new();
        }
        self.focused = focused;
        self.selected
            .map(|i| self.tab_rect(i))
            .into_iter()
            .collect()
    }

    /// Called on a right-click on a tab, with where (D-230).
    pub fn on_menu(mut self, f: impl FnMut(&mut EventCx, usize, (f32, f32)) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// For a row shared with other things, e.g. a tool window's title
    /// accessory: as tall as the row, taking the width left, drawn over
    /// the row's own background with no border below.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// IntelliJ's small tabs (a tool window's title row): 22 px pills
    /// instead of 28, the same font (D-137).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    fn pill_height(&self) -> f32 {
        if self.small { PILL_SMALL } else { PILL }
    }

    fn pad(&self) -> f32 {
        if self.small { PAD_SMALL } else { PAD }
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
        let width_changes = self.tabs.get(i).is_none_or(|t| {
            t.title != item.title
                || t.working != item.working
                || t.icon.is_some() != item.icon.is_some()
        });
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
        // Centred; a bar's bottom border isn't part of its height.
        let room = if self.inline { r.h } else { r.h - 1.0 };
        let h = self.pill_height().min(room - 4.0);
        Rect::new(r.x, r.y + ((room - h) / 2.0).round(), r.w, h)
    }

    /// Where a working tab's spinner goes: before the close button.
    fn spinner_rect(&self, i: usize) -> Rect {
        let c = self.close_rect(i);
        Rect::new(
            c.x - 4.0 - SPINNER,
            c.y + (c.h - SPINNER) / 2.0,
            SPINNER,
            SPINNER,
        )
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
            t.x + t.w - PAD_RIGHT - CLOSE,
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

    /// Tabs that can't close (no `on_close`: views, not documents) have
    /// no close button and no room for one.
    fn shows_close(&self, i: usize) -> bool {
        self.on_close.is_some() && (self.selected == Some(i) || self.hover == Some(i))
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
        let pad = self.pad();
        let mut x = LEFT;
        self.layout.clear();
        for (i, tab) in self.tabs.iter().enumerate() {
            let line = match &self.shaped[i] {
                Some((s, l)) if *s == scale => l.clone(),
                _ => {
                    let color = tab.color.map_or(theme::UI_TEXT.get(), |p| p.get());
                    let l = text.shape_line(&tab.title, &[], color, &style, scale);
                    self.shaped[i] = Some((scale, l.clone()));
                    l
                }
            };
            let icon = if tab.icon.is_some() { ICON + GAP } else { 0.0 };
            let spinner = if tab.working { SPINNER + 4.0 } else { 0.0 };
            let close = if self.on_close.is_some() {
                GAP + CLOSE + PAD_RIGHT
            } else {
                pad
            };
            let w = pad + icon + line.width / scale + spinner + close;
            self.layout.push((x, w.round()));
            x += w.round() + SPACING;
        }
    }
}

/// IntelliJ's spinner: dots in a ring, the brightest one stepping round,
/// redrawing only its own rect each step while shown.
fn draw_spinner(cx: &mut DrawCx, r: Rect, epoch: std::time::Instant) {
    let elapsed = epoch.elapsed();
    let phase = (elapsed.as_millis() / STEP.as_millis()) as usize % DOTS;
    let (cx0, cy0) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (ring, dot) = (r.w / 2.0 - 1.6, 1.6);
    for k in 0..DOTS {
        let a = k as f32 / DOTS as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        // The newest dot brightest, trailing off behind it.
        let age = (phase + DOTS - k) % DOTS;
        let alpha = 1.0 - age as f32 / DOTS as f32 * 0.8;
        let c = Rect::new(
            cx0 + ring * a.cos() - dot,
            cy0 + ring * a.sin() - dot,
            2.0 * dot,
            2.0 * dot,
        );
        cx.scene
            .quad(Quad::fill(c, theme::UI_TEXT_SECONDARY.with_alpha(alpha)).rounded(dot));
    }
    let next = epoch + STEP * (elapsed.as_millis() / STEP.as_millis() + 1) as u32;
    cx.set_needs_display_in_at(r, next);
}

impl Widget for TabBar {
    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.tabs.len()];
    }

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
        (w, self.pill_height())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let scale = cx.scale;
        self.ensure_layout(cx.text, scale);
        if !self.inline {
            cx.scene.quad(Quad::fill(b, theme::BG.get()));
            // A plain border separates the bar from what's below.
            cx.scene.quad(Quad::fill(
                Rect::new(b.x, b.y + b.h - 1.0, b.w, 1.0),
                theme::SHELL.get(),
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
                let (fill, border) = if self.focused {
                    (FOCUSED, FOCUSED_BORDER)
                } else {
                    (SELECTED, SELECTED_BORDER)
                };
                cx.scene.quad(
                    Quad::fill(pill, fill.get())
                        .rounded(RADIUS)
                        .border(1.0, border.get()),
                );
            } else if self.hover == Some(i) {
                cx.scene.quad(Quad::fill(pill, HOVER.get()).rounded(RADIUS));
            }
            let mut x = r.x + self.pad();
            if let Some(icon) = &self.tabs[i].icon {
                let y = pill.y + (pill.h - ICON) / 2.0;
                let at = ((x * scale).round() / scale, (y * scale).round() / scale);
                cx.text.paint_icon(cx.scene, icon, at, ICON, 1.0);
                x += ICON + GAP;
            }
            if let Some((_, line)) = &self.shaped[i] {
                let line = line.clone();
                let y = pill.y + (pill.h - line.height / scale) / 2.0;
                cx.text
                    .paint_line(cx.scene, &line, ((x * scale).round() / scale, y));
            }
            if self.tabs[i].working {
                let sr = self.spinner_rect(i);
                draw_spinner(cx, sr, self.epoch);
            }
            // Close button (hover/selected) or modified dot.
            let c = self.close_rect(i);
            if self.shows_close(i) {
                // IntelliJ's `closeSmall` icon; hovered, its circled
                // variant.
                let icon = if self.hover_close == Some(i) {
                    crate::icons::close_small_hovered()
                } else {
                    crate::icons::close_small()
                };
                let at = ((c.x * scale).round() / scale, (c.y * scale).round() / scale);
                cx.text.paint_icon(cx.scene, icon, at, CLOSE, 1.0);
            } else if self.tabs[i].modified {
                let d = 6.0;
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(c.x + (c.w - d) / 2.0, c.y + (c.h - d) / 2.0, d, d),
                        theme::TEXT_MUTED.get(),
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
                if *button == MouseButton::Right {
                    if let Some(f) = &mut self.on_menu {
                        f(cx, i, *pos);
                    }
                    return true;
                }
                let close = (*button == MouseButton::Middle && self.on_close.is_some())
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

    /// A tab's tooltip (its file's path, D-230).
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        self.tabs.get(self.tab_at(pos)?)?.tooltip.clone()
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
                ..Default::default()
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
    fn working_tabs_widen_for_a_spinner_and_focus_repaints_the_selected_tab() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, mut text) = bar(log);
        let before = tree.get_mut_quiet::<TabBar>(id).unwrap().tab_rect(1).w;
        let item = TabItem {
            title: "lib.rs".into(),
            working: true,
            ..Default::default()
        };
        let r = tree.get_mut::<TabBar>(id).unwrap().set_tab(1, item);
        assert!(r.w > 0.0, "repaints");
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let b = tree.get_mut_quiet::<TabBar>(id).unwrap();
        assert_eq!(b.tab_rect(1).w, before + SPINNER + 4.0);
        let s = b.spinner_rect(1);
        let c = b.close_rect(1);
        assert!(s.x + s.w <= c.x, "the spinner sits before the close button");
        // Focus changes repaint only the selected tab.
        let sel = b.tab_rect(0);
        assert_eq!(b.set_focused(true), vec![sel]);
        assert!(b.set_focused(true).is_empty());
    }

    /// A tab's tooltip is its file's path; a right-click asks for its
    /// menu, without selecting it (D-230).
    #[test]
    fn tabs_show_their_tooltip_and_ask_for_a_menu_on_a_right_click() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let (mut tree, id, _text) = bar(log.clone());
        let menu = Rc::new(RefCell::new(Vec::new()));
        let m = menu.clone();
        let b = tree.get_mut::<TabBar>(id).unwrap();
        b.on_menu = Some(Box::new(move |_, i, pos| m.borrow_mut().push((i, pos))));
        let mut item = b.tabs[1].clone();
        item.tooltip = Some("~/p/src/lib.rs".into());
        b.set_tab(1, item);
        let r = b.tab_rect(1);
        let at = (r.x + 5.0, r.y + r.h / 2.0);
        assert_eq!(b.tooltip(at).as_deref(), Some("~/p/src/lib.rs"));
        let r0 = b.tab_rect(0);
        assert_eq!(b.tooltip((r0.x + 5.0, r0.y + 5.0)), None, "none set");
        tree.mouse_down(at, MouseButton::Right, 1);
        assert_eq!(*menu.borrow(), [(1, at)]);
        assert!(log.borrow().is_empty(), "not selected or closed");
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
