//! Background tasks (D-118), as RustRover shows them. While long-running
//! work goes on (a language server starting or indexing, a project sync,
//! the file index), the status bar shows the first task's title, how many
//! others run, and a progress bar. Clicking it opens a popup listing every
//! task with what it's on and its own bar; the popup closes by itself when
//! the last task finishes.
//!
//! Tasks are gathered each frame from their sources (`Analysis::tasks`,
//! profiles' `BackgroundTask::progress`, the file index) and compared with
//! what's shown, so nothing repaints while they stand still. A bar that
//! can't tell how far along it is slides a segment, redrawing only its own
//! rect at about 30 fps, and only while it's shown.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_render::{Color, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Popup, ui_style};
use oxide_ui::kit::{
    AccessCx, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
};
use oxide_ui::theme;

use crate::profile::TaskProgress;

const INDICATOR_W: f32 = 300.0;
const BAR_W: f32 = 100.0;
const BAR_H: f32 = 4.0;
const LIST_W: f32 = 380.0;
const ROW_H: f32 = 52.0;
/// An indeterminate bar's frame interval and sweep period.
const FRAME: Duration = oxide_ui::theme::motion::FRAME_30;
const SWEEP: f32 = oxide_ui::theme::motion::STATUS_SWEEP.as_secs_f32();
/// How long the indicator stays after the last task ends: servers end
/// one phase just before starting the next, and it shouldn't flicker.
const LINGER: Duration = oxide_ui::theme::motion::STATUS_LINGER;
const TRACK: oxide_ui::theme::Token = oxide_ui::theme::FILL_STRONG;
/// IntelliJ New UI's progress blue.
const FILL: oxide_ui::theme::Token = oxide_ui::theme::CHECKED;

/// `r` snapped to device pixels.
fn snap(r: Rect, s: f32) -> Rect {
    let x = (r.x * s).round() / s;
    let y = (r.y * s).round() / s;
    Rect::new(
        x,
        y,
        ((r.x + r.w) * s).round() / s - x,
        ((r.y + r.h) * s).round() / s - y,
    )
}

/// A progress bar in `r`: filled to `fraction`, or (`None`) a segment
/// sliding across, which asks to redraw `r` next frame.
fn bar(cx: &mut DrawCx, r: Rect, fraction: Option<f32>, epoch: Instant) {
    let r = snap(r, cx.scale);
    let radius = r.h / 2.0;
    cx.scene.quad(Quad::fill(r, TRACK.get()).rounded(radius));
    match fraction {
        Some(f) => {
            let w = r.w * f.clamp(0.0, 1.0);
            if w > 0.0 {
                let fill = snap(Rect::new(r.x, r.y, w.max(r.h), r.h), cx.scale);
                cx.scene.quad(Quad::fill(fill, FILL.get()).rounded(radius));
            }
        }
        None => {
            let t = (epoch.elapsed().as_secs_f32() / SWEEP).fract();
            let seg = r.w * 0.35;
            let x = r.x - seg + (r.w + seg) * t;
            let (a, b) = (x.max(r.x), (x + seg).min(r.x + r.w));
            if b > a {
                let fill = snap(Rect::new(a, r.y, b - a, r.h), cx.scale);
                cx.scene.quad(Quad::fill(fill, FILL.get()).rounded(radius));
            }
            cx.set_needs_display_in_at(r, Instant::now() + FRAME);
        }
    }
}

/// `text` shaped to fit `max_w` logical px, cut short with "…".
fn fit(cx: &mut DrawCx, text: &str, color: Color, size: f32, max_w: f32) -> ShapedLine {
    let (s, style) = (cx.scale, ui_style(size));
    let line = cx.text.shape_line(text, &[], color, &style, s);
    if line.width / s <= max_w {
        return line;
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.pop().is_some() {
        let t: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        let line = cx.text.shape_line(&t, &[], color, &style, s);
        if line.width / s <= max_w {
            return line;
        }
    }
    cx.text.shape_line("…", &[], color, &style, s)
}

/// The status bar's indicator: the first task's title, "+N" others, and
/// its bar. Hidden while nothing runs.
pub struct TaskIndicator {
    tasks: Vec<TaskProgress>,
    epoch: Instant,
    clicked: Rc<Cell<bool>>,
}

impl Widget for TaskIndicator {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(INDICATOR_W),
                height: Dimension::percent(1.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(8.0),
                right: LengthPercentageAuto::length(12.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let Some(first) = self.tasks.first().cloned() else {
            return;
        };
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() {
            let r = Rect::new(b.x, b.y + 3.0, b.w, b.h - 6.0);
            cx.scene
                .quad(Quad::fill(r, oxide_ui::theme::FILL.get()).rounded(4.0));
        }
        let bar_r = Rect::new(
            b.x + b.w - 8.0 - BAR_W,
            b.y + (b.h - BAR_H) / 2.0,
            BAR_W,
            BAR_H,
        );
        let mut right = bar_r.x - 10.0;
        if self.tasks.len() > 1 {
            let more = format!("+{}", self.tasks.len() - 1);
            let line = cx.text.shape_line(
                &more,
                &[],
                theme::UI_TEXT_SECONDARY.get(),
                &ui_style(12.0),
                s,
            );
            right -= line.width / s;
            let y = b.y + (b.h - line.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &line, ((right * s).round() / s, y));
            right -= 8.0;
        }
        // The title, right-aligned against the bar.
        let max = (right - b.x - 8.0).max(0.0);
        let line = fit(cx, &first.title, theme::UI_TEXT_SECONDARY.get(), 12.0, max);
        let x = right - line.width / s;
        let y = b.y + (b.h - line.height / s) / 2.0;
        cx.text
            .paint_line(cx.scene, &line, ((x * s).round() / s, y));
        bar(cx, bar_r, first.fraction, self.epoch);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(true);
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        let label = match self.tasks.first() {
            Some(t) => format!("Background tasks: {}", t.title),
            None => "Background tasks".into(),
        };
        cx.node.set_label(label);
    }

    oxide_ui::impl_as_any!();
}

/// The popup's list: each task's title, bar and detail.
pub struct TaskList {
    tasks: Vec<TaskProgress>,
    epoch: Instant,
}

impl Widget for TaskList {
    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(LIST_W),
                height: Dimension::length(self.tasks.len() as f32 * ROW_H),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let w = b.w - 24.0;
        for (i, t) in self.tasks.clone().iter().enumerate() {
            let top = b.y + i as f32 * ROW_H;
            let x = ((b.x + 12.0) * s).round() / s;
            let title = fit(cx, &t.title, theme::UI_TEXT.get(), 13.0, w);
            cx.text.paint_line(cx.scene, &title, (x, top + 7.0));
            bar(
                cx,
                Rect::new(b.x + 12.0, top + 27.0, w, BAR_H),
                t.fraction,
                self.epoch,
            );
            let detail = match (&t.detail, t.fraction) {
                (Some(d), Some(f)) => format!("{d}  ·  {:.0}%", f * 100.0),
                (Some(d), None) => d.clone(),
                (None, Some(f)) => format!("{:.0}%", f * 100.0),
                (None, None) => String::new(),
            };
            if !detail.is_empty() {
                let line = fit(cx, &detail, theme::UI_TEXT_SECONDARY.get(), 11.5, w);
                cx.text.paint_line(cx.scene, &line, (x, top + 34.0));
            }
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Background tasks");
    }

    oxide_ui::impl_as_any!();
}

/// The indicator, its popup and what they show.
pub struct Background {
    pub indicator: WidgetId,
    clicked: Rc<Cell<bool>>,
    /// The open popup and its list.
    popup: Option<(WidgetId, WidgetId)>,
    shown: Vec<TaskProgress>,
    /// When the tasks ran out (they still show until `LINGER` passes).
    empty_since: Option<Instant>,
}

impl Background {
    /// Add the (hidden) indicator to the status bar.
    pub fn new(tree: &mut WidgetTree, status_bar: WidgetId) -> Self {
        let clicked = Rc::new(Cell::new(false));
        let indicator = tree.add_child(
            status_bar,
            TaskIndicator {
                tasks: Vec::new(),
                epoch: Instant::now(),
                clicked: clicked.clone(),
            },
        );
        tree.set_hidden(indicator, true);
        Self {
            indicator,
            clicked,
            popup: None,
            shown: Vec::new(),
            empty_since: None,
        }
    }

    /// Something is running (the indicator shows).
    pub fn has_tasks(&self) -> bool {
        !self.shown.is_empty()
    }

    /// Open or close the popup on the next `sync` (as a click does).
    pub fn toggle(&self) {
        self.clicked.set(true);
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Show `tasks`; open or close the popup on a click.
    pub fn sync(&mut self, tree: &mut WidgetTree, tasks: Vec<TaskProgress>) {
        self.sync_at(tree, tasks, Instant::now());
    }

    fn sync_at(&mut self, tree: &mut WidgetTree, mut tasks: Vec<TaskProgress>, now: Instant) {
        if !tasks.is_empty() {
            self.empty_since = None;
        } else if !self.shown.is_empty() {
            let since = *self.empty_since.get_or_insert_with(|| {
                // Come back when it's time to hide.
                let f = tree.frame(self.indicator);
                tree.invalidate_at(f, now + LINGER);
                now
            });
            if now < since + LINGER {
                tasks = self.shown.clone();
            }
        }
        // A click outside (the indicator included) closed it.
        let dismissed = self.popup.is_some_and(|(p, _)| !tree.is_overlay(p));
        if dismissed {
            self.popup = None;
        }
        if tasks != self.shown {
            if tasks.is_empty() != self.shown.is_empty() {
                tree.set_hidden(self.indicator, tasks.is_empty());
            }
            if let Some(v) = tree.get_mut::<TaskIndicator>(self.indicator) {
                v.tasks = tasks.clone();
            }
            match self.popup {
                Some((p, _)) if tasks.is_empty() => {
                    tree.close_overlay(p);
                    self.popup = None;
                }
                Some((_, list)) => {
                    let resized = tasks.len() != self.shown.len();
                    if let Some(l) = tree.get_mut::<TaskList>(list) {
                        l.tasks = tasks.clone();
                    }
                    if resized {
                        tree.set_needs_layout();
                    }
                }
                None => {}
            }
            self.shown = tasks;
        }
        if self.clicked.take() && !dismissed {
            if let Some((p, _)) = self.popup.take() {
                tree.close_overlay(p);
            } else if !self.shown.is_empty() {
                self.open(tree);
            }
        }
    }

    fn open(&mut self, tree: &mut WidgetTree) {
        let anchor = tree.frame(self.indicator);
        // Right-aligned with the indicator.
        let anchor = Rect::new(anchor.x + anchor.w - LIST_W - 8.0, anchor.y, LIST_W, 0.0);
        let popup = tree.show_overlay(
            Popup { padding: 6.0 },
            anchor,
            OverlayOptions {
                placement: Placement::Above,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let list = tree.add_child(
            popup,
            TaskList {
                tasks: self.shown.clone(),
                epoch: Instant::now(),
            },
        );
        self.popup = Some((popup, list));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(title: &str) -> TaskProgress {
        TaskProgress {
            title: title.into(),
            detail: None,
            fraction: None,
        }
    }

    #[test]
    fn shows_while_tasks_run_and_the_popup_follows_them() {
        let mut tree = WidgetTree::new();
        let bar = tree.add(oxide_ui::kit::widgets::Panel::new(Style::default()));
        tree.set_root(bar);
        let mut bg = Background::new(&mut tree, bar);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(tree.is_hidden(bg.indicator));
        bg.sync(&mut tree, vec![task("Indexing"), task("Syncing")]);
        assert!(!tree.is_hidden(bg.indicator));
        // A click opens the list; it follows the tasks.
        bg.clicked.set(true);
        bg.sync(&mut tree, vec![task("Indexing"), task("Syncing")]);
        assert!(bg.is_open());
        let (_, list) = bg.popup.unwrap();
        bg.sync(&mut tree, vec![task("Syncing")]);
        assert_eq!(
            tree.get_mut::<TaskList>(list).unwrap().tasks,
            [task("Syncing")]
        );
        // A second click closes it; the last task ending hides everything.
        bg.clicked.set(true);
        bg.sync(&mut tree, vec![task("Syncing")]);
        assert!(!bg.is_open());
        bg.clicked.set(true);
        bg.sync(&mut tree, vec![task("Syncing")]);
        assert!(bg.is_open());
        // The last task ending: everything stays a moment (the next phase
        // may start), then hides.
        let t0 = Instant::now();
        bg.sync_at(&mut tree, Vec::new(), t0);
        assert!(bg.is_open());
        bg.sync_at(&mut tree, Vec::new(), t0 + LINGER / 2);
        assert!(!tree.is_hidden(bg.indicator));
        bg.sync_at(&mut tree, Vec::new(), t0 + LINGER);
        assert!(!bg.is_open());
        assert!(tree.is_hidden(bg.indicator));
    }
}
