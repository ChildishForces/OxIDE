//! IDE Internal Errors (S21, D-1798400679), IntelliJ's: opened from the status
//! bar's error count. On the left the errors recorded (panics, `logs`), one
//! that repeats once with how often, the last to happen first; on the right
//! the selected one's message, place, times and whole backtrace, to scroll,
//! select and copy from. Report… opens a GitHub issue with it (D-931), Copy
//! copies it, Clear All forgets them.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use oxide_editor::{EditorView, LineStyles};
use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{
    Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Dialog, Label, ListView, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree, actions};
use oxide_ui::theme;

use crate::logs::{ErrorGroup, InternalError, groups};

/// What the dialog asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorsAsk {
    Report(InternalError),
    Copy(InternalError),
    ClearAll,
    Close,
}

/// The selected error's widgets.
#[derive(Clone, Copy)]
struct Details {
    message: WidgetId,
    place: WidgetId,
    times: WidgetId,
    trace: WidgetId,
    /// The frames around the list and the trace, for their focus borders.
    frames: [WidgetId; 2],
}

pub struct ErrorsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    errors: Rc<Vec<ErrorGroup>>,
    selected: Rc<Cell<usize>>,
    shown: Option<usize>,
    details: Option<Details>,
}

const REPORT: usize = 0;
const COPY: usize = 1;
const CLEAR_ALL: usize = 2;
const CLOSE: usize = 3;

/// The list's width, and the content's size: this big where the window has
/// the room, no smaller than the second.
const LIST_WIDTH: f32 = 270.0;
const SIZE: (f32, f32) = (920.0, 460.0);
const SMALLEST: (f32, f32) = (520.0, 200.0);
/// What the dialog's own padding, title and buttons (and some room around
/// it) take of the window.
const AROUND: (f32, f32) = (88.0, 190.0);
/// A message longer than this is cut over the backtrace, and whole in it.
const MESSAGE_CHARS: usize = 240;

/// Room for a focus frame's border at its widest: what's in it draws
/// clear of it.
const FRAME: Rect<LengthPercentage> = Rect {
    left: LengthPercentage::length(2.0),
    right: LengthPercentage::length(2.0),
    top: LengthPercentage::length(2.0),
    bottom: LengthPercentage::length(2.0),
};

/// "2026-12-16 07:58:59.201" to the minute.
fn minute(time: &str) -> &str {
    time.get(..16).unwrap_or(time)
}

/// How often: nothing for an error that happened once.
fn times(count: usize) -> String {
    if count == 1 {
        String::new()
    } else {
        format!(" · {count} times")
    }
}

/// A row's second line: the file and line, how often, and the last day.
fn row_detail(g: &ErrorGroup) -> String {
    let file = g.latest.place().rsplit(['/', '\\']).next().unwrap_or("");
    // Its line without the column.
    let file = match file.rsplit_once(':') {
        Some((f, _)) if f.contains(':') => f,
        _ => file,
    };
    let day = g.latest.time.get(..10).unwrap_or(&g.latest.time);
    format!("{file}{} · {day}", times(g.count))
}

/// The thread and when it happened.
fn when(g: &ErrorGroup) -> String {
    let last = minute(&g.latest.time);
    let thread = &g.latest.thread;
    if g.count == 1 {
        format!("Thread {thread} · {last}")
    } else {
        format!(
            "Thread {thread}{} · first {}, last {last}",
            times(g.count),
            minute(&g.first)
        )
    }
}

/// The message over the backtrace, cut if it's very long.
fn short_message(message: &str) -> String {
    match message.char_indices().nth(MESSAGE_CHARS) {
        Some((at, _)) => format!("{}…", message[..at].trim_end()),
        None => message.to_string(),
    }
}

/// The text to scroll: the whole backtrace, after the whole message where
/// it was cut above.
fn trace_text(e: &InternalError) -> String {
    let trace = e.backtrace.trim_end();
    if short_message(&e.message) == e.message {
        trace.to_string()
    } else {
        format!("{}\n\n{trace}", e.message)
    }
}

/// A backtrace's colors: OxIDE's own functions stand out, the runtime's and
/// the libraries' are quieter, and the files under them quieter still.
struct TraceStyles;

/// What a line of a backtrace is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TraceLine {
    Own,
    Library,
    File,
    Other,
}

fn trace_line(line: &str) -> TraceLine {
    let t = line.trim_start();
    if t.starts_with("at ") && line.starts_with(' ') {
        return TraceLine::File;
    }
    let Some((n, name)) = t.split_once(": ") else {
        return TraceLine::Other;
    };
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return TraceLine::Other;
    }
    // `<oxide_x::Y as Trait>::f` is ours; `run::<oxide_x::Y>` isn't.
    let name = name.trim_start_matches(['<', '&']);
    let name = name.strip_prefix("mut ").unwrap_or(name);
    if name.starts_with("oxide_") {
        TraceLine::Own
    } else {
        TraceLine::Library
    }
}

impl LineStyles for TraceStyles {
    fn line_styles(
        &self,
        rope: &ropey::Rope,
        rows: Range<usize>,
    ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
        rows.map(|row| {
            if row >= rope.len_lines() {
                return Vec::new();
            }
            let line = rope.line(row).to_string();
            let line = line.trim_end_matches(['\n', '\r']);
            let color = match trace_line(line) {
                TraceLine::Own | TraceLine::Other => theme::TEXT,
                TraceLine::Library => theme::UI_TEXT_SECONDARY,
                TraceLine::File => theme::UI_TEXT_MUTED,
            };
            vec![(0..line.len(), color.get().into())]
        })
        .collect()
    }
}

/// A column or row filling what's left of its parent.
fn filling(flex_direction: FlexDirection, gap: f32) -> Style {
    Style {
        flex_direction,
        flex_grow: 1.0,
        flex_basis: Dimension::length(0.0),
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

impl ErrorsDialog {
    pub fn show(tree: &mut WidgetTree, errors: Vec<InternalError>) -> Self {
        let errors = Rc::new(groups(errors));
        let selected: Rc<Cell<usize>> = Rc::default();
        let window = tree.root().map(|r| tree.frame(r)).unwrap_or_default();
        let size = (
            (window.w - AROUND.0).clamp(SMALLEST.0, SIZE.0).round(),
            (window.h - AROUND.1).clamp(SMALLEST.1, SIZE.1).round(),
        );
        let made: Rc<Cell<Option<(WidgetId, Details)>>> = Rc::default();
        let (e1, s1, m1) = (errors.clone(), selected.clone(), made.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            "IDE Internal Errors",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                m1.set(Some(build(tree, body, size, e1, s1)));
            })),
            &["Report…", "Copy", "Clear All", "Close"],
            REPORT,
            CLOSE,
        );
        let details = made.get().map(|(list, d)| {
            Dialog::set_stops(tree, overlay, vec![list, d.trace]);
            // ⌘C in the list copies the error, as the button does.
            let c = choice.clone();
            if let Some(l) = tree.get_mut::<ListView>(list) {
                l.set_on_actions(vec![actions::COPY], move |_, _, _| c.set(Some(COPY)));
            }
            d
        });
        let mut me = Self {
            overlay,
            choice,
            errors,
            selected,
            shown: None,
            details,
        };
        me.show_focus(tree);
        me.show_details(tree);
        me
    }

    /// The frame around what has the focus shows it.
    fn show_focus(&self, tree: &mut WidgetTree) {
        let focused = tree.focused();
        for frame in self.details.iter().flat_map(|d| d.frames) {
            let on = focused.is_some_and(|f| tree.is_descendant_or_self(f, frame));
            if tree
                .get_mut_quiet::<Panel>(frame)
                .is_some_and(|p| p.set_focus_shown(on))
            {
                let r = tree.frame(frame);
                tree.invalidate(r);
            }
        }
    }

    /// The selected error's details, when the selection moved.
    fn show_details(&mut self, tree: &mut WidgetTree) {
        let i = self.selected.get();
        if self.shown == Some(i) {
            return;
        }
        let (Some(d), Some(g)) = (self.details, self.errors.get(i)) else {
            return;
        };
        for (id, text) in [
            (d.message, short_message(&g.latest.message)),
            (d.place, g.latest.place().to_string()),
            (d.times, when(g)),
        ] {
            if let Some(l) = tree.get_mut::<Label>(id) {
                l.set_text(text);
            }
        }
        if let Some(e) = tree.get_mut::<EditorView>(d.trace) {
            let len = e.buffer.len_chars();
            e.apply_edits_keeping_caret(vec![(0..len, trace_text(&g.latest))]);
            e.buffer.mark_saved();
            // From its start, whatever was scrolled to or selected before.
            e.buffer.set_caret(0, false);
            e.set_scroll_y(0.0);
        }
        self.shown = Some(i);
        tree.set_needs_layout();
    }

    /// Each frame: what's asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<ErrorsAsk> {
        self.show_focus(tree);
        self.show_details(tree);
        let c = self.choice.take()?;
        let e = self
            .errors
            .get(self.selected.get())
            .map(|g| g.latest.clone());
        let ask = match (c, e) {
            (REPORT, Some(e)) => ErrorsAsk::Report(e),
            (COPY, Some(e)) => ErrorsAsk::Copy(e),
            (CLEAR_ALL, _) => ErrorsAsk::ClearAll,
            (CLOSE, _) => ErrorsAsk::Close,
            _ => return None,
        };
        if !matches!(ask, ErrorsAsk::Copy(_)) {
            tree.close_overlay(self.overlay);
        }
        Some(ask)
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }

    #[cfg(test)]
    pub fn select_for_tests(&self, i: usize) {
        self.selected.set(i);
    }
}

/// The dialog's content, `size` big: the list and the details beside it.
fn build(
    tree: &mut WidgetTree,
    body: WidgetId,
    size: (f32, f32),
    errors: Rc<Vec<ErrorGroup>>,
    selected: Rc<Cell<usize>>,
) -> (WidgetId, Details) {
    let content = tree.add_child(
        body,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            size: Size {
                width: Dimension::length(size.0),
                height: Dimension::length(size.1),
            },
            gap: Size {
                width: LengthPercentage::length(16.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    let frame = tree.add_child(
        content,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(LIST_WIDTH),
                height: Dimension::percent(1.0),
            },
            padding: FRAME,
            ..Default::default()
        })
        .focus_frame(),
    );
    let (rows, under) = (errors.clone(), errors.clone());
    let any = !errors.is_empty();
    let mut list = ListView::new(errors.len(), move |i| {
        rows.get(i)
            .map(|g| g.latest.summary().to_string())
            .unwrap_or_default()
    })
    .details(move |i| under.get(i).map(row_detail).unwrap_or_default())
    .labeled("Internal errors")
    .on_select(move |_, i| selected.set(i));
    list.selected = any.then_some(0);
    let list = tree.add_child(frame, list);
    tree.set_focus(Some(list));

    let side = tree.add_child(content, Panel::new(filling(FlexDirection::Column, 4.0)));
    let message = tree.add_child(
        side,
        Label::new("")
            .size(13.0)
            .bold()
            .color(theme::UI_TEXT)
            .wrap(f32::INFINITY),
    );
    let place = tree.add_child(
        side,
        Label::new("")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY)
            .wrap(f32::INFINITY),
    );
    let when = tree.add_child(
        side,
        Label::new("")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY)
            .wrap(f32::INFINITY),
    );
    let mut st = filling(FlexDirection::Column, 0.0);
    st.margin = Rect {
        left: LengthPercentageAuto::length(0.0),
        right: LengthPercentageAuto::length(0.0),
        top: LengthPercentageAuto::length(8.0),
        bottom: LengthPercentageAuto::length(0.0),
    };
    st.padding = FRAME;
    let well = tree.add_child(side, Panel::new(st).focus_frame());
    let trace = crate::run::console_editor(tree, well, Rc::new(TraceStyles));
    (
        list,
        Details {
            message,
            place,
            times: when,
            trace,
            frames: [frame, well],
        },
    )
}

/// Help ▸ Special Files and Folders… (S21): what OxIDE keeps where.
/// Open shows the selected one in the file manager (Enter or a
/// double-click too), Copy Path copies it.
pub struct FilesDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    files: Rc<Vec<(&'static str, std::path::PathBuf)>>,
    selected: Rc<Cell<usize>>,
    activated: Rc<Cell<bool>>,
}

/// What it asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesAsk {
    Reveal(std::path::PathBuf),
    Copy(std::path::PathBuf),
    Close,
}

impl FilesDialog {
    pub fn show(tree: &mut WidgetTree, files: Vec<(&'static str, std::path::PathBuf)>) -> Self {
        let files = Rc::new(files);
        let selected: Rc<Cell<usize>> = Rc::default();
        let activated: Rc<Cell<bool>> = Rc::default();
        let (f1, s1, a1) = (files.clone(), selected.clone(), activated.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Special Files and Folders",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: Size {
                            width: Dimension::length(660.0),
                            height: Dimension::length(260.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (rows, sel, sel2, act) = (f1.clone(), s1.clone(), s1.clone(), a1.clone());
                let id = tree.add_child(
                    frame,
                    ListView::new(f1.len(), move |i| {
                        rows.get(i)
                            .map(|(n, p)| format!("{n}    {}", p.display()))
                            .unwrap_or_default()
                    })
                    .labeled("Special files and folders")
                    .on_select(move |_, i| sel.set(i))
                    .on_activate(move |_, i| {
                        sel2.set(i);
                        act.set(true);
                    }),
                );
                if let Some(v) = tree.get_mut::<ListView>(id) {
                    v.selected = (!f1.is_empty()).then_some(0);
                }
                tree.set_focus(Some(id));
            })),
            &["Open", "Copy Path", "Close"],
            0,
            2,
        );
        Self {
            overlay,
            choice,
            files,
            selected,
            activated,
        }
    }

    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<FilesAsk> {
        let path = self.files.get(self.selected.get()).map(|(_, p)| p.clone());
        let c = if self.activated.take() {
            Some(0)
        } else {
            self.choice.take()
        }?;
        Some(match (c, path) {
            (0, Some(p)) => FilesAsk::Reveal(p),
            (1, Some(p)) => FilesAsk::Copy(p),
            _ => {
                tree.close_overlay(self.overlay);
                FilesAsk::Close
            }
        })
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(msg: &str) -> InternalError {
        InternalError {
            file: "/e".into(),
            time: "2026-12-03 10:00:00.000".into(),
            thread: "worker".into(),
            message: msg.into(),
            location: "src/a.rs:1:2".into(),
            backtrace: (0..100).map(|i| format!("{i}: f\n")).collect(),
        }
    }

    /// The dialog over a window, laid out.
    fn shown(errors: Vec<InternalError>) -> (WidgetTree, ErrorsDialog, oxide_render::TextSystem) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let dlg = ErrorsDialog::show(&mut tree, errors);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        (tree, dlg, text)
    }

    #[test]
    fn lists_reports_and_clears() {
        let two = || vec![err("first"), err("second"), err("second")];
        let (mut tree, mut dlg, _) = shown(two());
        // The last to happen is first, and selected; its repeat isn't
        // another.
        assert_eq!(dlg.errors.len(), 2);
        dlg.press_for_tests(COPY);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Copy(err("second"))));
        assert!(tree.is_overlay(dlg.overlay), "still open");
        // ⌘C in the list copies it too; ↓ goes to the next.
        tree.perform_action(&actions::COPY);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Copy(err("second"))));
        tree.perform_action(&actions::MOVE_DOWN);
        dlg.press_for_tests(REPORT);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Report(err("first"))));
        assert!(!tree.is_overlay(dlg.overlay));
        let (mut tree, mut dlg, _) = shown(two());
        dlg.press_for_tests(CLEAR_ALL);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::ClearAll));
        let (mut tree, mut dlg, _) = shown(two());
        tree.perform_action(&actions::CANCEL);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Close));
    }

    /// The whole backtrace is there, scrolls, takes the keys by Tab, and
    /// starts from its top for each error; Escape in it still closes.
    #[test]
    fn the_backtrace_scrolls() {
        let (mut tree, mut dlg, mut text) = shown(vec![err("first"), err("second")]);
        let d = dlg.details.unwrap();
        let trace = |t: &mut WidgetTree| {
            let e = t.get_mut_quiet::<EditorView>(d.trace).unwrap();
            (e.buffer.text(), e.max_scroll_y(), e.visible_lines().start)
        };
        let (all, room, top) = trace(&mut tree);
        assert_eq!(all.lines().count(), 100, "none left out");
        assert!(room > 0.0 && top == 0, "{room}, {top}");
        tree.perform_action(&actions::INSERT_TAB);
        assert_eq!(tree.focused(), Some(d.trace));
        tree.perform_action(&actions::MOVE_TO_END_OF_DOCUMENT);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(trace(&mut tree).2 > 0, "scrolled");
        dlg.select_for_tests(1);
        assert_eq!(dlg.sync(&mut tree), None);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert_eq!(trace(&mut tree).2, 0);
        assert_eq!(
            tree.get_mut_quiet::<Label>(d.message).unwrap().text(),
            "first"
        );
        tree.perform_action(&actions::CANCEL);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Close));
    }

    #[test]
    fn what_the_rows_and_the_trace_say() {
        let mut g = ErrorGroup {
            latest: err("boom"),
            first: "2026-12-01 09:30:00.000".into(),
            count: 3,
        };
        assert_eq!(row_detail(&g), "a.rs:1 · 3 times · 2026-12-03");
        assert_eq!(
            when(&g),
            "Thread worker · 3 times · first 2026-12-01 09:30, last 2026-12-03 10:00"
        );
        g.count = 1;
        assert_eq!(row_detail(&g), "a.rs:1 · 2026-12-03");
        assert_eq!(when(&g), "Thread worker · 2026-12-03 10:00");
        for (line, is) in [
            (
                "   8: <oxide_workbench::Workbench>::all_docs",
                TraceLine::Own,
            ),
            ("  10: <&mut oxide_a::B as C>::call", TraceLine::Own),
            (
                "   1: std::run::<oxide_workbench::f, ()>",
                TraceLine::Library,
            ),
            ("             at /src/a.rs:1:2", TraceLine::File),
            ("oxide_x: said", TraceLine::Other),
        ] {
            assert_eq!(trace_line(line), is, "{line}");
        }
        // A very long message is cut above, and whole in the trace.
        let long = err(&"word ".repeat(100));
        assert!(short_message(&long.message).ends_with("word…"));
        assert!(trace_text(&long).starts_with(&long.message));
        assert!(trace_text(&err("boom")).starts_with("0: f"));
    }

    #[test]
    fn special_files_copy_and_close() {
        let (mut tree, _, _) = shown(Vec::new());
        let mut f = FilesDialog::show(&mut tree, vec![("Logs", "/d/logs".into())]);
        f.press_for_tests(1);
        assert_eq!(f.sync(&mut tree), Some(FilesAsk::Copy("/d/logs".into())));
        f.press_for_tests(2);
        assert_eq!(f.sync(&mut tree), Some(FilesAsk::Close));
    }
}
