//! What a microphone hears, as it hears it (D-1798490788): a bar a moment,
//! as tall as it was loud, the newest at the right and all of them moving
//! left at a steady pace, with the time so far after them. Quiet is a row
//! of dots, which still move: it's listening.
//!
//! It reads loudness from [`Levels`] someone else fills (an audio thread),
//! redraws only its own bounds, 60 times a second while it's live, and
//! holds still, dimmed, once `finish`ed.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::Style;

use super::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme::{self, motion};

/// Loudness (RMS, 0 to 1) of each moment so far.
pub type Levels = Arc<Mutex<Vec<f32>>>;

const HEIGHT: f32 = 24.0;
/// A bar's width, and how far apart they are.
const BAR: f32 = 2.0;
const PITCH: f32 = 4.0;
/// Bars go fading over this much of the left end.
const FADE_W: f32 = 28.0;
/// Room for the time at the right.
const TIME_W: f32 = 40.0;
/// The bars run this far behind the clock, so a moment that comes a
/// little late is there by the time it's drawn.
const BEHIND: Duration = Duration::from_millis(80);

pub struct Waveform {
    levels: Levels,
    /// How long a moment is.
    every: Duration,
    since: Instant,
    /// Holding still since it was finished: how long it had run.
    finished: Option<Duration>,
    time: Option<(u64, f32, ShapedLine)>,
}

/// How tall a bar is (0 to 1) for a moment's loudness: from -52 dB (a
/// quiet room) to -8 dB (right at the microphone), curved so syllables
/// stand out from what's between them.
fn height(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-6).log10() + 52.0) / 44.0)
        .clamp(0.0, 1.0)
        .powf(1.5)
}

impl Waveform {
    /// Live from `since`, a moment every `every`.
    pub fn new(levels: Levels, every: Duration, since: Instant) -> Self {
        Self {
            levels,
            every,
            since,
            finished: None,
            time: None,
        }
    }

    /// Nothing more is coming: it holds still, dimmed. Through
    /// `tree.get_mut` (which repaints it).
    pub fn finish(&mut self) {
        let ran = self.since.elapsed();
        self.finished.get_or_insert(ran);
    }

    pub fn is_live(&self) -> bool {
        self.finished.is_none()
    }

    fn elapsed(&self) -> Duration {
        self.finished.unwrap_or_else(|| self.since.elapsed())
    }

    fn clock(secs: u64) -> String {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

impl Widget for Waveform {
    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            flex_basis: taffy::Dimension::length(0.0),
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(TIME_W),
                height: taffy::LengthPercentageAuto::length(HEIGHT),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (TIME_W, HEIGHT)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let ran = self.elapsed();
        let dim = if self.is_live() { 1.0 } else { 0.4 };
        let color = theme::UI_TEXT.get();
        let mid = b.y + b.h / 2.0;
        let right = b.x + (b.w - TIME_W).max(0.0);
        // Moment `i` begins at the right end once it's been heard, and has
        // moved a pitch left for each moment since.
        let now = ran.saturating_sub(BEHIND).as_secs_f32() / self.every.as_secs_f32();
        let newest = now.floor();
        let count = ((right - b.x) / PITCH).ceil() as i64 + 1;
        cx.scene
            .push_clip(Rect::new(b.x, b.y, (right - b.x).max(0.0), b.h));
        let levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        for k in 0..count {
            let i = newest as i64 - k;
            let x = right - (now - i as f32) * PITCH;
            if x + BAR < b.x {
                break;
            }
            let level = usize::try_from(i).ok().and_then(|i| levels.get(i));
            // Rising from a dot as it comes in.
            let age = (now - i as f32) * self.every.as_secs_f32();
            let rise = if motion::instant() {
                1.0
            } else {
                motion::EASE_RESPOND.at(age / motion::WAVEFORM_RISE.as_secs_f32())
            };
            let h = BAR + level.map_or(0.0, |l| height(*l)) * rise * (b.h - 2.0 - BAR);
            let fade = ((x - b.x) / FADE_W).clamp(0.0, 1.0);
            // Before it began: dots, fainter.
            let past = if level.is_some() { 1.0 } else { 0.35 };
            cx.scene.quad(
                Quad::fill(
                    Rect::new(x, mid - h / 2.0, BAR, h),
                    color.with_alpha(color.a * fade * past * dim),
                )
                .rounded(BAR / 2.0),
            );
        }
        drop(levels);
        cx.scene.pop_clip();
        let secs = ran.as_secs();
        if self.time.as_ref().is_none_or(|t| t.0 != secs || t.1 != s) {
            let line = cx.text.shape_line(
                &Self::clock(secs),
                &[],
                theme::TEXT_MUTED.get(),
                &ui_style(12.0),
                s,
            );
            self.time = Some((secs, s, line));
        }
        if let Some((_, _, line)) = &self.time {
            let at = (
                b.x + b.w - line.width / s - 4.0,
                b.y + (b.h - line.height / s) / 2.0,
            );
            cx.text.paint_line(cx.scene, line, at);
        }
        if self.is_live() {
            cx.set_needs_display_in_at(b, Instant::now() + motion::FRAME_60);
        }
    }

    fn theme_changed(&mut self) {
        self.time = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Status);
        cx.node.set_label(crate::i18n::tr(if self.is_live() {
            "Listening…"
        } else {
            "Transcribing what you said"
        }));
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use oxide_render::{Scene, TextSystem};

    #[test]
    fn louder_is_taller() {
        assert_eq!(height(0.0), 0.0);
        assert!(height(0.001) < 0.05, "a quiet room");
        assert!(height(0.03) > 0.25 && height(0.1) < 0.75, "speech");
        assert_eq!(height(0.5), 1.0);
        assert_eq!(Waveform::clock(67), "1:07");
    }

    /// The loud moments are tall bars, inside its bounds; it draws again
    /// by itself while it's live, and not once it's finished.
    #[test]
    fn bars_follow_what_is_heard() {
        let every = Duration::from_millis(50);
        let levels: Levels = Arc::new(Mutex::new(vec![0.0; 40]));
        levels.lock().unwrap()[20..30].fill(0.3);
        let since = Instant::now().checked_sub(every * 42).unwrap();
        let mut tree = WidgetTree::new();
        let mut text = TextSystem::new();
        let w = tree.add(Waveform::new(levels, every, since));
        tree.set_root(w);
        let mut draw = |tree: &mut WidgetTree| {
            tree.layout((240.0, HEIGHT), 2.0, &mut text);
            tree.invalidate_all();
            let mut scene = Scene::new(2.0);
            tree.paint(&mut scene, &mut text);
            scene.quads().map(|q| q.bounds).collect::<Vec<_>>()
        };
        let bars = draw(&mut tree);
        assert!((8..=11).contains(&bars.iter().filter(|r| r.h > 15.0).count()));
        assert!(bars.iter().all(|r| r.y >= 0.0 && r.y + r.h <= HEIGHT));
        assert!(tree.next_timer().is_some());
        tree.get_mut::<Waveform>(w).unwrap().finish();
        let mut still = WidgetTree::new();
        let mut done = Waveform::new(Levels::default(), every, since);
        done.finish();
        let w = still.add(done);
        still.set_root(w);
        draw(&mut still);
        assert!(still.next_timer().is_none());
    }
}
