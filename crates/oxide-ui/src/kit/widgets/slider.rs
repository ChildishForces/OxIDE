//! A slider (`NSSlider`, IntelliJ's `JSlider`; D-557): a value between a
//! minimum and a maximum, chosen by dragging its knob along a track, by
//! clicking the track (the knob jumps there), or with ← and → (a hundredth
//! of the range, or its `step`). The track fills from its start to the
//! knob in the accent colour. `on_change` is called as the value moves.
//!
//! Focus shows as the kit's focus border round the knob (D-276).

use oxide_render::{Quad, Rect};
use taffy::{Dimension, Style};

use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use crate::theme;

const H: f32 = 20.0;
const KNOB: f32 = 12.0;
const TRACK: f32 = 4.0;

type OnChange = Box<dyn FnMut(&mut EventCx, f32)>;

pub struct Slider {
    min: f32,
    max: f32,
    value: f32,
    /// What ← and → move it by (and what it snaps to, if set).
    step: Option<f32>,
    width: f32,
    label: String,
    dragging: bool,
    on_change: Option<OnChange>,
    focus: crate::kit::focus::FocusBorder,
}

impl Slider {
    /// A slider from `min` to `max` at `value`, 120 px wide.
    pub fn new(min: f32, max: f32, value: f32) -> Self {
        let (min, max) = if max > min {
            (min, max)
        } else {
            (min, min + 1.0)
        };
        Self {
            min,
            max,
            value: value.clamp(min, max),
            step: None,
            width: 120.0,
            label: String::new(),
            dragging: false,
            on_change: None,
            focus: Default::default(),
        }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// Values snap to multiples of `step` from `min`, and ← → move by it.
    pub fn step(mut self, step: f32) -> Self {
        self.step = (step > 0.0).then_some(step);
        self
    }

    /// Its name to accessibility.
    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, f32) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    /// Set without calling `on_change` (through `tree.get_mut`).
    pub fn set_value(&mut self, value: f32) {
        self.value = value.clamp(self.min, self.max);
    }

    fn snapped(&self, v: f32) -> f32 {
        let v = v.clamp(self.min, self.max);
        match self.step {
            Some(s) => (self.min + ((v - self.min) / s).round() * s).clamp(self.min, self.max),
            None => v,
        }
    }

    /// The track's span (window px) along which the knob's centre moves.
    fn span(b: Rect) -> (f32, f32) {
        (b.x + KNOB / 2.0, b.x + b.w - KNOB / 2.0)
    }

    fn knob(&self, b: Rect) -> Rect {
        let (x0, x1) = Self::span(b);
        let t = (self.value - self.min) / (self.max - self.min);
        let cx = x0 + (x1 - x0) * t;
        Rect::new(cx - KNOB / 2.0, b.y + (b.h - KNOB) / 2.0, KNOB, KNOB)
    }

    fn set(&mut self, cx: &mut EventCx, v: f32) {
        let v = self.snapped(v);
        if v == self.value {
            return;
        }
        self.value = v;
        cx.set_needs_display();
        cx.accessibility_changed();
        if let Some(f) = self.on_change.as_mut() {
            f(cx, v);
        }
    }

    fn at(&self, b: Rect, x: f32) -> f32 {
        let (x0, x1) = Self::span(b);
        let t = ((x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        self.min + (self.max - self.min) * t
    }

    fn nudge(&self) -> f32 {
        self.step.unwrap_or((self.max - self.min) / 100.0)
    }
}

impl Widget for Slider {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::length(self.width),
                height: Dimension::length(H),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (self.width, H)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn overdraw(&self) -> f32 {
        3.0
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let (x0, x1) = Self::span(b);
        let y = b.y + (b.h - TRACK) / 2.0;
        let knob = self.knob(b);
        let mid = knob.x + KNOB / 2.0;
        cx.scene.quad(
            Quad::fill(Rect::new(x0, y, x1 - x0, TRACK), theme::CHECKBOX.get())
                .rounded(TRACK / 2.0),
        );
        cx.scene.quad(
            Quad::fill(
                Rect::new(x0, y, (mid - x0).max(0.0), TRACK),
                theme::CHECKED.get(),
            )
            .rounded(TRACK / 2.0),
        );
        cx.scene.quad(
            Quad::fill(knob, theme::TEXT_ON_ACCENT.get())
                .rounded(KNOB / 2.0)
                .border(1.0, theme::CHECKBOX_BORDER.get()),
        );
        self.focus
            .draw(cx, knob, KNOB / 2.0, oxide_render::Color::TRANSPARENT);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                cx.request_focus();
                self.dragging = true;
                let v = self.at(cx.bounds(), pos.0);
                self.set(cx, v);
                true
            }
            Event::MouseDragged { pos } if self.dragging => {
                let v = self.at(cx.bounds(), pos.0);
                self.set(cx, v);
                true
            }
            Event::MouseUp { .. } => {
                self.dragging = false;
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let d = if *action == actions::MOVE_LEFT {
            -self.nudge()
        } else if *action == actions::MOVE_RIGHT {
            self.nudge()
        } else {
            return false;
        };
        let v = self.value + d;
        self.set(cx, v);
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Slider);
        cx.node.set_label(self.label.as_str());
        cx.node.set_numeric_value(self.value as f64);
        cx.node.set_min_numeric_value(self.min as f64);
        cx.node.set_max_numeric_value(self.max as f64);
        cx.node.add_action(accesskit::Action::Increment);
        cx.node.add_action(accesskit::Action::Decrement);
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        let v = match action {
            accesskit::Action::Increment => self.value + self.nudge(),
            accesskit::Action::Decrement => self.value - self.nudge(),
            _ => return false,
        };
        self.set(cx, v);
        true
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;

    #[test]
    fn drag_click_and_keys() {
        let seen = std::rc::Rc::new(std::cell::Cell::new(0.0f32));
        let s = seen.clone();
        let mut tree = WidgetTree::new();
        let id = tree.add(
            Slider::new(100.0, 900.0, 400.0)
                .width(212.0)
                .on_change(move |_, v| s.set(v)),
        );
        tree.set_root(id);
        tree.layout((212.0, 20.0), 1.0, &mut oxide_render::TextSystem::new());
        // The track's span: 6 to 206 px, 800 over 200 px.
        tree.mouse_down((106.0, 10.0), winit::event::MouseButton::Left, 1);
        assert_eq!(seen.get(), 500.0, "a click puts the knob there");
        tree.mouse_moved((206.0, 10.0));
        tree.mouse_up((206.0, 10.0), winit::event::MouseButton::Left);
        assert_eq!(seen.get(), 900.0, "dragged to the end");
        tree.set_focus(Some(id));
        tree.perform_action(&actions::MOVE_LEFT);
        assert_eq!(seen.get(), 892.0, "← a hundredth of the range");
        let mut stepped = Slider::new(0.0, 1.0, 0.0).step(0.25);
        assert_eq!(stepped.snapped(0.6), 0.5);
        stepped.set_value(3.0);
        assert_eq!(stepped.value(), 1.0, "clamped");
    }
}
