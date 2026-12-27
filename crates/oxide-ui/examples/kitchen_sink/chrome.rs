//! The style guide's own chrome: layout helpers, and the playground's
//! dotted stage. Its wrapping prose and sidebar items are the library's
//! (`Prose`, `NavItem`; D-431). They draw with theme tokens like any other
//! widget, so a theme switch reaches them.

use oxide_render::{Color, Quad, Rect as Area};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Label, Panel, ui_style};
pub use oxide_ui::kit::widgets::{NavItem, Prose};
use oxide_ui::kit::{AccessCx, DrawCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

// ── Layout helpers ─────────────────────────────────────────────────────

pub fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

pub fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Rect<LengthPercentage> {
    Rect {
        left: px(left),
        right: px(right),
        top: px(top),
        bottom: px(bottom),
    }
}

pub fn gap(v: f32) -> Size<LengthPercentage> {
    Size {
        width: px(v),
        height: px(v),
    }
}

/// No least size: lets a flex child shrink below its content.
pub fn shrinkable() -> Size<LengthPercentageAuto> {
    Size {
        width: LengthPercentageAuto::length(0.0),
        height: LengthPercentageAuto::length(0.0),
    }
}

pub fn column(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: gap(g),
        ..Default::default()
    }
}

/// A wrapping row, its items centred across it.
pub fn row(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::CENTER,
        gap: gap(g),
        ..Default::default()
    }
}

pub fn sized(w: f32, h: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        ..Default::default()
    }
}

/// A wrapping row of cards, each as tall as the tallest in its line.
pub fn grid(g: f32) -> Style {
    Style {
        align_items: AlignItems::STRETCH,
        ..row(g)
    }
}

/// A fixed width, as tall as its content.
pub fn wide(w: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// A 1 px rule across its parent (a panel, so it follows the theme).
pub fn rule(tree: &mut WidgetTree, parent: WidgetId) {
    tree.add_child(
        parent,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        })
        .background(theme::SEPARATOR),
    );
}

/// A card: the guide's container for an example or a note.
pub fn card(style: Style) -> Panel {
    Panel::new(style)
        .background(theme::CARD)
        .border(1.0, theme::BORDER_STRONG)
        .rounded(10.0)
}

/// A section of a page: a heading, an optional line under it, and a body
/// (a column) for what follows.
pub fn heading(
    tree: &mut WidgetTree,
    parent: WidgetId,
    title: &str,
    note: Option<&str>,
) -> WidgetId {
    let s = tree.add_child(parent, Panel::new(column(14.0)));
    let head = tree.add_child(s, Panel::new(column(4.0)));
    tree.add_child(head, Label::new(title).size(17.0).bold());
    if let Some(note) = note {
        tree.add_child(
            head,
            Prose::new(note).size(13.0).color(theme::UI_TEXT_SECONDARY),
        );
    }
    s
}

/// A small caps-like caption: a group's name over its items.
pub fn eyebrow(text: &str) -> Label {
    Label::new(text.to_uppercase())
        .size(10.5)
        .bold()
        .color(theme::UI_TEXT_MUTED)
}

/// A chip: short text on a raised fill (a type's path, a decision).
pub fn chip(tree: &mut WidgetTree, parent: WidgetId, text: &str, mono: bool) -> WidgetId {
    let mut s = row(0.0);
    s.flex_shrink = 0.0;
    s.padding = pad(3.0, 8.0, 3.0, 8.0);
    let c = tree.add_child(parent, Panel::new(s).background(theme::FILL).rounded(5.0));
    let mut label = Label::new(text).size(11.5).color(theme::UI_TEXT_LABEL);
    if mono {
        let mut st = ui_style(11.5);
        st.family = theme::MONO_FONT.into();
        label = label.text_style(st);
    }
    tree.add_child(c, label);
    c
}

/// Select a sidebar item (or not).
pub fn select_nav(tree: &mut WidgetTree, id: WidgetId, on: bool) {
    if let Some(n) = tree.get_mut::<NavItem>(id) {
        n.set_selected(on);
    }
}

// ── The playground's stage ─────────────────────────────────────────────

const DOT_STEP: f32 = 16.0;

/// Where a playground's preview sits: a recessed, rounded surface with a
/// faint dot grid, its content centred.
pub struct Stage {
    min_height: f32,
}

impl Stage {
    pub fn new(min_height: f32) -> Self {
        Self { min_height }
    }
}

impl Widget for Stage {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            flex_grow: 1.0,
            gap: gap(12.0),
            padding: pad(32.0, 32.0, 32.0, 32.0),
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(self.min_height),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(b, theme::CODE_BLOCK.get())
                .rounded(8.0)
                .border(1.0, theme::SEPARATOR.get()),
        );
        // The dots: whole device pixels, kept clear of the corners.
        let s = cx.scale;
        // Faint: texture, not a pattern to read.
        let dot = theme::LINE.with_alpha(0.45);
        let size = (1.5 * s).round().max(1.0) / s;
        let mut y = b.y + DOT_STEP;
        while y < b.y + b.h - 8.0 {
            let strip = Area::new(b.x, y, b.w, size);
            if cx.scene.shows(strip) {
                let mut x = b.x + DOT_STEP;
                while x < b.x + b.w - 8.0 {
                    let at = Area::new((x * s).round() / s, (y * s).round() / s, size, size);
                    cx.scene.quad(Quad::fill(at, dot).rounded(size / 2.0));
                    x += DOT_STEP;
                }
            }
            y += DOT_STEP;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Preview");
    }

    oxide_ui::impl_as_any!();
}

// ── Scenery ────────────────────────────────────────────────────────────

/// What a glass control is shown over.
#[derive(Clone, Copy, PartialEq)]
pub enum Scene {
    /// Soft patches of colour.
    Picture,
    /// A plain surface, the picture ending just above the controls.
    Beside,
    /// Fine grey stripes, brighter at one end: only light, no colour.
    Stripes,
    /// A plain surface.
    Plain,
}

/// A stand-in for content with controls over it, in the theme's colours.
pub struct Scenery {
    scene: Scene,
    height: f32,
}

impl Scenery {
    pub fn new(scene: Scene, height: f32) -> Self {
        Self { scene, height }
    }

    /// The picture, within `r`.
    fn picture(cx: &mut DrawCx, r: Area) {
        cx.scene.push_clip(r);
        cx.scene.quad(Quad::fill(r, theme::WELL.get()));
        // Where across and down, how wide (of the width), and the colour.
        for (x, y, w, color) in [
            (0.02, 0.2, 0.34, theme::ACCENT),
            (0.30, 0.9, 0.30, theme::POSITIVE),
            (0.52, 0.1, 0.30, theme::WARNING),
            (0.76, 0.8, 0.30, theme::ERROR),
            (0.98, 0.1, 0.26, theme::ACCENT),
        ] {
            let d = r.w * w;
            let at = Area::new(r.x + r.w * x - d / 2.0, r.y + r.h * y - d / 2.0, d, d);
            cx.scene
                .quad(Quad::fill(at, color.get()).rounded(d / 2.0).blur(d * 0.45));
        }
        cx.scene.pop_clip();
    }
}

impl Widget for Scenery {
    fn style(&self) -> Style {
        Style {
            justify_content: JustifyContent::CENTER,
            flex_shrink: 0.0,
            padding: pad(16.0, 24.0, 16.0, 24.0),
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.height),
            },
            ..row(14.0)
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, theme::BG.get()));
        match self.scene {
            Scene::Picture => Self::picture(cx, b),
            Scene::Beside => {
                // Ends 6 px above a 28 px control in the middle.
                let h = ((b.h - 28.0) / 2.0 - 6.0).max(0.0);
                Self::picture(cx, Area::new(b.x, b.y, b.w, h));
            }
            Scene::Stripes => {
                let line = theme::UI_TEXT.get();
                let n = (b.w / 5.0) as usize;
                for i in 0..n {
                    let u = i as f32 / n as f32;
                    let a = 0.5 * (1.0 - u).powi(2) + 0.04;
                    let at = Area::new(b.x + i as f32 * 5.0, b.y, 2.0, b.h);
                    cx.scene.quad(Quad::fill(at, line.with_alpha(a)));
                }
            }
            Scene::Plain => {}
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Content");
    }

    oxide_ui::impl_as_any!();
}

/// A colour as `#rrggbb`, with its opacity when it has one.
pub fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c.a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    } else {
        format!(
            "#{:02x}{:02x}{:02x} · {}%",
            b(c.r),
            b(c.g),
            b(c.b),
            (c.a * 100.0).round()
        )
    }
}
