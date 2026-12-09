//! A row of icon buttons (IntelliJ's toolbars: a tool window's, or a
//! list's add, remove, move up and down): 16 px icons on 26 px buttons, a
//! hover fill, tooltips with each button's name, and disabled buttons
//! dimmed. Groups are split by a short vertical line (`groups`). A click
//! calls `on_click` with the button's index. `vertical()` stacks them (a
//! tool window's side toolbar, D-232). A button that opens a menu
//! (`menu_mark`) shows IntelliJ's small triangle in its bottom-right
//! corner (D-426). `small_hover()` draws the hover and pressed fills
//! 20 px rather than the button's 26, the buttons spaced as before
//! (RustRover's Git log toolbar, D-434). `hover_icon(i, icon)` swaps a
//! button's icon on hover instead of filling a square behind it: a round
//! close button, as a tab's (`closeSmall`, then its circled variant; D-1098).

use oxide_render::{Icon, Quad, Rect};
use taffy::{Dimension, Style};

use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

/// Called with the clicked button's index.
pub type OnClick = Box<dyn FnMut(&mut EventCx, usize)>;

const BTN: f32 = 26.0;
const GAP: f32 = 2.0;
/// The space a group separator takes, its line in the middle.
const SEP: f32 = 13.0;
/// The hover and pressed fill with `small_hover()`.
const SMALL_FILL: f32 = 20.0;

pub struct IconBar {
    /// Icon, name (the tooltip), enabled.
    buttons: Vec<(Icon, String, bool)>,
    hover: Option<usize>,
    on_click: Option<OnClick>,
    /// Where it was drawn (window px), for tooltips.
    bounds: Rect,
    /// Buttons that start a new group (after a separator).
    group_starts: Vec<usize>,
    /// Toggle buttons that are on (drawn pressed), by index.
    on: Vec<bool>,
    /// Stacked top to bottom (a tool window's side toolbar).
    vertical: bool,
    /// Buttons that open a menu (the corner triangle), by index.
    menus: Vec<usize>,
    /// Hover and pressed fills `SMALL_FILL` square, not the button's.
    small_hover: bool,
    /// Buttons left out (S22: a customised toolbar), by index; the others
    /// close up, a group's separator going with its last shown button.
    hidden: Vec<bool>,
    /// Buttons drawn with another icon while hovered, and no fill.
    hover_icons: Vec<(usize, Icon)>,
}

impl IconBar {
    pub fn new(buttons: Vec<(Icon, String)>) -> Self {
        Self {
            buttons: buttons
                .into_iter()
                .map(|(i, n)| (i, crate::i18n::tr_owned(n), true))
                .collect(),
            hover: None,
            on_click: None,
            bounds: Rect::default(),
            group_starts: Vec::new(),
            on: Vec::new(),
            vertical: false,
            menus: Vec::new(),
            small_hover: false,
            hidden: Vec::new(),
            hover_icons: Vec::new(),
        }
    }

    /// Button `i` shows `icon` while hovered, with no fill behind it: a
    /// round close button is `close_small` with `close_small_hovered`, as
    /// a tab's (D-1098).
    pub fn hover_icon(mut self, i: usize, icon: Icon) -> Self {
        self.hover_icons.push((i, icon));
        self
    }

    /// What button `i` draws: its hover icon while hovered and enabled.
    fn icon_of(&self, i: usize) -> &Icon {
        let hovered = self.hover == Some(i) && self.buttons[i].2;
        self.hover_icons
            .iter()
            .find(|(j, _)| hovered && *j == i)
            .map_or(&self.buttons[i].0, |(_, icon)| icon)
    }

    /// Show or leave out button `i` (S22); returns whether that changed
    /// (lay it out again then: its width changes).
    pub fn set_hidden(&mut self, i: usize, hidden: bool) -> bool {
        if self.hidden.len() <= i {
            self.hidden.resize(i + 1, false);
        }
        if self.hidden[i] == hidden {
            return false;
        }
        self.hidden[i] = hidden;
        if hidden && self.hover == Some(i) {
            self.hover = None;
        }
        true
    }

    /// Whether button `i` is shown.
    pub fn shown(&self, i: usize) -> bool {
        !self.hidden.get(i).copied().unwrap_or(false)
    }

    /// The group button `i` is in.
    fn group_of(&self, i: usize) -> usize {
        self.group_starts.iter().filter(|&&g| g <= i).count()
    }

    /// Before shown button `i`: the shown buttons, and the separators
    /// (one after each earlier group with a shown button).
    fn slot(&self, i: usize) -> (usize, usize) {
        let g = self.group_of(i);
        let mut groups: Vec<usize> = (0..i)
            .filter(|&j| self.shown(j))
            .map(|j| self.group_of(j))
            .filter(|&k| k < g)
            .collect();
        groups.dedup();
        ((0..i).filter(|&j| self.shown(j)).count(), groups.len())
    }

    /// A separator goes before shown button `i`: it's its group's first
    /// shown one, after another group's.
    fn sep_before(&self, i: usize) -> bool {
        let g = self.group_of(i);
        let first_in_group = !(0..i).any(|j| self.shown(j) && self.group_of(j) == g);
        first_in_group && (0..i).any(|j| self.shown(j))
    }

    /// Draw the hover and pressed fills 20 px square, centred on the
    /// icon, rather than filling the 26 px button (D-434). The buttons
    /// keep their size and spacing, so a click still lands anywhere on
    /// one.
    pub fn small_hover(mut self) -> Self {
        self.small_hover = true;
        self
    }

    /// Where button `i`'s hover and pressed fill goes (`r`, its rect).
    fn fill_rect(&self, r: Rect) -> Rect {
        if !self.small_hover {
            return r;
        }
        let inset = (BTN - SMALL_FILL) / 2.0;
        Rect::new(r.x + inset, r.y + inset, SMALL_FILL, SMALL_FILL)
    }

    /// Button `i` opens a menu: a small triangle in its bottom-right
    /// corner, as IntelliJ's New (D-426).
    pub fn menu_mark(mut self, i: usize) -> Self {
        self.menus.push(i);
        self
    }

    /// How many buttons it has.
    pub fn len(&self) -> usize {
        self.buttons.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty()
    }

    /// Stack the buttons top to bottom (D-232), groups split by a short
    /// horizontal line.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Show button `i` as a toggle that's on or off (pressed when on);
    /// returns its rect if that changed (repaint it).
    pub fn set_on(&mut self, i: usize, on: bool) -> Option<Rect> {
        if self.on.len() <= i {
            self.on.resize(i + 1, false);
        }
        if self.on[i] == on {
            return None;
        }
        self.on[i] = on;
        Some(self.rect(self.bounds, i))
    }

    /// Split the buttons into groups of these sizes (IntelliJ's toolbar
    /// separators), e.g. `[3, 3, 1]`.
    pub fn groups(mut self, sizes: &[usize]) -> Self {
        let mut at = 0;
        self.group_starts = sizes
            .iter()
            .take(sizes.len().saturating_sub(1))
            .map(|n| {
                at += n;
                at
            })
            .collect();
        self
    }

    pub fn on_click(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// A new click handler (the declarative layer's rebuild).
    pub fn set_on_click(&mut self, f: impl FnMut(&mut EventCx, usize) + 'static) {
        self.on_click = Some(Box::new(f));
    }

    /// Button `i`'s icon and name (a toggle's two states, D-428); returns
    /// its rect (repaint it).
    pub fn set_icon(&mut self, i: usize, icon: Icon, name: &str) -> Option<Rect> {
        let b = self.buttons.get_mut(i)?;
        b.0 = icon;
        b.1 = name.to_string();
        Some(self.rect(self.bounds, i))
    }

    /// Enable or disable button `i`; returns its rect if that changed
    /// (repaint it).
    pub fn set_enabled(&mut self, i: usize, enabled: bool) -> Option<Rect> {
        let b = self.buttons.get_mut(i)?;
        if b.2 == enabled {
            return None;
        }
        b.2 = enabled;
        Some(self.rect(self.bounds, i))
    }

    /// Whether toggle `i` is on.
    pub fn is_on(&self, i: usize) -> bool {
        self.on.get(i).copied().unwrap_or(false)
    }

    /// Button `i`'s name (its tooltip).
    pub fn tooltip_of(&self, i: usize) -> &str {
        self.buttons.get(i).map_or("", |b| b.1.as_str())
    }

    /// Button `i`'s rect where it was last drawn (window px): to open its
    /// menu under it.
    pub fn button_rect(&self, i: usize) -> Rect {
        self.rect(self.bounds, i)
    }

    fn rect(&self, b: Rect, i: usize) -> Rect {
        let (n, seps) = self.slot(i);
        let along = n as f32 * (BTN + GAP) + seps as f32 * SEP;
        if self.vertical {
            return Rect::new(b.x + (b.w - BTN) / 2.0, b.y + along, BTN, BTN);
        }
        Rect::new(b.x + along, b.y + (b.h - BTN) / 2.0, BTN, BTN)
    }

    fn at(&self, b: Rect, pos: (f32, f32)) -> Option<usize> {
        (0..self.buttons.len())
            .filter(|&i| self.shown(i))
            .find(|&i| {
                let r = self.rect(b, i);
                pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
            })
    }
}

impl Widget for IconBar {
    /// A menu hangs from one of its buttons (a tool window's options):
    /// a click on that button only closes it (D-1132).
    fn is_dropdown_button(&self, frame: Rect, anchor: Rect) -> bool {
        (0..self.buttons.len())
            .any(|i| self.shown(i) && crate::kit::same_rect(self.rect(frame, i), anchor))
    }

    fn style(&self) -> Style {
        let (w, h) = if self.vertical {
            (Dimension::length(BTN + 2.0), Dimension::auto())
        } else {
            (Dimension::auto(), Dimension::length(BTN + 2.0))
        };
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: w,
                height: h,
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let shown: Vec<usize> = (0..self.buttons.len()).filter(|&i| self.shown(i)).collect();
        let n = shown.len() as f32;
        let seps = shown.iter().filter(|&&i| self.sep_before(i)).count() as f32 * SEP;
        let along = (n * (BTN + GAP) - GAP + seps).max(0.0);
        if self.vertical {
            (BTN + 2.0, along)
        } else {
            (along, BTN + 2.0)
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        self.at(self.bounds, pos).map(|i| self.buttons[i].1.clone())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        for (i, (_, _, enabled)) in self.buttons.iter().enumerate() {
            if !self.shown(i) {
                continue;
            }
            let icon = self.icon_of(i);
            let swaps = self.hover_icons.iter().any(|(j, _)| *j == i);
            let r = self.rect(b, i);
            let fill = self.fill_rect(r);
            if self.on.get(i).copied().unwrap_or(false) {
                cx.scene
                    .quad(Quad::fill(fill, theme::ICON_PRESSED.get()).rounded(4.0));
            } else if *enabled && self.hover == Some(i) && !swaps {
                cx.scene
                    .quad(Quad::fill(fill, theme::ICON_HOVER.get()).rounded(4.0));
            }
            // A group's separator: a short line in the gap before it.
            if self.sep_before(i) {
                let line = if self.vertical {
                    let y = (r.y - GAP - SEP / 2.0).round();
                    Rect::new(r.x + 5.0, y, r.w - 10.0, 1.0)
                } else {
                    let x = (r.x - GAP - SEP / 2.0).round();
                    Rect::new(x, r.y + 5.0, 1.0, r.h - 10.0)
                };
                cx.scene.quad(Quad::fill(line, theme::LINE.get()));
            }
            let opacity = if *enabled { 1.0 } else { 0.35 };
            cx.text.paint_icon(
                cx.scene,
                icon,
                (r.x + (r.w - 16.0) / 2.0, r.y + (r.h - 16.0) / 2.0),
                16.0,
                opacity,
            );
            if self.menus.contains(&i) {
                // A right triangle, its right angle at the icon's bottom
                // right: rows of device pixels, widening downward.
                let s = cx.scale;
                let size = 4.0;
                let right = ((r.x + r.w - 5.0) * s).round() / s;
                let bottom = ((r.y + r.h - 5.0) * s).round() / s;
                let rows = (size * s).round() as i32;
                let c = theme::UI_TEXT_SECONDARY.get().with_alpha(opacity);
                for k in 0..rows {
                    let w = (k + 1) as f32 / s;
                    let y = bottom - (rows - k) as f32 / s;
                    cx.scene
                        .quad(Quad::fill(Rect::new(right - w, y, w, 1.0 / s), c));
                }
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let h = self.at(b, *pos);
                if h != self.hover {
                    for r in [self.hover, h].into_iter().flatten() {
                        cx.set_needs_display_in(self.rect(b, r));
                    }
                    self.hover = h;
                }
                true
            }
            Event::MouseExited => {
                if let Some(h) = self.hover.take() {
                    cx.set_needs_display_in(self.rect(b, h));
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.at(b, *pos).filter(|&i| self.buttons[i].2)
                    && let Some(f) = &mut self.on_click
                {
                    f(cx, i);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu hanging from one of its buttons closes on a click on that
    /// button, which isn't clicked (D-1132); a click on another button
    /// closes it and is.
    #[test]
    fn a_click_on_its_menus_button_only_closes_the_menu() {
        use crate::kit::widgets::Panel;
        use crate::kit::{OverlayOptions, Placement, WidgetTree};
        use std::cell::RefCell;
        use std::rc::Rc;
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let clicked: Rc<RefCell<Vec<usize>>> = Rc::default();
        let c = clicked.clone();
        let icon = crate::icons::general_filter().clone();
        let bar = tree.add_child(
            root,
            IconBar::new(vec![(icon.clone(), "A".into()), (icon, "Options".into())])
                .on_click(move |_, i| c.borrow_mut().push(i)),
        );
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.layout((400.0, 300.0), 1.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let menu = |tree: &mut WidgetTree| {
            let r = tree.get_mut_quiet::<IconBar>(bar).unwrap().button_rect(1);
            tree.show_overlay(
                Panel::new(Style::default()),
                r,
                OverlayOptions {
                    placement: Placement::Below,
                    ..Default::default()
                },
            );
        };
        let centre = |tree: &mut WidgetTree, i: usize| {
            let r = tree.get_mut_quiet::<IconBar>(bar).unwrap().button_rect(i);
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        menu(&mut tree);
        let at = centre(&mut tree, 1);
        assert!(tree.mouse_down(at, winit::event::MouseButton::Left, 1));
        tree.mouse_up(at, winit::event::MouseButton::Left);
        assert!(tree.overlays().is_empty());
        assert!(clicked.borrow().is_empty(), "its button wasn't clicked");
        menu(&mut tree);
        let at = centre(&mut tree, 0);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        assert!(tree.overlays().is_empty());
        assert_eq!(*clicked.borrow(), vec![0], "another button was");
    }

    /// `small_hover` shrinks the fill, not the button (D-434).
    #[test]
    fn a_small_hover_fills_less_than_the_button() {
        let bar = IconBar::new(Vec::new());
        let r = Rect::new(10.0, 20.0, BTN, BTN);
        assert_eq!(bar.fill_rect(r), r);
        let small = IconBar::new(Vec::new()).small_hover();
        assert_eq!(small.fill_rect(r), Rect::new(13.0, 23.0, 20.0, 20.0));
    }

    /// A hover icon replaces the button's while hovered (and enabled).
    #[test]
    fn a_hover_icon_swaps_in_while_hovered() {
        let close = crate::icons::close_small().clone();
        let round = crate::icons::close_small_hovered().clone();
        let mut bar =
            IconBar::new(vec![(close.clone(), "Close".into())]).hover_icon(0, round.clone());
        assert!(std::ptr::eq(bar.icon_of(0), &bar.buttons[0].0));
        bar.hover = Some(0);
        assert!(std::ptr::eq(bar.icon_of(0), &bar.hover_icons[0].1));
        bar.set_enabled(0, false);
        assert!(
            std::ptr::eq(bar.icon_of(0), &bar.buttons[0].0),
            "not when disabled"
        );
    }

    /// Buttons left out (S22): the others close up, and a group whose
    /// buttons are all hidden takes its separator with it.
    #[test]
    fn hidden_buttons_close_up() {
        let icon = || crate::icons::run_rerun().clone();
        let mut bar =
            IconBar::new((0..5).map(|i| (icon(), format!("b{i}"))).collect()).groups(&[2, 2, 1]);
        let b = Rect::new(0.0, 0.0, 300.0, BTN + 2.0);
        assert_eq!(bar.rect(b, 2).x, 2.0 * (BTN + GAP) + SEP);
        assert!(bar.set_hidden(0, true));
        assert!(!bar.set_hidden(0, true));
        assert_eq!(bar.rect(b, 1).x, 0.0, "the first now");
        assert_eq!(bar.rect(b, 2).x, (BTN + GAP) + SEP);
        // The middle group hidden: one separator between the others.
        bar.set_hidden(2, true);
        bar.set_hidden(3, true);
        assert_eq!(bar.rect(b, 4).x, (BTN + GAP) + SEP);
        assert_eq!(bar.at(b, (1.0, 5.0)), Some(1));
        assert!(!bar.shown(3));
    }
}
