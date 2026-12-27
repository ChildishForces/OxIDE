//! A segmented control (D-302): a rounded, outlined track the width it's
//! given, its options in equal segments, the chosen one on a piece of glass
//! as a button's (`kit::glass`, D-1798414511) with bright text, the others muted
//! until hovered. Choosing one slides the glass across to it (eased, 150 ms,
//! timed redraws only while it moves); hovered and pressed it answers as a
//! button does, growing no further than the track's outline.

use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};

use super::basic::ui_style;
use crate::kit::glass::{GLASS_RADIUS, GlassLook, REACH};
use crate::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use crate::theme;

/// Its outline, the chosen segment's glass, and the others' text.
const EDGE: crate::theme::Token = theme::SEGMENTED_BORDER;
const FILL: crate::theme::Token = theme::SEGMENTED_SELECTED;
const TEXT: crate::theme::Token = theme::SEGMENTED_TEXT;
const HEIGHT: f32 = 28.0;
/// The track's corners, as a button's; the glass's are inside them.
const RADIUS: f32 = GLASS_RADIUS;
const INSET: f32 = 2.0;
/// How much of the glass's colour covers what's under it.
const TINT_ALPHA: f32 = 0.85;
/// How long the glass takes to slide, and between its frames.
const SLIDE: Duration = crate::theme::motion::SLIDE;
const FRAME: Duration = crate::theme::motion::FRAME;

type OnChange = Box<dyn FnMut(&mut EventCx, usize)>;

pub struct SegmentedControl {
    options: Vec<String>,
    selected: usize,
    on_change: Option<OnChange>,
    /// The glass's slide: from which segment (fractional), since when.
    slide: Option<(f32, Instant)>,
    look: GlassLook,
    /// The segment under the mouse, and whether the chosen one is pressed.
    over: Option<usize>,
    pressed: bool,
    /// Each label shaped bright and muted, for a scale.
    shaped: Option<(f32, Vec<(ShapedLine, ShapedLine)>)>,
}

impl SegmentedControl {
    pub fn new(options: Vec<String>, selected: usize) -> Self {
        let options: Vec<String> = options.into_iter().map(crate::i18n::tr_owned).collect();
        Self {
            options,
            selected,
            on_change: None,
            slide: None,
            look: GlassLook::default(),
            over: None,
            pressed: false,
            shaped: None,
        }
    }

    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Choose `i` (the glass slides to it). Returns whether it changed
    /// (repaint it then).
    pub fn set_selected(&mut self, i: usize) -> bool {
        if i == self.selected || i >= self.options.len() {
            return false;
        }
        self.slide = Some((self.position(), Instant::now()));
        self.selected = i;
        true
    }

    /// Where the glass is now, in segments (fractional while it slides).
    fn position(&self) -> f32 {
        let to = self.selected as f32;
        let Some((from, since)) = self.slide else {
            return to;
        };
        if crate::kit::focus::instant() {
            return to;
        }
        let t = (since.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).clamp(0.0, 1.0);
        let e = crate::theme::motion::EASE_RESPOND.at(t);
        from + (to - from) * e
    }

    fn sliding(&self) -> bool {
        !crate::kit::focus::instant() && self.slide.is_some_and(|(_, s)| s.elapsed() < SLIDE)
    }

    fn segment_at(&self, bounds: Rect, x: f32) -> Option<usize> {
        let n = self.options.len();
        if n == 0 || bounds.w <= 0.0 {
            return None;
        }
        let k = ((x - bounds.x) / (bounds.w / n as f32)).floor();
        (k >= 0.0 && (k as usize) < n).then_some(k as usize)
    }
}

impl Widget for SegmentedControl {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(HEIGHT),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let n = self.options.len().max(1);
        cx.scene.quad(
            Quad::fill(b, theme::GLASS.get())
                .rounded(RADIUS)
                .border(1.0, EDGE.get()),
        );
        // The glass, inset inside the outline, where it is (sliding or not).
        let seg = b.w / n as f32;
        let at = self.position();
        let over = self.over.filter(|_| cx.is_hovered());
        let on_choice = over == Some(self.selected);
        if self.look.follow(on_choice, self.pressed) {
            cx.set_needs_display_at(Instant::now() + FRAME);
        }
        let snap = |v: f32| (v * s).round() / s;
        let (left, right) = (b.x + at * seg + INSET, b.x + (at + 1.0) * seg - INSET);
        let bounds = Rect::new(
            snap(left),
            b.y + INSET,
            snap(right) - snap(left),
            b.h - 2.0 * INSET,
        );
        let tint = FILL.with_alpha(TINT_ALPHA);
        let mut glass = self.look.of(bounds, RADIUS - INSET, tint);
        // Pressed, it grows as far as the track's outline, not over it.
        glass.grow = glass.grow.min(2.0 * (INSET - 1.0) / bounds.w.max(1.0));
        if !self.options.is_empty() {
            cx.scene.glass(glass);
        }
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let style = ui_style(theme::UI_FONT_SIZE);
            let lines = self
                .options
                .iter()
                .map(|o| {
                    (
                        cx.text.shape_line(o, &[], theme::UI_TEXT.get(), &style, s),
                        cx.text.shape_line(o, &[], TEXT.get(), &style, s),
                    )
                })
                .collect();
            self.shaped = Some((s, lines));
        }
        let lines = &self.shaped.as_ref().unwrap().1;
        for (k, (bright, muted)) in lines.iter().enumerate() {
            // The label nearest the glass's centre is bright, and the one
            // under the mouse.
            let line = if (at - k as f32).abs() < 0.5 || over == Some(k) {
                bright
            } else {
                muted
            };
            let x = b.x + k as f32 * seg + (seg - line.width / s) / 2.0;
            let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
            cx.scene
                .push_clip(Rect::new(b.x + k as f32 * seg, b.y, seg, b.h));
            cx.text
                .paint_line(cx.scene, line, (x.max(b.x + k as f32 * seg + 4.0), y));
            cx.scene.pop_clip();
        }
        if self.sliding() {
            cx.set_needs_display_in_at(b, Instant::now() + FRAME);
        }
    }

    /// The glass reads past its edge, wherever it is on the track.
    fn backdrop_area(&self, frame: Rect) -> Option<Rect> {
        Some(Rect::new(
            frame.x - REACH,
            frame.y - REACH,
            frame.w + 2.0 * REACH,
            frame.h + 2.0 * REACH,
        ))
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.over = None;
                cx.set_needs_display();
                true
            }
            Event::MouseMoved { pos, .. } => {
                let over = self.segment_at(cx.bounds(), pos.0);
                if over != self.over {
                    self.over = over;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                self.pressed = true;
                cx.set_needs_display();
                if let Some(k) = self.segment_at(cx.bounds(), pos.0)
                    && self.set_selected(k)
                {
                    cx.set_needs_display();
                    if let Some(mut f) = self.on_change.take() {
                        f(cx, k);
                        self.on_change = Some(f);
                    }
                }
                true
            }
            Event::MouseUp { .. } => {
                self.pressed = false;
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TabList);
        let b = cx.bounds;
        let seg = b.w / self.options.len().max(1) as f32;
        for (k, o) in self.options.iter().enumerate() {
            let mut tab = accesskit::Node::new(accesskit::Role::Tab);
            tab.set_label(o.clone());
            tab.set_bounds(cx.rect(Rect::new(b.x + k as f32 * seg, b.y, seg, b.h)));
            if k == self.selected {
                tab.set_selected(true);
            }
            tab.add_action(accesskit::Action::Click);
            cx.add_virtual_child(k as u32, tab);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;

    /// A click on a segment chooses it (once), and the glass slides from
    /// where it was to it; it stays put when nothing changes.
    #[test]
    fn a_click_chooses_and_the_fill_slides() {
        let mut tree = WidgetTree::new();
        let root = tree.add(super::super::Panel::new(Style::default()));
        tree.set_root(root);
        let chosen = std::rc::Rc::new(std::cell::Cell::new(None));
        let c = chosen.clone();
        let id = tree.add_child(
            root,
            SegmentedControl::new(vec!["Whole Task".into(), "Last Turn".into()], 0)
                .on_change(move |_, k| c.set(Some(k))),
        );
        tree.layout((300.0, 100.0), 1.0, &mut oxide_render::TextSystem::new());
        let f = tree.frame(id);
        assert_eq!(f.w, 300.0, "the full width");
        tree.mouse_down(
            (f.x + f.w * 0.75, f.y + 10.0),
            winit::event::MouseButton::Left,
            1,
        );
        tree.mouse_up(
            (f.x + f.w * 0.75, f.y + 10.0),
            winit::event::MouseButton::Left,
        );
        assert_eq!(chosen.get(), Some(1));
        let s = tree.get_mut_quiet::<SegmentedControl>(id).unwrap();
        assert_eq!(s.selected(), 1);
        let p = s.position();
        assert!((0.0..1.0).contains(&p), "on its way: {p}");
        assert!(s.sliding());
        assert!(!s.set_selected(1), "already chosen");
        std::thread::sleep(SLIDE + Duration::from_millis(20));
        assert_eq!(s.position(), 1.0);
        assert!(!s.sliding());
    }

    /// The choice is on glass inside the track, which stays inside it
    /// pressed; under the mouse another option's label is bright. It
    /// repaints with what's near it.
    #[test]
    fn the_choice_is_glass_that_stays_on_the_track() {
        let mut tree = WidgetTree::new();
        let mut ts = oxide_render::TextSystem::new();
        let root = tree.add(super::super::Panel::new(Style::default()));
        tree.set_root(root);
        let id = tree.add_child(
            root,
            SegmentedControl::new(vec!["Editor".into(), "Both".into(), "Preview".into()], 1),
        );
        tree.layout((300.0, 100.0), 2.0, &mut ts);
        let f = tree.frame(id);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut ts);
        let g = *scene.glasses().next().expect("glass");
        assert_eq!((g.bounds.x, g.bounds.w), (f.x + 102.0, 96.0));
        assert_eq!(scene.glasses().count(), 1);
        tree.mouse_moved((f.x + 150.0, f.y + 10.0));
        tree.mouse_down(
            (f.x + 150.0, f.y + 10.0),
            winit::event::MouseButton::Left,
            1,
        );
        std::thread::sleep(theme::motion::HOVER + Duration::from_millis(20));
        for _ in 0..2 {
            scene.clear(2.0);
            tree.invalidate(f);
            tree.paint(&mut scene, &mut ts);
            std::thread::sleep(theme::motion::PRESS + Duration::from_millis(20));
        }
        scene.clear(2.0);
        tree.invalidate(f);
        tree.paint(&mut scene, &mut ts);
        let pressed = *scene.glasses().next().unwrap();
        assert!(pressed.grow > 0.0 && pressed.shine == 1.0, "{pressed:?}");
        let out = pressed.bounds.w * pressed.grow / 2.0;
        assert!(out <= INSET - 1.0 + 0.01, "inside the outline: {out}");
        tree.mouse_up((f.x + 150.0, f.y + 10.0), winit::event::MouseButton::Left);
        tree.mouse_moved((f.x + 250.0, f.y + 10.0));
        let s = tree.get_mut_quiet::<SegmentedControl>(id).unwrap();
        assert_eq!((s.over, s.selected()), (Some(2), 1));
        assert!(s.backdrop_area(f).unwrap().w > f.w);
    }
}
