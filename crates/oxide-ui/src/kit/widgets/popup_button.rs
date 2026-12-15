//! A pop-up button (`NSPopUpButton`, IntelliJ's combo box): the chosen
//! option's title and a chevron in a field-like box; a click, Space, Enter
//! or ↓ opens the options below it, the chosen one selected (a `PopupList`
//! in an overlay). Choosing calls `on_change` with the option's index.
//!
//! `text_hover()` (D-436): a flat one brightens its text when hovered or
//! open, without the tint behind it (IntelliJ's Git log filters).
//! `on_open(f)`: a click (or the keys) calls `f` to open the owner's own
//! menu instead of the list; the button stays lit while that overlay
//! shows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::keyboard::{Key, NamedKey};

use super::basic::ui_style;
use super::popup::{POPUP_ROW, Popup, PopupItem, PopupList};
use super::scroll::{ScrollView, scroll_view};
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, actions,
};
use crate::theme;

const H: f32 = 28.0;
/// The rows its open list shows before it scrolls.
const VISIBLE: usize = 10;
/// `small()`'s height, as a small field's (D-557).
const SMALL_H: f32 = 24.0;
/// A flat one's height and its title's inset.
const FLAT_H: f32 = 22.0;
const FLAT_PAD: f32 = 5.0;

type OnChange = Rc<RefCell<Option<Box<dyn FnMut(&mut EventCx, usize)>>>>;
/// Opens the owner's menu for the button at a rect (window px); returns
/// its overlay.
pub type OnOpen = Box<dyn FnMut(&mut EventCx, Rect) -> Option<WidgetId>>;

pub struct PopUpButton {
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
    /// The options' titles.
    options: Vec<String>,
    /// The chosen option (shared with the open list's callback).
    selected: Rc<Cell<usize>>,
    on_change: OnChange,
    /// The open list's overlay.
    open: Option<WidgetId>,
    shaped: Option<(f32, String, ShapedLine)>,
    /// Its widest option's width, logical px, for the scale, font and
    /// size it was measured at: measuring shapes every option, and a list
    /// of fonts has hundreds (Settings ▸ Appearance's UI font), measured
    /// at every layout that reaches it.
    widest: Option<(f32, String, f32, f32)>,
    /// Flat: the title as shaped muted (idle) and bright (hovered or open),
    /// per scale (D-274).
    flat_shaped: Option<(f32, String, ShapedLine, ShapedLine)>,
    width: Dimension,
    /// Just its title, a tint behind it when hovered (JetBrains Air's
    /// pickers under a prompt, D-262).
    flat: bool,
    /// Flat: an icon before the title, and a ▾ after it (D-272).
    icon: Option<oxide_render::Icon>,
    chevron: bool,
    /// A heading (D-423): flat, its title bold at this size in the text
    /// colour, as a tool window's title (IntelliJ's Project ▾).
    heading: Option<f32>,
    /// Flat: lit by its text alone, no tint (D-436).
    text_hover: bool,
    /// Opens the owner's menu instead of the list (D-436).
    on_open: Option<OnOpen>,
    /// 24 px tall instead of 28, as a small field (a toolbar's, D-557).
    small: bool,
    /// Off (D-650): muted, its list doesn't open.
    disabled: bool,
    /// Flat: its height, asked each layout (a title bar's, by its
    /// density; D-1140); else `FLAT_H`.
    flat_height: Option<fn() -> f32>,
    /// Per option, the font its row in the list is drawn in (a font
    /// picker's; D-1143).
    fonts: Vec<Option<String>>,
}

impl PopUpButton {
    pub fn new(options: Vec<String>, selected: usize) -> Self {
        let options: Vec<String> = options.into_iter().map(crate::i18n::tr_owned).collect();
        Self {
            focus: Default::default(),
            options,
            selected: Rc::new(Cell::new(selected)),
            on_change: Rc::default(),
            open: None,
            shaped: None,
            widest: None,
            flat_shaped: None,
            width: Dimension::auto(),
            flat: false,
            icon: None,
            chevron: false,
            heading: None,
            text_hover: false,
            on_open: None,
            small: false,
            disabled: false,
            flat_height: None,
            fonts: Vec::new(),
        }
    }

    /// Each option's row in the list drawn in its own font (a font
    /// picker's, D-1143): per option, a family, or `None` for the UI's.
    pub fn fonts(mut self, fonts: Vec<Option<String>>) -> Self {
        self.fonts = fonts;
        self
    }

    /// As [`Self::fonts`], for the next time the list opens.
    pub fn set_fonts(&mut self, fonts: Vec<Option<String>>) {
        self.fonts = fonts;
    }

    /// Flat, lit by its text alone (D-436): hovered or open, its title and
    /// ▾ brighten, with no tint behind them (IntelliJ's Git log filters).
    pub fn text_hover(mut self) -> Self {
        self.flat = true;
        self.text_hover = true;
        self
    }

    /// A click, Space, Enter or ↓ calls `f` with the button's rect to open
    /// the owner's menu (e.g. a `ContextMenu` with submenus) instead of
    /// the options' list; `f` returns its overlay, which keeps the button
    /// lit while it shows.
    pub fn on_open(
        mut self,
        f: impl FnMut(&mut EventCx, Rect) -> Option<WidgetId> + 'static,
    ) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    /// A heading that's a choice (D-423), as IntelliJ's Project tool
    /// window's title: flat, the chosen title bold at `size` in the text
    /// colour (not muted), and a ▾. Its text starts at its frame's left
    /// edge, as a plain title's would (the tint reaches past it). With one
    /// option it's just a title: no ▾, no tint, nothing to open.
    pub fn heading(mut self, size: f32) -> Self {
        self.flat = true;
        self.chevron = true;
        self.heading = Some(size);
        self
    }

    /// A heading with nothing to choose from: just its title.
    fn inert(&self) -> bool {
        self.heading.is_some() && self.options.len() < 2
    }

    /// On or off (D-650: Push tags' mode while Push tags is off). Returns
    /// whether that changed.
    pub fn set_enabled(&mut self, on: bool) -> bool {
        if self.disabled == !on {
            return false;
        }
        self.disabled = !on;
        self.shaped = None;
        true
    }

    /// Its titles' style: the UI font, or a heading's bold.
    fn text_style(&self) -> oxide_render::TextStyle {
        match self.heading {
            Some(size) => oxide_render::TextStyle {
                weight: 600.0,
                ..ui_style(size)
            },
            None => ui_style(theme::UI_FONT_SIZE),
        }
    }

    /// Flat: as tall as `height` says (asked at each layout), to stand in
    /// a row of other widgets (the title bar's, D-1140).
    pub fn flat_height(mut self, height: fn() -> f32) -> Self {
        self.flat_height = Some(height);
        self
    }

    /// A flat one's height.
    fn flat_h(&self) -> f32 {
        self.flat_height.map_or(FLAT_H, |h| h())
    }

    /// Flat: a ▾ after the title.
    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// Flat: an icon before the title (through `tree.get_mut`).
    pub fn set_icon(&mut self, icon: Option<oxide_render::Icon>) {
        self.icon = icon;
    }

    /// The extra width a flat one's icon and ▾ take.
    fn flat_extra(&self) -> f32 {
        let icon = if self.icon.is_some() { 16.0 + 5.0 } else { 0.0 };
        let chevron = if self.chevron && !self.inert() {
            12.0 + 4.0
        } else {
            0.0
        };
        icon + chevron
    }

    /// Drawn as its title only (no box or chevron), tinted when hovered.
    pub fn flat(mut self) -> Self {
        self.flat = true;
        self
    }

    /// 24 px tall instead of 28, beside small fields and compact buttons
    /// (a toolbar's; D-557).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Its box's height.
    fn box_h(&self) -> f32 {
        if self.small { SMALL_H } else { H }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Dimension::length(w);
        self
    }

    pub fn on_change(self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Box::new(f));
        self
    }

    pub fn selected(&self) -> usize {
        self.selected.get()
    }

    /// Its options' titles.
    pub fn options(&self) -> &[String] {
        &self.options
    }

    /// The chosen option's title (what it shows).
    pub fn selected_title(&self) -> &str {
        self.title()
    }

    /// Through `tree.get_mut` (repaints it).
    pub fn set_selected(&mut self, i: usize) {
        self.selected
            .set(i.min(self.options.len().saturating_sub(1)));
    }

    /// Through `tree.get_mut` (re-measures it).
    pub fn set_options(&mut self, options: Vec<String>) {
        self.options = options.into_iter().map(crate::i18n::tr_owned).collect();
        self.widest = None;
        self.set_selected(self.selected.get());
    }

    fn title(&self) -> &str {
        self.options
            .get(self.selected.get())
            .map_or("", String::as_str)
    }

    fn open_list(&mut self, cx: &mut EventCx) {
        if self.open.is_some_and(|o| cx.is_overlay(o))
            || self.options.is_empty()
            || self.inert()
            || self.disabled
        {
            return;
        }
        let b = cx.bounds();
        if let Some(f) = &mut self.on_open {
            self.open = f(cx, b);
            cx.set_needs_display();
            return;
        }
        let overlay = cx.show_overlay(
            Popup::default(),
            b,
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        // Scaling and fading in and out, as menus do (D-1139).
        cx.animate_overlay(overlay);
        let items = self
            .options
            .iter()
            .enumerate()
            .map(|(i, t)| PopupItem {
                label: t.clone(),
                font: self.fonts.get(i).cloned().flatten(),
                ..Default::default()
            })
            .collect();
        let (selected, on_change, me) = (self.selected.clone(), self.on_change.clone(), cx.id());
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .hover_selects()
            .on_accept(move |cx, i| {
                let changed = selected.get() != i;
                selected.set(i);
                if let Some(r) = cx.widget_frame(me) {
                    cx.invalidate(r);
                }
                if changed && let Some(f) = on_change.borrow_mut().as_mut() {
                    f(cx, i);
                }
            });
        list.set_selected(self.selected.get());
        list.overlay = Some(overlay);
        // In the kit's scroll view (D-1140): every row laid out, scrolled
        // by the pixel with the overlay scrollbar, as other lists in
        // popups; `VISIBLE` rows show, the chosen one in view.
        let rows = self.options.len();
        let h = rows.clamp(1, VISIBLE) as f32 * POPUP_ROW;
        let (scroll, doc) = scroll_view(cx.tree, overlay, Style::default());
        if let Some(v) = cx.tree.get_mut::<ScrollView>(scroll) {
            v.style.flex_grow = 0.0;
            v.style.flex_shrink = 0.0;
            v.style.size.height = Dimension::length(h);
            let i = self.selected.get().min(rows.saturating_sub(1));
            v.set_offset_y(((i + 1) as f32 * POPUP_ROW - h).max(0.0));
        }
        cx.add_child(doc, list.max_rows(usize::MAX / 2));
        self.open = Some(overlay);
        // Lit while open (opened by keys, it wasn't hovered).
        cx.set_needs_display();
    }
}

/// A flat one's tint when hovered or open, and its text's colours (Air's
/// prompt pickers, D-274): muted at rest, bright when hovered or open.
const FLAT_TINT: crate::theme::Token = theme::POPUP_BUTTON_TINT;
const FLAT_MUTED: crate::theme::Token = theme::POPUP_BUTTON_TEXT;
const FLAT_BRIGHT: crate::theme::Token = theme::POPUP_BUTTON_TEXT_BRIGHT;

impl PopUpButton {
    /// Flat (Air's pickers under a prompt): its icon, title and ▾, muted
    /// at rest; hovered, or while its list is open, on a rounded tint and
    /// bright.
    fn draw_flat(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let lit = (cx.is_hovered() || self.open.is_some()) && !self.inert();
        if lit && !self.text_hover {
            cx.scene.quad(Quad::fill(b, FLAT_TINT.get()).rounded(6.0));
        }
        let title = self.title().to_string();
        if self
            .flat_shaped
            .as_ref()
            .is_none_or(|(sc, t, ..)| *sc != s || *t != title)
        {
            let style = self.text_style();
            // A heading is in the text colour, lit or not.
            let rest = if self.heading.is_some() {
                theme::UI_TEXT.get()
            } else {
                FLAT_MUTED.get()
            };
            let muted = cx.text.shape_line(&title, &[], rest, &style, s);
            let bright = cx
                .text
                .shape_line(&title, &[], FLAT_BRIGHT.get(), &style, s);
            self.flat_shaped = Some((s, title, muted, bright));
        }
        let (_, _, muted, bright) = self.flat_shaped.as_ref().unwrap();
        let line = if lit { bright } else { muted };
        let alpha = if lit || self.heading.is_some() {
            1.0
        } else {
            0.75
        };
        let mut x = b.x + FLAT_PAD;
        if let Some(icon) = &self.icon {
            cx.text
                .paint_icon(cx.scene, icon, (x, b.y + (b.h - 16.0) / 2.0), 16.0, alpha);
            x += 16.0 + 5.0;
        }
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, line, (x, y));
        if self.chevron && !self.inert() {
            let cx0 = x + line.width / s + 4.0;
            cx.text.paint_icon(
                cx.scene,
                crate::icons::chevron_down(),
                (cx0, b.y + (b.h - 12.0) / 2.0),
                12.0,
                alpha * 0.9,
            );
        }
    }
}

impl Widget for PopUpButton {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
        self.flat_shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: self.width,
                height: Dimension::length(if self.flat {
                    self.flat_h()
                } else {
                    self.box_h()
                }),
            },
            flex_shrink: if self.flat { 0.0 } else { 1.0 },
            // A heading's text where a plain title's would be.
            margin: taffy::Rect {
                left: taffy::LengthPercentageAuto::length(if self.heading.is_some() {
                    -FLAT_PAD
                } else {
                    0.0
                }),
                right: taffy::LengthPercentageAuto::length(0.0),
                top: taffy::LengthPercentageAuto::length(0.0),
                bottom: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let style = ui_style(theme::UI_FONT_SIZE);
        let widest = match &self.widest {
            Some((scale, family, size, w))
                if *scale == cx.scale && *family == style.family && *size == style.size =>
            {
                *w
            }
            _ => {
                let w = self
                    .options
                    .iter()
                    .map(|o| {
                        cx.text
                            .shape_line(o, &[], theme::TEXT.get(), &style, cx.scale)
                            .width
                            / cx.scale
                    })
                    .fold(0.0, f32::max);
                self.widest = Some((cx.scale, style.family.to_string(), style.size, w));
                w
            }
        };
        if self.flat {
            let w = cx
                .text
                .shape_line(
                    self.title(),
                    &[],
                    theme::TEXT.get(),
                    &self.text_style(),
                    cx.scale,
                )
                .width
                / cx.scale;
            return (w + 2.0 * FLAT_PAD + self.flat_extra(), self.flat_h());
        }
        (widest + 8.0 + 8.0 + 16.0 + 6.0, self.box_h())
    }

    /// A flat one isn't (as AppKit's borderless buttons and the prompt's
    /// other buttons): no focus ring around it under its list, or after
    /// choosing (D-274). Accessibility still presses it.
    fn accepts_focus(&self) -> bool {
        !self.flat
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.flat {
            self.draw_flat(cx);
            return;
        }
        let bg = if cx.is_hovered() {
            theme::POPUP_BUTTON_HOVER.get()
        } else {
            theme::POPUP_BUTTON.get()
        };
        cx.scene.quad(Quad::fill(b, bg).rounded(4.0));
        self.focus.draw(cx, b, 4.0, theme::CONTROL_BORDER.get());
        let title = self.title().to_string();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(sc, t, _)| *sc != s || *t != title)
        {
            let color = if self.disabled {
                theme::TEXT_MUTED.get()
            } else {
                theme::UI_TEXT.get()
            };
            let l = cx
                .text
                .shape_line(&title, &[], color, &ui_style(theme::UI_FONT_SIZE), s);
            self.shaped = Some((s, title, l));
        }
        let line = &self.shaped.as_ref().unwrap().2;
        cx.scene
            .push_clip(Rect::new(b.x, b.y, (b.w - 28.0).max(0.0), b.h));
        cx.text.paint_line(
            cx.scene,
            line,
            (b.x + 8.0, b.y + (b.h - line.height / s) / 2.0),
        );
        cx.scene.pop_clip();
        cx.text.paint_icon(
            cx.scene,
            crate::icons::chevron_down(),
            (b.x + b.w - 8.0 - 16.0, b.y + (b.h - 16.0) / 2.0),
            16.0,
            0.8,
        );
    }

    fn overlay_closed(&mut self, overlay: WidgetId) {
        if self.open == Some(overlay) {
            self.open = None;
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                if !self.flat {
                    let me = cx.id();
                    cx.focus(me);
                }
                self.open_list(cx);
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                false
            }
            Event::KeyDown(k) if matches!(k.logical_key, Key::Named(NamedKey::Space)) => {
                self.open_list(cx);
                true
            }
            Event::FocusGained | Event::FocusLost => {
                let b = cx.bounds();
                cx.set_needs_display_in(Rect::new(b.x - 3.0, b.y - 3.0, b.w + 6.0, b.h + 6.0));
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::INSERT_NEWLINE || *action == actions::MOVE_DOWN {
            self.open_list(cx);
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE || *action == actions::MOVE_DOWN
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        if self.inert() {
            cx.node.set_role(accesskit::Role::Heading);
            cx.node.set_label(self.title());
            return;
        }
        cx.node.set_role(accesskit::Role::ComboBox);
        cx.node.set_value(self.title());
        if self.disabled {
            cx.node.set_disabled();
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;
    use winit::event::MouseButton;

    /// Its widest option is measured once (a list of fonts has hundreds,
    /// shaped at every layout that reached it), and again when its
    /// options or scale change.
    #[test]
    fn its_widest_option_is_measured_once() {
        let mut text = oxide_render::TextSystem::new();
        let mut b = PopUpButton::new(vec!["A".into(), "Bb".into()], 0);
        let mut cx = MeasureCx {
            text: &mut text,
            scale: 2.0,
        };
        let narrow = b.measure(&mut cx, None);
        assert!(b.widest.is_some());
        assert_eq!(b.measure(&mut cx, None), narrow);
        b.set_options(vec!["A".into(), "A much longer option".into()]);
        assert!(b.widest.is_none());
        let wide = b.measure(&mut cx, None);
        assert!(wide.0 > narrow.0, "{wide:?} vs {narrow:?}");
        cx.scale = 1.0;
        assert_eq!(b.measure(&mut cx, None).0, wide.0, "the same in logical px");
        assert_eq!(b.widest.as_ref().map(|w| w.0), Some(1.0));
    }

    /// A flat one stays lit while its list is open, and is told when the
    /// list closes (D-274): its tree hands an overlay's close back to the
    /// widget that opened it, and repaints it.
    #[test]
    fn it_knows_when_its_list_closes() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let b = tree.add_child(
            root,
            PopUpButton::new(vec!["Opus".into(), "Sonnet".into()], 0)
                .flat()
                .chevron(),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(b);
        let at = (f.x + 4.0, f.y + f.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        let open = tree.get_mut_quiet::<PopUpButton>(b).unwrap().open;
        let list = open.expect("its list is open");
        assert!(tree.is_overlay(list));
        tree.paint(&mut scene, &mut text);
        tree.close_overlay(list);
        assert_eq!(tree.get_mut_quiet::<PopUpButton>(b).unwrap().open, None);
        assert!(tree.has_damage(), "repainted unlit");
    }

    /// The list in an open one's overlay: in its scroll view's document
    /// (D-1140).
    fn list_of(tree: &WidgetTree, overlay: WidgetId) -> WidgetId {
        let scroll = tree.children(overlay)[0];
        tree.children(tree.children(scroll)[0])[0]
    }

    /// Its list is in the kit's scroll view (D-1140): ten rows show, the
    /// chosen one in view, a trackpad scrolls it by the pixel, and the
    /// keys bring the row they move to into view.
    #[test]
    fn its_list_scrolls_in_a_scroll_view() {
        use crate::kit::actions;
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let options = (0..30).map(|i| format!("Option {i}")).collect();
        let b = tree.add_child(root, PopUpButton::new(options, 25));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 900.0), 1.0, &mut text);
        let f = tree.frame(b);
        let at = (f.x + 4.0, f.y + f.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        tree.layout((400.0, 900.0), 1.0, &mut text);
        let list = tree.get_mut_quiet::<PopUpButton>(b).unwrap().open.unwrap();
        let scroll = tree.children(list)[0];
        let offset =
            |tree: &mut WidgetTree| tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1;
        assert_eq!(tree.frame(scroll).h, 10.0 * POPUP_ROW, "ten rows show");
        assert_eq!(
            offset(&mut tree),
            26.0 * POPUP_ROW - 10.0 * POPUP_ROW,
            "the chosen row, the last shown"
        );
        let sf = tree.frame(scroll);
        let mid = (sf.x + sf.w / 2.0, sf.y + sf.h / 2.0);
        let before = offset(&mut tree);
        tree.scroll(mid, 0.0, 7.0, true);
        tree.layout((400.0, 900.0), 1.0, &mut text);
        assert!(
            (offset(&mut tree) - before).abs() == 7.0,
            "by the pixel: {} from {before}",
            offset(&mut tree)
        );
        // ↑ from the top row shown wraps to the last; ↓ from there to the
        // first, out of view: the scroll view follows.
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::MOVE_DOWN);
        crate::kit::view::flush(&mut tree);
        tree.layout((400.0, 900.0), 1.0, &mut text);
        assert_eq!(offset(&mut tree), 0.0, "the first row, wrapped to, in view");
    }

    /// A click on it while its list is open closes the list, and it stays
    /// closed (D-1132): the click isn't an outside click that closes it
    /// and then a press that opens it again. The next click opens it.
    #[test]
    fn a_click_on_it_closes_its_open_list() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let b = tree.add_child(
            root,
            PopUpButton::new(vec!["Opus".into(), "Sonnet".into()], 0),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let f = tree.frame(b);
        let at = (f.x + 4.0, f.y + f.h / 2.0);
        let open = |tree: &mut WidgetTree| tree.get_mut_quiet::<PopUpButton>(b).unwrap().open;
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let list = open(&mut tree).expect("the first click opens it");
        assert!(
            tree.mouse_down(at, MouseButton::Left, 1),
            "the click is taken"
        );
        tree.mouse_up(at, MouseButton::Left);
        assert!(!tree.is_overlay(list));
        assert_eq!(open(&mut tree), None, "the second click closes it");
        assert!(tree.overlays().is_empty(), "and opens nothing");
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        assert!(open(&mut tree).is_some(), "the third opens it again");
    }

    /// In its open list, the row under the mouse is highlighted (it
    /// becomes the selection, as a menu's), and a click there chooses it.
    #[test]
    fn its_options_highlight_under_the_mouse() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let chosen = Rc::new(Cell::new(None));
        let c = chosen.clone();
        let b = tree.add_child(
            root,
            PopUpButton::new(vec!["Debug".into(), "Release".into(), "Profile".into()], 0)
                .on_change(move |_, i| c.set(Some(i))),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(b);
        let at = (f.x + 4.0, f.y + f.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        let overlay = tree.get_mut_quiet::<PopUpButton>(b).unwrap().open.unwrap();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let list = list_of(&tree, overlay);
        let lf = tree.frame(list);
        let row = |i: usize| {
            (
                lf.x + 20.0,
                lf.y + (i as f32 + 0.5) * super::super::POPUP_ROW,
            )
        };
        let selected =
            |tree: &mut WidgetTree| tree.get_mut_quiet::<PopupList>(list).unwrap().selected;
        assert_eq!(selected(&mut tree), 0, "the chosen option, to start");
        tree.paint(&mut scene, &mut text);
        tree.mouse_moved(row(2));
        assert_eq!(selected(&mut tree), 2, "the hovered row is highlighted");
        assert!(tree.has_damage(), "and repainted");
        tree.mouse_moved(row(1));
        assert_eq!(selected(&mut tree), 1);
        tree.mouse_down(row(1), MouseButton::Left, 1);
        assert_eq!(chosen.get(), Some(1), "a click chooses it");
    }

    /// One in a popover (a colour picker's format menu): choosing in its
    /// list leaves the popover open (D-572).
    #[test]
    fn choosing_in_a_popover_keeps_the_popover() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let popover = tree.show_overlay(
            Panel::new(Style::default()),
            oxide_render::Rect::new(10.0, 10.0, 20.0, 20.0),
            crate::kit::OverlayOptions {
                dismiss_on_outside_click: true,
                ..Default::default()
            },
        );
        let chosen = Rc::new(Cell::new(None));
        let c = chosen.clone();
        let b = tree.add_child(
            popover,
            PopUpButton::new(vec!["RGB".into(), "HSL".into()], 0)
                .on_change(move |_, i| c.set(Some(i))),
        );
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let f = tree.frame(b);
        let at = (f.x + 4.0, f.y + f.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        let overlay = tree.get_mut_quiet::<PopUpButton>(b).unwrap().open.unwrap();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        tree.paint(&mut scene, &mut text);
        let lf = tree.frame(list_of(&tree, overlay));
        let row1 = (lf.x + 20.0, lf.y + 1.5 * super::super::POPUP_ROW);
        tree.mouse_down(row1, MouseButton::Left, 1);
        tree.mouse_up(row1, MouseButton::Left);
        assert_eq!(chosen.get(), Some(1));
        assert!(tree.is_overlay(popover), "the popover stays open");
    }
}
