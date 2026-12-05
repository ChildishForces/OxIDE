//! The Git window's Console (D-428), IntelliJ's: each `git` command OxIDE
//! ran (`oxide_git::console`), when and where, and what git answered,
//! oldest first, newest at the bottom. It follows new commands while it's
//! scrolled to the end. A toolbar on its left clears it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use oxide_render::{Quad, Rect, ShapedLine, TextStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, Style};
use oxide_ui::kit::widgets::{IconBar, Panel, scroll_view};
use oxide_ui::kit::{AccessCx, DrawCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

const LINE: f32 = 18.0;
const PAD: f32 = 8.0;

/// What a line of the console is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// The time, folder and command.
    Command,
    Output,
    /// Output of a command that failed.
    Error,
}

/// The console's lines.
pub struct ConsoleView {
    lines: Vec<(Kind, String)>,
    /// The console generation shown.
    generation: u64,
    /// Lines shaped at a scale (by index; dropped when the lines change).
    /// Lines wider than the view are cut at its edge.
    shaped: Vec<Option<(f32, ShapedLine)>>,
}

/// `at` as the local time of day, `HH:MM:SS.mmm` (IntelliJ's console),
/// from seconds since the epoch and the zone's offset (seconds east).
pub fn clock(at: SystemTime, offset: i64) -> String {
    let d = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64 + offset;
    let day = secs.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        day / 3600,
        day % 3600 / 60,
        day % 60,
        d.subsec_millis()
    )
}

/// The lines for `entries`: a command line, then its output.
fn lines_of(entries: &[oxide_git::console::Entry], offset: i64) -> Vec<(Kind, String)> {
    let mut out = Vec::new();
    for e in entries {
        let dir = e.dir.file_name().map_or_else(
            || e.dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        out.push((
            Kind::Command,
            format!("{}: [{dir}] {}", clock(e.at, offset), e.command),
        ));
        let kind = if e.ok { Kind::Output } else { Kind::Error };
        for l in e.output.lines() {
            out.push((kind, l.to_string()));
        }
    }
    out
}

impl ConsoleView {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            generation: u64::MAX,
            shaped: Vec::new(),
        }
    }

    /// Catch up with the console; whether there was anything new.
    pub fn update(&mut self, offset: i64) -> bool {
        let g = oxide_git::console::generation();
        if g == self.generation {
            return false;
        }
        self.generation = g;
        self.lines = lines_of(&oxide_git::console::entries(), offset);
        self.shaped = vec![None; self.lines.len()];
        true
    }

    fn style() -> TextStyle {
        TextStyle {
            family: theme::MONO_FONT.into(),
            size: 12.0,
            line_height: 1.3,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        }
    }
}

impl Default for ConsoleView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ConsoleView {
    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.lines.len()];
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, self.lines.len() as f32 * LINE + 2.0 * PAD)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.lines.is_empty() {
            let l = cx.text.shape_line(
                "Git commands OxIDE runs show here",
                &[],
                theme::TEXT_MUTED.get(),
                &oxide_ui::kit::widgets::ui_style(theme::UI_FONT_SIZE),
                s,
            );
            cx.text.paint_line(cx.scene, &l, (b.x + PAD, b.y + PAD));
            return;
        }
        // Only the lines in view: the clip is the scroll view's.
        let clip = cx.scene.current_clip();
        let first = (((clip.y - b.y - PAD) / LINE).floor().max(0.0)) as usize;
        let last = (((clip.y + clip.h - b.y - PAD) / LINE).ceil().max(0.0)) as usize;
        let style = Self::style();
        for i in first..last.min(self.lines.len()) {
            let (kind, text) = &self.lines[i];
            if self.shaped[i].as_ref().is_none_or(|(sc, _)| *sc != s) {
                let color = match kind {
                    Kind::Command => theme::UI_TEXT,
                    Kind::Output => theme::UI_TEXT_SECONDARY,
                    Kind::Error => theme::ERROR_TEXT,
                }
                .get();
                let l = cx.text.shape_line(text, &[], color, &style, s);
                self.shaped[i] = Some((s, l));
            }
            let y = b.y + PAD + i as f32 * LINE;
            // A hairline above each command but the first.
            if *kind == Kind::Command && i > 0 {
                cx.scene.quad(Quad::fill(
                    Rect::new(
                        b.x + PAD,
                        (y * s).round() / s - 1.0 / s,
                        b.w - 2.0 * PAD,
                        1.0 / s,
                    ),
                    theme::LINE.get(),
                ));
            }
            let line = &self.shaped[i].as_ref().unwrap().1;
            let ty = ((y + (LINE - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, line, (b.x + PAD, ty));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Log);
        cx.node.set_label("Git console");
    }

    oxide_ui::impl_as_any!();
}

/// The Console page: a toolbar (Clear) beside the console in a scroll
/// view. Returns the page and the console view.
pub fn page(tree: &mut WidgetTree, cleared: Rc<RefCell<bool>>) -> (WidgetId, WidgetId, WidgetId) {
    let page = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Row,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    let c = cleared.clone();
    let bar_box = crate::log::toolbar_box(tree, page);
    tree.add_child(
        bar_box,
        IconBar::new(vec![(
            oxide_ui::icons::general_delete().clone(),
            "Clear All".into(),
        )])
        .vertical()
        .small_hover()
        .on_click(move |_, _| *c.borrow_mut() = true),
    );
    crate::build::hairline(tree, page, true);
    let (scroll, doc) = scroll_view(
        tree,
        page,
        Style {
            flex_grow: 1.0,
            ..Default::default()
        },
    );
    let view = tree.add_child(doc, ConsoleView::new());
    (page, view, scroll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A command's line has its time of day, its folder and the command;
    /// its output follows, in the error colour when it failed.
    #[test]
    fn commands_and_their_output_make_lines() {
        let at = UNIX_EPOCH + Duration::from_millis(3_723_045);
        assert_eq!(clock(at, 0), "01:02:03.045");
        assert_eq!(clock(at, 3600), "02:02:03.045");
        let entries = vec![oxide_git::console::Entry {
            at,
            dir: "/home/me/repo".into(),
            command: "git push".into(),
            output: "rejected\nhint: pull first".into(),
            ok: false,
        }];
        let l = lines_of(&entries, 0);
        assert_eq!(
            l[0],
            (Kind::Command, "01:02:03.045: [repo] git push".into())
        );
        assert_eq!(l[1], (Kind::Error, "rejected".into()));
        assert_eq!(l.len(), 3);
    }
}
