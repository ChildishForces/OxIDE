//! `ScrollView` (`NSScrollView`): shows a larger child (the document) through
//! a scrollable viewport.
//!
//! Scrolling changes the content offset, moves the document's frames
//! without re-running layout (`content_scrolled`), moves the drawn pixels
//! (`scroll_rect`) and repaints only the exposed strip plus the scrollbar
//! column (D-056). Focusing a widget scrolled out of view reveals it
//! (`scroll_to_reveal`). Its scrollbars (`Scrollbars`, D-187) show for
//! each axis that overflows: the document may be wider than the view (it's
//! at least as wide), and taller.

use oxide_render::Rect;
use taffy::{Dimension, LengthPercentageAuto, Overflow, Style};

use super::scrollbars::{BAR, Geometry, Scrollbars};
use crate::anim::Momentum;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};

pub struct ScrollView {
    offset: (f32, f32),
    /// Document size, from the child's frame.
    content: (f32, f32),
    momentum: Momentum,
    /// What pixel snapping dropped from the wheel's last steps (D-140).
    wheel_rest: crate::anim::SubpixelRest,
    bounds: Rect,
    scale: f32,
    pub style: Style,
    /// Its scrollbars (both shown by default where there's overflow).
    pub bars: Scrollbars,
    /// Keep to the end as the content grows while it's there (D-260: a
    /// chat); scrolled up, it stays put.
    follows_end: bool,
    at_end: bool,
    /// Keep this far from the end through the next layout (D-265: older
    /// history put above what's shown, which stays where it was).
    keep_from_end: Option<f32>,
    /// A `theme::SHELL` hairline along its top while it's scrolled down
    /// (D-433): what's above it (a header, a toolbar) set off from the
    /// content scrolled under it.
    top_hairline: bool,
    /// Its colour: the shell's (a tool window's), or another where that
    /// doesn't show (a popup's border, D-450).
    hairline_color: crate::theme::Paint,
    /// Content fading out into this colour over its bottom this many px
    /// (a chat's log under the controls laid over its foot). The band
    /// isn't blitted (the fade would ride along) but repainted with each
    /// scroll. The colour reaches at most the given opacity at the foot.
    bottom_fade: Option<(f32, crate::theme::Paint, f32)>,
    /// A band this tall along its top that isn't blitted but repainted
    /// with each scroll (D-1150): something laid over it (a sticky
    /// header) stays put while the content scrolls under it.
    pinned_top: f32,
}

impl Default for ScrollView {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollView {
    pub fn new() -> Self {
        Self {
            offset: (0.0, 0.0),
            content: (0.0, 0.0),
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: Default::default(),
            bounds: Rect::default(),
            scale: 1.0,
            bars: Scrollbars::default(),
            follows_end: false,
            at_end: true,
            keep_from_end: None,
            top_hairline: false,
            hairline_color: crate::theme::SHELL.into(),
            bottom_fade: None,
            pinned_top: 0.0,
            style: Style {
                // Column: the document's height is the main axis, where it
                // keeps its natural size (a row would stretch it to fit).
                flex_direction: taffy::FlexDirection::Column,
                // The document keeps its own width (at least the view's),
                // so it can be wider and scroll sideways.
                align_items: taffy::AlignItems::FLEX_START,
                flex_grow: 1.0,
                min_size: taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                size: taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                overflow: taffy::Point {
                    x: Overflow::Scroll,
                    y: Overflow::Scroll,
                },
                scrollbar_width: 0.0,
                ..Default::default()
            },
        }
    }

    pub fn offset(&self) -> (f32, f32) {
        self.offset
    }

    fn max_offset(&self) -> (f32, f32) {
        (
            (self.content.0 - self.bounds.w).max(0.0),
            (self.content.1 - self.bounds.h).max(0.0),
        )
    }

    /// Keep to the end as the content grows while it's scrolled there
    /// (D-260: a chat's transcript).
    pub fn follows_end(mut self) -> Self {
        self.follows_end = true;
        self
    }

    /// Whether it's scrolled to its end (or has nothing to scroll).
    pub fn is_at_end(&self) -> bool {
        self.at_end || self.max_offset().1 <= 0.0
    }

    /// Go to the end and keep to it again (Jump to Latest; through
    /// `tree.get_mut`, then lay out).
    pub fn jump_to_end(&mut self) {
        self.at_end = true;
        self.keep_from_end = None;
    }

    /// Keep what's shown where it is while content is added above it: the
    /// next layout keeps the same distance from the end (through
    /// `tree.get_mut`).
    pub fn keep_position_from_end(&mut self) {
        if !self.at_end {
            self.keep_from_end = Some(self.content.1 - self.offset.1);
        }
    }

    /// Scroll to `y` at the next layout (through `tree.get_mut`; clamped
    /// then). Nothing is blitted: invalidate what it shows (a new page, a
    /// jump to a section; D-431).
    pub fn set_offset_y(&mut self, y: f32) {
        self.offset.1 = y.max(0.0);
        self.at_end = false;
        self.keep_from_end = None;
    }

    /// Scroll view `id` to `y` now (clamped, snapped to device pixels) as
    /// a scroll gesture would: what's drawn moves (`scroll_rect`) and only
    /// the exposed strip and the bars repaint. For code that scrolls one
    /// from outside, laid out already (a preview kept level with its
    /// editor, D-688).
    pub fn scroll_to_y(tree: &mut WidgetTree, id: WidgetId, y: f32) {
        tree.call(id, |w, cx| {
            if let Some(sv) = w.as_any_mut().downcast_mut::<ScrollView>() {
                sv.sync(cx);
                let x = sv.offset.0;
                sv.scroll_to(cx, x, y);
            }
        });
    }

    /// A hairline along its top while it's scrolled down (D-433), as a
    /// tool window's header has over its tree (D-227). Its device pixel's
    /// row isn't blitted (the line would ride along) but repainted with
    /// each scroll.
    pub fn set_top_hairline(&mut self, on: bool) {
        self.top_hairline = on;
    }

    /// Whether it has the top hairline (`set_top_hairline`).
    pub fn top_hairline(&self) -> bool {
        self.top_hairline
    }

    /// The top hairline's colour (the shell's by default): a popup's
    /// border in a popup, where the shell's barely shows (D-450).
    pub fn set_top_hairline_color(&mut self, color: impl Into<crate::theme::Paint>) {
        self.hairline_color = color.into();
    }

    /// Content fades out into `color` over the bottom `height` px (a
    /// chat's log under the controls over its foot). Leave the document
    /// that much padding at its end, so its last line clears the fade.
    /// At its foot the colour is at `opacity` (1: solid), so the content
    /// is still faintly there (D-536).
    pub fn fade_bottom(
        mut self,
        height: f32,
        color: impl Into<crate::theme::Paint>,
        opacity: f32,
    ) -> Self {
        self.bottom_fade = Some((height, color.into(), opacity.clamp(0.0, 1.0)));
        self
    }

    /// Keep the top `height` px out of blits (D-1150): what's laid over
    /// them (a sticky header, a sibling placed there) isn't carried along
    /// by a scroll; the band is repainted instead.
    pub fn pinned_top(mut self, height: f32) -> Self {
        self.pinned_top = height.max(0.0);
        self
    }

    /// The pinned band, whole device pixels tall.
    fn pinned_rect(&self) -> Option<Rect> {
        if self.pinned_top <= 0.0 {
            return None;
        }
        let b = self.bounds;
        let s = self.device_scale();
        let h = ((self.pinned_top * s).ceil() / s).min(b.h);
        Some(Rect::new(b.x, b.y, b.w, h))
    }

    /// The fade's band, from a device pixel's edge to the bottom.
    fn fade_rect(&self) -> Option<Rect> {
        let (h, ..) = self.bottom_fade?;
        let b = self.bounds;
        let s = self.device_scale();
        let top = ((b.y + b.h - h) * s).round() / s;
        Some(Rect::new(b.x, top, b.w, b.y + b.h - top))
    }

    /// The hairline's row: the top device pixel.
    fn hairline_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y, b.w, 1.0 / self.device_scale())
    }

    /// Without one or other scrollbar (`ScrollView::new().bars(x, y)`).
    pub fn bars(mut self, x: bool, y: bool) -> Self {
        self.bars.show = (x, y);
        self
    }

    fn geometry(&self) -> Geometry {
        Geometry {
            view: self.bounds,
            content: self.content,
            offset: self.offset,
        }
    }

    /// The part of the viewport content moves in: everything but the
    /// scrollbar column (always) and, while it shows, the horizontal bar's
    /// row; the bars aren't blitted with the content.
    fn content_rect(&self) -> Rect {
        let b = self.bounds;
        let bottom = if self.bars.h_track(&self.geometry()).is_some() {
            BAR
        } else {
            0.0
        };
        // The fade's band stays put too.
        let bottom = self.fade_rect().map_or(bottom, |f| bottom.max(f.h));
        // The hairline's row stays put (D-433).
        let top = if self.top_hairline {
            1.0 / self.device_scale()
        } else {
            0.0
        };
        // The pinned band too (D-1150).
        let top = self.pinned_rect().map_or(top, |p| top.max(p.h));
        Rect::new(
            b.x,
            b.y + top,
            (b.w - BAR).max(0.0),
            (b.h - bottom - top).max(0.0),
        )
    }

    /// The bars' column and row, to repaint when the offset moves.
    fn bar_rects(&self) -> [Rect; 2] {
        let b = self.bounds;
        [
            Rect::new(b.x + b.w - BAR, b.y, BAR, b.h),
            Rect::new(b.x, b.y + b.h - BAR, b.w, BAR),
        ]
    }

    /// Device pixels per UI unit, for snapping. Below 1 too (80% zoom on
    /// a 1× screen is 0.8): snapping to whole UI units there would move
    /// the offset by a part of a device pixel, which a blit can't, and
    /// what's drawn would drift from where it's hit (D-1052).
    fn device_scale(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    fn sync(&mut self, cx: &EventCx) {
        self.bounds = cx.bounds();
        self.scale = cx.scale();
    }

    /// Scroll to `offset` (clamped, snapped to device pixels).
    fn scroll_to(&mut self, cx: &mut EventCx, x: f32, y: f32) {
        let (mx, my) = self.max_offset();
        let s = self.device_scale();
        let snap = |v: f32, max: f32| (v.clamp(0.0, max) * s).round() / s;
        let new = (snap(x, mx), snap(y, my));
        let (dx, dy) = (new.0 - self.offset.0, new.1 - self.offset.1);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let content = self.content_rect();
        self.offset = new;
        self.at_end = new.1 >= my - 1.0;
        cx.content_scrolled(dx, dy);
        cx.scroll_rect(content, -dx, -dy);
        // Sideways: the horizontal bar shows for a while (D-192); its row
        // repaints below either way.
        if dx != 0.0 {
            self.bars.wake_h();
        }
        // Up or down: the vertical one (D-240).
        if dy != 0.0 {
            self.bars.wake_v();
        }
        // The bars' column, then what else stays put, each clear of the
        // column: damage that overlaps merges, and a full-width band
        // meeting the full-height column would make the whole viewport
        // one rect, repainting everything the blit just moved.
        let [column, row] = self.bar_rects();
        cx.set_needs_display_in(column);
        let beside = |r: Rect| Rect::new(r.x, r.y, (column.x - r.x).max(0.0), r.h);
        cx.set_needs_display_in(beside(row));
        if self.top_hairline && dy != 0.0 {
            cx.set_needs_display_in(beside(self.hairline_rect()));
        }
        if let Some(f) = self.fade_rect() {
            cx.set_needs_display_in(beside(f));
        }
        if let Some(p) = self.pinned_rect() {
            cx.set_needs_display_in(beside(p));
        }
        cx.accessibility_changed();
    }
}

impl Widget for ScrollView {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn content_offset(&self) -> (f32, f32) {
        self.offset
    }

    fn content_laid_out(&mut self, size: (f32, f32), content: (f32, f32)) {
        self.content = content;
        self.bounds.w = size.0;
        self.bounds.h = size.1;
        let (mx, my) = self.max_offset();
        let s = self.device_scale();
        let y = if let Some(d) = self.keep_from_end.take() {
            (content.1 - d).clamp(0.0, my)
        } else if self.follows_end && self.at_end {
            my
        } else {
            self.offset.1.min(my)
        };
        self.offset = (self.offset.0.min(mx), (y * s).round() / s);
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        self.bounds = cx.bounds();
        self.scale = cx.scale;
        // The document's size comes from layout: know it from the very
        // first frame, not just after the first event.
        if let Some(f) = cx.child_frames().first() {
            self.content = (f.w, f.h);
        }
    }

    fn draw_over(&mut self, cx: &mut DrawCx) {
        // Overlay scrollbars (D-187), for the axes that overflow.
        self.bounds = cx.bounds();
        self.scale = cx.scale;
        if self.top_hairline && self.offset.1 > 0.0 {
            cx.scene.quad(oxide_render::Quad::fill(
                self.hairline_rect(),
                self.hairline_color.get(),
            ));
        }
        // The fade: a row a device pixel tall at a time, eased over its
        // whole height to the colour at its foot (D-535); on a layer of its
        // own, over the content's text (a layer draws its quads under its
        // glyphs).
        if let (Some(f), Some((_, color, peak))) = (self.fade_rect(), self.bottom_fade)
            && cx.scene.shows(f)
        {
            cx.scene.push_layer();
            let c = color.get();
            let s = self.device_scale();
            let rows = (f.h * s).round().max(1.0) as usize;
            for k in 0..rows {
                let t = ((k as f32 + 1.0) / rows as f32).min(1.0);
                let a = t * t * (3.0 - 2.0 * t) * peak;
                let y = f.y + k as f32 / s;
                cx.scene.quad(oxide_render::Quad::fill(
                    Rect::new(f.x, y, f.w, 1.0 / s),
                    c.with_alpha(c.a * a),
                ));
            }
        }
        let g = self.geometry();
        self.bars.draw(cx.scene, &g);
        // Repaint its row when the horizontal bar hides (D-192), its
        // column when the vertical one does (D-240).
        if let Some(at) = self.bars.h_hides_at(&g) {
            cx.set_needs_display_in_at(self.bar_rects()[1], at);
        }
        if let Some(at) = self.bars.v_hides_at(&g) {
            cx.set_needs_display_in_at(self.bar_rects()[0], at);
        }
    }

    fn claims(&self, pos: (f32, f32)) -> bool {
        self.bars.hit(&self.geometry(), pos)
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.sync(cx);
        // The document's size comes from layout; read it on every event.
        if let Some(&child) = cx.children().first() {
            let f = cx.frame_of(child);
            self.content = (f.w, f.h);
        }
        match event {
            // The scrollbars: a thumb drags, the track pages.
            Event::MouseDown { pos, .. } if self.bars.hit(&self.geometry(), *pos) => {
                if let Some((x, y)) = self.bars.press(&self.geometry(), *pos) {
                    self.scroll_to(cx, x, y);
                }
                for r in self.bar_rects() {
                    cx.set_needs_display_in(r);
                }
                true
            }
            Event::MouseDragged { pos } if self.bars.dragging() => {
                if let Some((x, y)) = self.bars.drag(&self.geometry(), *pos) {
                    self.scroll_to(cx, x, y);
                }
                true
            }
            Event::MouseUp { .. } if self.bars.dragging() => {
                self.bars.release();
                for r in self.bar_rects() {
                    cx.set_needs_display_in(r);
                }
                true
            }
            // Near the right edge: the vertical bar shows (D-240); the
            // move goes on to whatever's under it.
            Event::MouseMoved { pos } => {
                let col = self.bar_rects()[0];
                if self.max_offset().1 > 0.0 && pos.0 >= col.x - BAR {
                    let shown = self.bars.v_track(&self.geometry()).is_some();
                    self.bars.wake_v();
                    if !shown {
                        cx.set_needs_display_in(col);
                    }
                }
                false
            }
            Event::Scroll { dx, dy, precise } => {
                let (mx, my) = self.max_offset();
                if mx == 0.0 && my == 0.0 {
                    return false; // nothing to scroll: let an ancestor try
                }
                if *precise {
                    let (x, y) = (self.offset.0 + dx, self.offset.1 + dy);
                    self.scroll_to(cx, x, y);
                } else {
                    self.momentum.wheel(*dy);
                    cx.request_animation();
                }
                true
            }
            _ => false,
        }
    }

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        self.sync(cx);
        let d = self
            .wheel_rest
            .take(self.momentum.step_at(dt, crate::anim::WHEEL_RATE));
        if d != 0.0 {
            let before = self.offset.1;
            let (x, y) = (self.offset.0, self.offset.1 + d);
            self.scroll_to(cx, x, y);
            self.wheel_rest.keep(d, self.offset.1 - before);
        }
        self.momentum.velocity != 0.0
    }

    fn scroll_to_reveal(&mut self, cx: &mut EventCx, rect: Rect) -> bool {
        self.sync(cx);
        if let Some(&child) = cx.children().first() {
            let f = cx.frame_of(child);
            self.content = (f.w, f.h);
        }
        let view = self.content_rect();
        let margin = 8.0;
        let (mut x, mut y) = self.offset;
        // A rect bigger than the view (a long list taking focus) already
        // showing stays put; one out of sight brings its start in (D-162).
        // Before, it scrolled to its end.
        let (vy, vh, ry, rh) = (view.y, view.h, rect.y, rect.h);
        if rh > vh {
            if ry + rh <= vy || ry >= vy + vh {
                y += ry - vy;
            }
        } else if ry < vy {
            y -= vy - ry + margin;
        } else if ry + rh > vy + vh {
            y += ry + rh - (vy + vh) + margin;
        }
        let (vx, vw, rx, rw) = (view.x, view.w, rect.x, rect.w);
        if rw > vw {
            if rx + rw <= vx || rx >= vx + vw {
                x += rx - vx;
            }
        } else if rx < vx {
            x -= vx - rx + margin;
        } else if rx + rw > vx + vw {
            x += rx + rw - (vx + vw) + margin;
        }
        let before = self.offset;
        self.scroll_to(cx, x, y);
        self.offset != before
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ScrollView);
        cx.node.set_scroll_y(self.offset.1 as f64);
        cx.node.set_scroll_y_max(self.max_offset().1 as f64);
    }

    crate::impl_as_any!();
}

/// The scrolled document: a column that keeps its natural height (it must
/// not shrink to the viewport, or there'd be nothing to scroll).
pub struct Document {
    pub style: Style,
}

impl Widget for Document {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn clips_to_bounds(&self) -> bool {
        // It's taller than the viewport; the ScrollView clips.
        false
    }

    crate::impl_as_any!();
}

/// Add a scroll view under `parent` with a document column inside it.
/// Add content to the returned document id. `document_style` is merged
/// over the defaults (column, full width, never shrinks).
pub fn scroll_view(
    tree: &mut WidgetTree,
    parent: WidgetId,
    document_style: Style,
) -> (WidgetId, WidgetId) {
    let scroll = tree.add_child(parent, ScrollView::new());
    let style = Style {
        flex_direction: taffy::FlexDirection::Column,
        flex_shrink: 0.0,
        // At least the view's width; wider when its content is (D-187).
        size: taffy::Size {
            width: Dimension::auto(),
            height: Dimension::auto(),
        },
        min_size: taffy::Size {
            width: LengthPercentageAuto::percent(1.0),
            height: LengthPercentageAuto::auto(),
        },
        ..document_style
    };
    let doc = tree.add_child(scroll, Document { style });
    (scroll, doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::widgets::{Panel, TextField};

    fn boxed(h: f32) -> Panel {
        Panel::new(Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(h),
            },
            ..Default::default()
        })
    }

    /// root (column) → scroll view → document with 30 rows of 40 px and a
    /// text field at the end. Window 400×300.
    fn fixture() -> (WidgetTree, WidgetId, Vec<WidgetId>, WidgetId) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let (scroll, doc) = scroll_view(&mut tree, root, Style::default());
        let rows: Vec<WidgetId> = (0..30).map(|_| tree.add_child(doc, boxed(40.0))).collect();
        let field = tree.add_child(doc, TextField::new("last"));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        (tree, scroll, rows, field)
    }

    /// A fading foot (D-468): its band is kept out of the blit and
    /// repainted with each scroll; a pass-through row laid over it lets a
    /// scroll through to the view, and a click to its button.
    #[test]
    fn a_fading_foot_never_rides_a_blit_and_controls_over_it_pass_scrolls() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let scroll = tree.add_child(
            root,
            ScrollView::new().fade_bottom(40.0, crate::theme::BG, 1.0),
        );
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        for _ in 0..30 {
            tree.add_child(doc, boxed(40.0));
        }
        let strip = tree.add_child(
            root,
            Panel::new(Style {
                position: taffy::Position::Absolute,
                inset: taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::auto(),
                    bottom: LengthPercentageAuto::length(4.0),
                },
                justify_content: taffy::JustifyContent::FLEX_END,
                ..Default::default()
            })
            .pass_through(),
        );
        let button = tree.add_child(
            strip,
            Panel::new(Style {
                size: taffy::Size {
                    width: Dimension::length(80.0),
                    height: Dimension::length(24.0),
                },
                ..Default::default()
            }),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        let v = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        let (content, fade) = (v.content_rect(), v.fade_rect().unwrap());
        assert_eq!(fade, Rect::new(0.0, 260.0, 400.0, 40.0));
        assert!(content.y + content.h <= fade.y, "the band isn't blitted");
        // Beside the button, a scroll goes through to the view.
        let b = tree.frame(button);
        assert_eq!(tree.hit_test((b.x + 10.0, b.y + 10.0)), Some(button));
        assert_ne!(tree.hit_test((20.0, b.y + 10.0)), Some(strip));
        assert!(tree.scroll((20.0, b.y + 10.0), 0.0, 30.0, true));
        let v = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert_eq!(v.offset().1, 30.0);
    }

    /// A pinned band (D-1150): kept out of the blit, and repainted with
    /// each scroll, so a header laid over it never rides along.
    #[test]
    fn a_pinned_band_never_rides_a_blit() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let scroll = tree.add_child(root, ScrollView::new().pinned_top(36.0));
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        for _ in 0..30 {
            tree.add_child(doc, boxed(40.0));
        }
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 2.0, &mut text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut text);
        tree.take_blits();
        assert!(tree.scroll((20.0, 100.0), 0.0, 30.0, true));
        let blits = tree.take_blits();
        assert_eq!(blits.len(), 1);
        assert_eq!(blits[0].rect.y, 36.0, "the band isn't blitted");
        let v = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert_eq!(v.pinned_rect(), Some(Rect::new(0.0, 0.0, 400.0, 36.0)));
    }

    /// The top hairline (D-433): its device pixel's row is kept out of the
    /// blit and drawn only while scrolled down.
    /// Scrolled from outside (D-688): a blit and the exposed strip, not a
    /// repaint of the whole view.
    #[test]
    fn scrolled_from_outside_with_a_blit() {
        let (mut tree, scroll, _, _) = fixture();
        tree.take_blits();
        ScrollView::scroll_to_y(&mut tree, scroll, 80.0);
        assert_eq!(
            tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1,
            80.0
        );
        let blits = tree.take_blits();
        assert_eq!(blits.len(), 1);
        assert_eq!(blits[0].dy, -80.0);
        // Clamped to the end.
        ScrollView::scroll_to_y(&mut tree, scroll, 1e6);
        let s = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert_eq!(s.offset().1, s.max_offset().1);
    }

    /// A scroll repaints what it exposes and the bars, never the whole
    /// view: the bars' row and a fading foot stop at the bars' column, so
    /// their damage doesn't merge with it into the viewport.
    #[test]
    fn a_scroll_repaints_only_strips() {
        let (mut tree, scroll, _, _) = fixture();
        if let Some(v) = tree.get_mut_quiet::<ScrollView>(scroll) {
            v.bottom_fade = Some((24.0, crate::theme::PANEL.into(), 1.0));
        }
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.invalidate_all();
        tree.paint(&mut scene, &mut text);
        ScrollView::scroll_to_y(&mut tree, scroll, 1.0);
        scene.clear(1.0);
        let rects = tree
            .paint(&mut scene, &mut text)
            .expect("a partial repaint");
        let view = tree.frame(scroll);
        let area: f32 = rects.iter().map(|r| r.w * r.h).sum();
        assert!(
            area < view.w * view.h / 4.0,
            "repainted {area} px² of {}: {rects:?}",
            view.w * view.h
        );
    }

    #[test]
    fn the_top_hairline_shows_once_scrolled_and_never_rides_a_blit() {
        let (mut tree, scroll, _, _) = fixture();
        let plain = tree
            .get_mut_quiet::<ScrollView>(scroll)
            .unwrap()
            .content_rect();
        tree.get_mut_quiet::<ScrollView>(scroll)
            .unwrap()
            .set_top_hairline(true);
        let s = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        let r = s.content_rect();
        assert_eq!((r.y, r.h), (plain.y + 1.0, plain.h - 1.0));
        let shell = crate::theme::SHELL.get();
        let has_line = |tree: &mut WidgetTree| {
            let mut text = oxide_render::TextSystem::new();
            let mut scene = oxide_render::Scene::new(1.0);
            tree.paint(&mut scene, &mut text);
            scene
                .quads()
                .any(|q| q.background == shell && q.bounds.h == 1.0)
        };
        assert!(!has_line(&mut tree), "not at the top");
        let f = tree.frame(scroll);
        tree.scroll((f.x + 20.0, f.y + 20.0), 0.0, 40.0, true);
        assert!(has_line(&mut tree), "scrolled down");
    }

    /// Following the end (D-260): rows added at the end keep the view at
    /// the end; scrolled up, it stays put; back at the end, it follows
    /// again.
    #[test]
    fn a_chat_follows_its_end_unless_scrolled_up() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let scroll = tree.add_child(root, ScrollView::new().follows_end());
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                ..Default::default()
            }),
        );
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        let mut grow = |tree: &mut WidgetTree, n: usize| {
            for _ in 0..n {
                tree.add_child(doc, boxed(40.0));
            }
            tree.layout((400.0, 300.0), 1.0, &mut text);
            tree.paint(&mut scene, &mut text);
            tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1
        };
        assert_eq!(grow(&mut tree, 5), 0.0, "fits");
        assert_eq!(grow(&mut tree, 5), 100.0, "400 px in 300: at the end");
        assert_eq!(grow(&mut tree, 1), 140.0, "followed");
        assert!(tree.scroll((100.0, 100.0), 0.0, -60.0, true));
        assert_eq!(grow(&mut tree, 1), 80.0, "scrolled up: stays");
        assert!(tree.scroll((100.0, 100.0), 0.0, 1000.0, true));
        assert_eq!(grow(&mut tree, 1), 220.0, "back at the end: follows");
        // Scrolled up, older rows put above keep what's shown in place
        // (D-265); Jump to Latest goes back to the end.
        assert!(tree.scroll((100.0, 100.0), 0.0, -100.0, true));
        let v = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert!(!v.is_at_end());
        let before = v.offset().1;
        v.keep_position_from_end();
        for _ in 0..2 {
            let w = tree.add(boxed(40.0));
            tree.insert_at(doc, 0, w);
        }
        assert_eq!(grow(&mut tree, 0), before + 80.0, "kept in place");
        tree.get_mut::<ScrollView>(scroll).unwrap().jump_to_end();
        assert_eq!(grow(&mut tree, 0), 300.0, "at the end");
        assert!(
            tree.get_mut_quiet::<ScrollView>(scroll)
                .unwrap()
                .is_at_end()
        );
    }

    /// Hidden and shown again, as a tab switched away from and back: a
    /// view scrolled up comes back where it was, to the device pixel, and
    /// one at the end is still at the end of what arrived meanwhile.
    #[test]
    fn hidden_and_shown_again_it_keeps_its_place() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let column = || {
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                flex_grow: 1.0,
                min_size: taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
        };
        // Two "tabs": the chat's, and another shown instead of it.
        let tab = tree.add_child(root, column());
        let other = tree.add_child(root, column());
        tree.set_hidden(other, true);
        let scroll = tree.add_child(tab, ScrollView::new().follows_end());
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: taffy::FlexDirection::Column,
                ..Default::default()
            }),
        );
        for _ in 0..20 {
            tree.add_child(doc, boxed(40.0));
        }
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((400.0, 300.0), 2.0, &mut text);
            tree.paint(&mut scene, &mut text);
            tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1
        };
        let switch = |tree: &mut WidgetTree, away: bool| {
            tree.set_hidden(tab, away);
            tree.set_hidden(other, !away);
        };
        assert_eq!(frame(&mut tree), 500.0, "800 px in 300: at the end");
        // Scrolled up by a part of a pixel's worth of steps.
        assert!(tree.scroll((100.0, 100.0), 0.0, -123.5, true));
        let place = frame(&mut tree);
        assert_eq!(place, 376.5, "a whole device pixel at 2x");
        switch(&mut tree, true);
        frame(&mut tree);
        frame(&mut tree);
        switch(&mut tree, false);
        assert_eq!(frame(&mut tree), place, "back where it was");
        // At the end, more arriving while it's away: still at the end.
        assert!(tree.scroll((100.0, 100.0), 0.0, 1000.0, true));
        assert_eq!(frame(&mut tree), 500.0);
        switch(&mut tree, true);
        frame(&mut tree);
        for _ in 0..3 {
            tree.add_child(doc, boxed(40.0));
        }
        frame(&mut tree);
        switch(&mut tree, false);
        assert_eq!(frame(&mut tree), 620.0, "followed what came meanwhile");
        // The scroll view itself hidden (a chat's log while it loads).
        assert!(tree.scroll((100.0, 100.0), 0.0, -200.0, true));
        let place = frame(&mut tree);
        tree.set_hidden(scroll, true);
        frame(&mut tree);
        tree.set_hidden(scroll, false);
        assert_eq!(frame(&mut tree), place);
    }

    #[test]
    fn document_overflows_and_scrolling_moves_frames_and_pixels() {
        let (mut tree, scroll, rows, _) = fixture();
        assert_eq!(tree.frame(scroll).h, 300.0);
        assert_eq!(tree.frame(rows[5]).y, 200.0);
        assert!(tree.scroll((100.0, 100.0), 0.0, 100.0, true));
        assert_eq!(
            tree.frame(rows[5]).y,
            100.0,
            "children moved without relayout"
        );
        let blits = tree.take_blits();
        assert_eq!(blits.len(), 1);
        assert_eq!(blits[0].dy, -100.0);
        assert_eq!(
            blits[0].rect.w,
            400.0 - BAR,
            "the scrollbar column isn't blitted"
        );
        // Hit testing follows the moved frames.
        assert_eq!(tree.hit_test((50.0, 110.0)), Some(rows[5]));
        // Can't scroll past the end.
        tree.scroll((100.0, 100.0), 0.0, 10_000.0, true);
        let last = tree.frame(*rows.last().unwrap());
        assert!(
            last.y + last.h <= 300.0 + 0.5,
            "bottom reached, not past it"
        );
    }

    /// A full-width list whose rows are wider than the view (as the
    /// debugger's variables).
    struct Wide;

    impl crate::kit::Widget for Wide {
        fn style(&self) -> Style {
            Style {
                size: taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }
        }

        fn measure(&mut self, _cx: &mut crate::kit::MeasureCx, _w: Option<f32>) -> (f32, f32) {
            (900.0, 40.0)
        }

        fn draw(&mut self, _cx: &mut crate::kit::DrawCx) {}

        crate::impl_as_any!();
    }

    /// Below a scale of 1 (80% zoom on a 1× screen), each scroll moves
    /// whole device pixels, so blits keep what's drawn where it's hit.
    #[test]
    fn scrolling_below_a_scale_of_one_moves_whole_device_pixels() {
        let (mut tree, scroll, rows, _) = fixture();
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 0.8, &mut text);
        let mut scene = oxide_render::Scene::new(0.8);
        tree.paint(&mut scene, &mut text);
        tree.take_blits();
        let whole = |v: f32| ((v * 0.8) - (v * 0.8).round()).abs() < 1e-3;
        let mut moved = 0.0;
        for _ in 0..40 {
            tree.scroll((100.0, 100.0), 0.0, 1.0, true);
            for b in tree.take_blits() {
                assert!(whole(b.dy), "a blit of {} UI px", b.dy);
                moved -= b.dy;
            }
        }
        let offset = tree.frame(scroll).y - tree.frame(rows[0]).y;
        assert!(whole(offset), "offset {offset}");
        assert!(
            (offset - moved).abs() < 1e-3,
            "drawn {moved}, hit at {offset}"
        );
    }

    #[test]
    fn content_wider_than_the_view_scrolls_sideways() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let (scroll, doc) = scroll_view(&mut tree, root, Style::default());
        let wide = tree.add_child(doc, Wide);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        assert_eq!(tree.frame(wide).w, 900.0, "as wide as it measures");
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let view = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert_eq!(
            view.bars.visible(&view.geometry()),
            (false, false),
            "the horizontal bar hides until the view scrolls sideways"
        );
        assert!(tree.scroll((100.0, 20.0), 100.0, 0.0, true));
        assert_eq!(tree.frame(wide).x, -100.0);
        let view = tree.get_mut_quiet::<ScrollView>(scroll).unwrap();
        assert_eq!(view.bars.visible(&view.geometry()), (true, false));
    }

    #[test]
    fn focusing_an_offscreen_widget_reveals_it() {
        let (mut tree, scroll, _, field) = fixture();
        assert!(tree.frame(field).y > 300.0, "starts out of view");
        tree.set_focus(Some(field));
        let f = tree.frame(field);
        assert!(f.y >= 0.0 && f.y + f.h <= 300.0, "revealed: {f:?}");
        assert!(tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1 > 0.0);
    }

    /// Focus handed over in place (D-1160) leaves the view where it is.
    #[test]
    fn focus_set_in_place_scrolls_nothing() {
        let (mut tree, scroll, _, field) = fixture();
        tree.set_focus_in_place(Some(field));
        assert_eq!(tree.focused(), Some(field));
        assert_eq!(
            tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1,
            0.0
        );
        // And focus set as usual reveals again.
        tree.set_focus(None);
        tree.set_focus(Some(field));
        assert!(tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1 > 0.0);
    }
}
