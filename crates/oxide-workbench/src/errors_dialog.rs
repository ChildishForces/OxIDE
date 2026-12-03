//! IDE Internal Errors (S21), IntelliJ's: opened from the status bar's
//! error count. Each error recorded (a panic, `logs`) with its time,
//! thread and message; the selected one's place and backtrace below.
//! Report… opens a GitHub issue with it (D-931), Copy copies it, Clear
//! All forgets them.

use std::cell::Cell;
use std::rc::Rc;

use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{Dialog, ListView, Panel, Prose};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::logs::InternalError;

/// What the dialog asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorsAsk {
    Report(InternalError),
    Copy(InternalError),
    ClearAll,
    Close,
}

pub struct ErrorsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    errors: Rc<Vec<InternalError>>,
    selected: Rc<Cell<usize>>,
    shown: Option<usize>,
    details: Rc<Cell<Option<WidgetId>>>,
}

/// The lines of a backtrace shown: at most this many.
const BACKTRACE_LINES: usize = 40;

/// What's shown for `e`: where, the whole message, and the backtrace's
/// start.
pub fn details(e: &InternalError) -> String {
    let bt: Vec<&str> = e.backtrace.lines().take(BACKTRACE_LINES).collect();
    format!(
        "{}\n{} (thread {})\n\n{}",
        e.message,
        e.location,
        e.thread,
        bt.join("\n")
    )
}

impl ErrorsDialog {
    pub fn show(tree: &mut WidgetTree, errors: Vec<InternalError>) -> Self {
        let errors = Rc::new(errors);
        let selected: Rc<Cell<usize>> = Rc::new(Cell::new(errors.len().saturating_sub(1)));
        let details_id: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (e1, s1, d1) = (errors.clone(), selected.clone(), details_id.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            "IDE Internal Errors",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(640.0),
                            height: Dimension::length(150.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (rows, sel) = (e1.clone(), s1.clone());
                let id = tree.add_child(
                    frame,
                    ListView::new(e1.len(), move |i| {
                        rows.get(i)
                            .map(|e| format!("{}  ·  {}  ·  {}", e.time, e.thread, e.summary()))
                            .unwrap_or_default()
                    })
                    .labeled("Internal errors")
                    .on_select(move |_, i| sel.set(i)),
                );
                if let Some(v) = tree.get_mut::<ListView>(id) {
                    v.selected = (!e1.is_empty()).then(|| s1.get());
                }
                tree.set_focus(Some(id));
                let d = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(640.0),
                            height: Dimension::length(260.0),
                        },
                        overflow: oxide_ui::kit::taffy::Point {
                            x: oxide_ui::kit::taffy::Overflow::Hidden,
                            y: oxide_ui::kit::taffy::Overflow::Hidden,
                        },
                        ..Default::default()
                    }),
                );
                d1.set(Some(d));
            })),
            &["Report…", "Copy", "Clear All", "Close"],
            0,
            3,
        );
        let mut me = Self {
            overlay,
            choice,
            errors,
            selected,
            shown: None,
            details: details_id,
        };
        me.show_details(tree);
        me
    }

    /// The selected error's details, when the selection moved.
    fn show_details(&mut self, tree: &mut WidgetTree) {
        let i = self.selected.get();
        if self.shown == Some(i) {
            return;
        }
        let Some(d) = self.details.get() else { return };
        for c in tree.children(d).to_vec() {
            tree.remove(c);
        }
        if let Some(e) = self.errors.get(i) {
            tree.add_child(
                d,
                Prose::plain(&details(e))
                    .mono()
                    .size(11.0)
                    .max_width(640.0)
                    .color(oxide_ui::theme::UI_TEXT_SECONDARY),
            );
        }
        self.shown = Some(i);
        tree.set_needs_layout();
    }

    /// Each frame: what's asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<ErrorsAsk> {
        self.show_details(tree);
        let c = self.choice.take()?;
        let e = self.errors.get(self.selected.get()).cloned();
        let ask = match (c, e) {
            (0, Some(e)) => ErrorsAsk::Report(e),
            (1, Some(e)) => ErrorsAsk::Copy(e),
            (2, _) => ErrorsAsk::ClearAll,
            (3, _) => ErrorsAsk::Close,
            _ => return None,
        };
        if matches!(
            ask,
            ErrorsAsk::ClearAll | ErrorsAsk::Close | ErrorsAsk::Report(_)
        ) {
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
                        size: oxide_ui::kit::taffy::Size {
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

    #[test]
    fn lists_reports_and_clears() {
        let d = details(&err("boom"));
        assert!(d.starts_with("boom\nsrc/a.rs:1:2 (thread worker)\n\n0: f"));
        assert_eq!(d.lines().count(), 3 + BACKTRACE_LINES);
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut dlg = ErrorsDialog::show(&mut tree, vec![err("first"), err("second")]);
        // The newest is selected.
        dlg.press_for_tests(1);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Copy(err("second"))));
        dlg.select_for_tests(0);
        dlg.press_for_tests(0);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::Report(err("first"))));
        assert!(!tree.is_overlay(dlg.overlay));
        let mut dlg = ErrorsDialog::show(&mut tree, vec![err("x")]);
        dlg.press_for_tests(2);
        assert_eq!(dlg.sync(&mut tree), Some(ErrorsAsk::ClearAll));
        let mut f = FilesDialog::show(&mut tree, vec![("Logs", "/d/logs".into())]);
        f.press_for_tests(1);
        assert_eq!(f.sync(&mut tree), Some(FilesAsk::Copy("/d/logs".into())));
        f.press_for_tests(2);
        assert_eq!(f.sync(&mut tree), Some(FilesAsk::Close));
    }
}
