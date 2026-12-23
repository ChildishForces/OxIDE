//! Foundations ▸ Motion (D-430): the motion tokens (`theme::motion`), each
//! duration with what it's for and, for transitions and loops, a demo that
//! plays it; the easings plotted; the spring and momentum configs.
//!
//! Demos play once when they first show and again while the mouse is over
//! them, then stop: the page doesn't keep the window busy.

use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, FlexWrap, Style};
use oxide_ui::kit::widgets::{Label, Panel, ui_style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::theme::motion::{self, Easing, MomentumConfig, SpringConfig};

use crate::Ctx;
use crate::chrome::{Prose, card, column, grid, pad, row, sized};

/// The pause after a demo before it plays again (while hovered).
const REST: Duration = Duration::from_millis(700);
/// How long a curve's marker takes to run along it.
const CURVE_RUN: Duration = Duration::from_millis(900);

/// What a demo shows.
#[derive(Clone, Copy)]
pub enum Demo {
    /// A dot crossing a track over a duration with an easing.
    Track(Duration, Easing),
    /// A dot approaching the end exponentially with this time constant
    /// (over five of it).
    Approach(Duration),
    /// An easing's curve, a marker running along it.
    Curve(Easing),
    /// A spring's step response, plotted, a marker running along it.
    Spring(SpringConfig),
    /// Momentum's distance travelled, plotted.
    Momentum(MomentumConfig),
}

pub struct MotionDemo {
    demo: Demo,
    started: Option<Instant>,
    hovered: bool,
}

impl MotionDemo {
    pub fn new(demo: Demo) -> Self {
        Self {
            demo,
            started: None,
            hovered: false,
        }
    }

    /// How long one play takes.
    fn length(&self) -> Duration {
        match self.demo {
            Demo::Track(d, _) => d.max(Duration::from_millis(1)),
            Demo::Approach(tau) => tau * 5,
            Demo::Curve(_) => CURVE_RUN,
            Demo::Spring(s) => s.settle(),
            Demo::Momentum(m) => Duration::from_secs_f32(4.6 / m.rate),
        }
    }

    /// The progress through this play (0 to 1), and whether it still
    /// moves (playing, or about to play again while hovered).
    fn phase(&mut self, now: Instant) -> (f32, bool) {
        let started = *self.started.get_or_insert(now);
        let len = self.length();
        let t = now.duration_since(started);
        if t < len {
            return (t.as_secs_f32() / len.as_secs_f32(), true);
        }
        if self.hovered {
            if t >= len + REST {
                self.started = Some(now);
                return (0.0, true);
            }
            return (1.0, true);
        }
        (1.0, false)
    }

    /// The plotted curve's value at `x` (0 to 1), and its range's top.
    fn curve(&self, x: f32) -> f32 {
        match self.demo {
            Demo::Track(_, e) | Demo::Curve(e) => e.at(x),
            Demo::Approach(_) => 1.0 - (-5.0 * x).exp(),
            Demo::Spring(s) => {
                // A step from 0 to 1, critically damped: 1 − (1 + ωt)e^(−ωt).
                let w = s.stiffness.sqrt();
                let t = x * s.settle().as_secs_f32();
                1.0 - (1.0 + w * t) * (-w * t).exp()
            }
            Demo::Momentum(m) => {
                // Distance travelled, as a share of all of it: 1 − e^(−rt).
                let t = x * 4.6 / m.rate;
                1.0 - (-m.rate * t).exp()
            }
        }
    }
}

impl Widget for MotionDemo {
    fn style(&self) -> Style {
        match self.demo {
            Demo::Track(..) | Demo::Approach(_) => sized(180.0, 20.0),
            _ => sized(180.0, 110.0),
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        match self.demo {
            Demo::Track(..) | Demo::Approach(_) => (180.0, 20.0),
            _ => (180.0, 110.0),
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let now = Instant::now();
        let (p, moving) = self.phase(now);
        let accent = theme::ACCENT.get();
        match self.demo {
            Demo::Track(..) | Demo::Approach(_) => {
                let y = b.y + b.h / 2.0;
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x, y - 2.0, b.w, 4.0), theme::FILL_STRONG.get())
                        .rounded(2.0),
                );
                let d = 12.0;
                let x = b.x + self.curve(p) * (b.w - d);
                cx.scene
                    .quad(Quad::fill(Rect::new(x, y - d / 2.0, d, d), accent).rounded(d / 2.0));
            }
            _ => {
                // The plot: a frame, the curve as dots, a marker on it.
                cx.scene.quad(
                    Quad::fill(b, theme::FILL.get())
                        .rounded(6.0)
                        .border(1.0, theme::BORDER.get()),
                );
                let inner = Rect::new(b.x + 10.0, b.y + 10.0, b.w - 20.0, b.h - 20.0);
                let at = |x: f32, v: f32| (inner.x + x * inner.w, inner.y + inner.h - v * inner.h);
                let line = theme::UI_TEXT_SECONDARY.get();
                let n = 120;
                for k in 0..=n {
                    let x = k as f32 / n as f32;
                    let (px, py) = at(x, self.curve(x));
                    let r = 1.6;
                    cx.scene.quad(
                        Quad::fill(Rect::new(px - r / 2.0, py - r / 2.0, r, r), line)
                            .rounded(r / 2.0),
                    );
                }
                let (mx, my) = at(p, self.curve(p));
                let d = 9.0;
                cx.scene.quad(
                    Quad::fill(Rect::new(mx - d / 2.0, my - d / 2.0, d, d), accent)
                        .rounded(d / 2.0),
                );
            }
        }
        if moving {
            cx.set_needs_display_in_at(b, now + motion::FRAME);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered => {
                self.hovered = true;
                // Play again now if it had finished.
                let done = self.started.is_none_or(|s| s.elapsed() >= self.length());
                if done {
                    self.started = Some(Instant::now());
                }
                cx.set_needs_display();
                true
            }
            Event::MouseExited => {
                self.hovered = false;
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(match self.demo {
            Demo::Track(d, e) => format!("{} ms, {}", d.as_millis(), e.name()),
            Demo::Approach(d) => format!("{} ms time constant", d.as_millis()),
            Demo::Curve(e) => format!("{} easing", e.name()),
            Demo::Spring(s) => format!("Spring, stiffness {}", s.stiffness),
            Demo::Momentum(m) => format!("Momentum, rate {} a second", m.rate),
        });
    }

    oxide_ui::impl_as_any!();
}

/// A duration as the guide writes it: `150 ms`, `1.33 s`.
fn shown(d: Duration) -> String {
    let ms = d.as_secs_f64() * 1000.0;
    if ms >= 1000.0 {
        let s = format!("{:.2}", ms / 1000.0);
        format!("{} s", s.trim_end_matches('0').trim_end_matches('.'))
    } else if (ms - ms.round()).abs() > 0.05 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

fn mono(text: impl Into<String>) -> Label {
    let mut st = ui_style(12.0);
    st.family = theme::MONO_FONT.into();
    Label::new(text).text_style(st)
}

/// The page.
pub fn page(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    for (group, about) in [
        (
            "Transitions",
            "A change from one state to another. Hover a row to play it.",
        ),
        (
            "Delays and lingers",
            "How long before a state changes: waiting to show something, or keeping it a while after.",
        ),
        (
            "Loops",
            "Things that move while work is under way. Hover a row to play one cycle.",
        ),
        (
            "Frames",
            "How often something moving repaints: only its own rect, only while it moves.",
        ),
    ] {
        let s = crate::chrome::heading(tree, doc, group, Some(about));
        let c = tree.add_child(s, card(column(0.0)));
        for (i, t) in motion::CATALOGUE
            .iter()
            .filter(|t| t.group == group)
            .enumerate()
        {
            if i > 0 {
                crate::chrome::rule(tree, c);
            }
            let mut line = row(16.0);
            line.flex_wrap = FlexWrap::NoWrap;
            line.align_items = oxide_ui::kit::taffy::AlignItems::CENTER;
            line.padding = pad(9.0, 20.0, 9.0, 20.0);
            let l = tree.add_child(c, Panel::new(line));
            tree.add_child(l, mono(t.name).bold().with_style(sized(170.0, 18.0)));
            tree.add_child(
                l,
                Label::new(shown(t.value))
                    .size(13.0)
                    .with_style(sized(70.0, 18.0)),
            );
            let easing = match (t.easing, t.name) {
                (Some(e), _) => e.name(),
                (None, "TAB_SETTLE") => "Exponential",
                (None, _) => "—",
            };
            tree.add_child(
                l,
                Label::new(easing)
                    .size(12.0)
                    .color(theme::UI_TEXT_SECONDARY)
                    .with_style(sized(90.0, 18.0)),
            );
            tree.add_child(
                l,
                Label::new(t.use_)
                    .size(12.0)
                    .color(theme::UI_TEXT_SECONDARY)
                    .with_style(Style {
                        flex_grow: 1.0,
                        min_size: crate::chrome::shrinkable(),
                        ..Default::default()
                    }),
            );
            if matches!(group, "Transitions" | "Loops") {
                let demo = match t.easing {
                    Some(e) => Demo::Track(t.value, e),
                    None => Demo::Approach(t.value),
                };
                tree.add_child(l, MotionDemo::new(demo));
            } else {
                tree.add_child(l, Panel::new(sized(180.0, 20.0)));
            }
        }
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Easing",
        Some(
            "How a transition moves from start to end. Respond with out-cubic, reveal with out-quint, travel with in-out cubic, fade with smooth.",
        ),
    );
    let cards = tree.add_child(s, Panel::new(grid(16.0)));
    for (e, formula, use_) in [
        (
            Easing::Linear,
            "t",
            "Loops at a constant pace; the gutter's fades",
        ),
        (
            Easing::OutCubic,
            "1 − (1 − t)³",
            "EASE_RESPOND: focus, slides, fills, entering content",
        ),
        (
            Easing::OutQuint,
            "1 − (1 − t)⁵",
            "EASE_REVEAL: opening out of an edge (the blame column)",
        ),
        (
            Easing::InOutCubic,
            "4t³, then 1 − (2 − 2t)³ ⁄ 2",
            "EASE_TRAVEL: the window zoom, progress sweeps, the spinner",
        ),
        (
            Easing::Smooth,
            "t²(3 − 2t)",
            "EASE_FADE: scrollbars, header controls",
        ),
    ] {
        let p = tree.add_child(cards, card(column(8.0)));
        if let Some(panel) = tree.get_mut::<Panel>(p) {
            panel.style.padding = pad(14.0, 14.0, 14.0, 14.0);
            panel.style.size.width = Dimension::length(208.0);
        }
        tree.add_child(p, MotionDemo::new(Demo::Curve(e)));
        tree.add_child(p, Label::new(e.name()).size(13.0).bold());
        tree.add_child(
            p,
            Prose::new(formula)
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );
        tree.add_child(p, Prose::new(use_).size(11.0).color(theme::UI_TEXT_MUTED));
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Springs and momentum",
        Some(
            "Physics where a motion can be interrupted: a critically damped spring never overshoots and keeps its speed when retargeted; momentum decays exponentially.",
        ),
    );
    let cards = tree.add_child(s, Panel::new(grid(16.0)));
    let spring = motion::SPRING_SLIDE;
    let toast = motion::SPRING_TOAST;
    let swipe = motion::SPRING_SWIPE;
    let widen = motion::SPRING_WIDEN;
    let page = motion::SPRING_PAGE;
    let lift = motion::SPRING_LIFT;
    let popup = motion::SPRING_POPUP;
    let wheel = motion::MOMENTUM_WHEEL;
    let flick = motion::MOMENTUM_FLICK;
    for (demo, name, lines, use_) in [
        (
            Demo::Spring(spring),
            "SPRING_SLIDE",
            vec![
                format!("stiffness {}", spring.stiffness),
                format!("damping {} (critical)", spring.damping()),
                format!("settles in ≈ {}", shown(spring.settle())),
            ],
            "Tool windows and split panes sliding open and shut",
        ),
        (
            Demo::Spring(toast),
            "SPRING_TOAST",
            vec![
                format!("stiffness {}", toast.stiffness),
                format!("settles in ≈ {}", shown(toast.settle())),
            ],
            "Toasts arriving, stacking, opening out and going",
        ),
        (
            Demo::Spring(widen),
            "SPRING_WIDEN",
            vec![
                format!("stiffness {}", widen.stiffness),
                format!("settles in ≈ {}", shown(widen.settle())),
            ],
            "A page's column widening to the tab and back",
        ),
        (
            Demo::Spring(page),
            "SPRING_PAGE",
            vec![
                format!("stiffness {}", page.stiffness),
                format!("settles in ≈ {}", shown(page.settle())),
            ],
            "A gallery's pictures sliding as one turns to the next",
        ),
        (
            Demo::Spring(lift),
            "SPRING_LIFT",
            vec![
                format!("stiffness {}", lift.stiffness),
                format!("settles in ≈ {}", shown(lift.settle())),
            ],
            "A thumbnail growing into a gallery's picture and back",
        ),
        (
            Demo::Spring(swipe),
            "SPRING_SWIPE",
            vec![
                format!("stiffness {}", swipe.stiffness),
                format!("settles in ≈ {}", shown(swipe.settle())),
            ],
            "A toast swiped away",
        ),
        (
            Demo::Spring(popup),
            "SPRING_POPUP",
            vec![
                format!("stiffness {}", popup.stiffness),
                format!("settles in ≈ {}", shown(popup.settle())),
                format!("from {}× size", motion::POPUP_SCALE),
            ],
            "Menus and dropdowns scaling from their corner as they fade in and out",
        ),
        (
            Demo::Momentum(wheel),
            "MOMENTUM_WHEEL",
            vec![
                format!("rate {} a second", wheel.rate),
                format!("gain {}", wheel.gain),
            ],
            "A mouse wheel's notch: 40 px → 60 px over about 0.2 s",
        ),
        (
            Demo::Momentum(flick),
            "MOMENTUM_FLICK",
            vec![format!("rate {} a second", flick.rate)],
            "Kinetic scrolling after a flick",
        ),
    ] {
        let p = tree.add_child(cards, card(column(6.0)));
        if let Some(panel) = tree.get_mut::<Panel>(p) {
            panel.style.padding = pad(14.0, 14.0, 14.0, 14.0);
            panel.style.size.width = Dimension::length(208.0);
        }
        tree.add_child(p, MotionDemo::new(demo));
        tree.add_child(p, mono(name).bold());
        for l in lines {
            tree.add_child(p, mono(l).color(theme::UI_TEXT_SECONDARY));
        }
        tree.add_child(p, Prose::new(use_).size(11.0).color(theme::UI_TEXT_MUTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_the_guide_writes_them() {
        assert_eq!(shown(Duration::from_millis(150)), "150 ms");
        assert_eq!(shown(Duration::from_millis(1_333)), "1.33 s");
        assert_eq!(shown(Duration::from_secs(2)), "2 s");
        assert_eq!(shown(Duration::from_micros(16_667)), "16.7 ms");
    }
}
