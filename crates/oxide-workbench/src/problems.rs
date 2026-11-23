//! The Problems tool window (⌘6, D-104), IntelliJ's "File" tab: the active
//! file's errors and warnings from its language server, errors first,
//! then by line. Each row: a severity badge, the message, and where.
//! Enter or a double-click goes there.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_lsp::{Diagnostic, Severity};
use oxide_render::{Color, SpanStyle};
use oxide_ui::kit::widgets::{ListView, StyledRow};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::{Anchor, ToolWindow};

const ERROR: Color = Color::hex(0xdb5c5c);
const WARNING: Color = Color::hex(0xd9a343);

#[derive(Clone, Debug)]
enum Row {
    File {
        rel: String,
        count: usize,
    },
    Problem {
        error: bool,
        message: String,
        path: PathBuf,
        line: u32,
        col: u32,
    },
    Empty,
}

#[derive(Default)]
pub struct Problems {
    rows: Rc<RefCell<Vec<Row>>>,
    list: Rc<Cell<Option<WidgetId>>>,
    /// What's shown: (file, diagnostics generation).
    shown: Option<(Option<PathBuf>, u64)>,
}

impl Problems {
    /// The Problems tool window (bottom, ⌘6).
    pub fn tool_window(&self) -> ToolWindow {
        let (rows, list) = (self.rows.clone(), self.list.clone());
        ToolWindow {
            controls: crate::Controls::default(),
            id: "problems".into(),
            title: "Problems".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_problems().clone()),
            stripe_label: "!".into(),
            keys: Some("cmd+6".into()),
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let (r, a, handle) = (rows.clone(), rows.clone(), wb.clone());
                let n = r.borrow().len();
                let view = ListView::styled(n, move |i| style(r.borrow().get(i)))
                    .on_activate(move |_, i| {
                        if let Some(Row::Problem {
                            path, line, col, ..
                        }) = a.borrow().get(i)
                        {
                            handle.open_at(path.clone(), (*line, *col));
                        }
                    })
                    .labeled("Problems");
                let id = tree.add(view);
                list.set(Some(id));
                id
            }),
        }
    }

    /// Show `file`'s problems if they (or the file) changed since last
    /// time. `generation` changes whenever any diagnostics arrive.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        file: Option<&Path>,
        diagnostics: &[Diagnostic],
        generation: u64,
        root: &Path,
    ) {
        let key = (file.map(Path::to_path_buf), generation);
        if self.shown.as_ref() == Some(&key) {
            return;
        }
        self.shown = Some(key);
        let rows = rows_for(file, diagnostics, root);
        let n = rows.len();
        *self.rows.borrow_mut() = rows;
        if let Some(id) = self.list.get()
            && let Some(list) = tree.get_mut::<ListView>(id)
        {
            list.set_rows(n);
        }
    }
}

fn rows_for(file: Option<&Path>, diagnostics: &[Diagnostic], root: &Path) -> Vec<Row> {
    let Some(file) = file else {
        return vec![Row::Empty];
    };
    let mut shown: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error | Severity::Warning))
        .collect();
    shown.sort_by_key(|d| {
        (
            d.severity != Severity::Error,
            d.range.start.line,
            d.range.start.character,
        )
    });
    let rel = file
        .strip_prefix(root)
        .unwrap_or(file)
        .display()
        .to_string();
    let mut rows = vec![Row::File {
        rel,
        count: shown.len(),
    }];
    if shown.is_empty() {
        rows.push(Row::Empty);
    }
    for d in shown {
        rows.push(Row::Problem {
            error: d.severity == Severity::Error,
            // The first line: rust-analyzer adds notes below it.
            message: d.message.lines().next().unwrap_or("").to_string(),
            path: file.to_path_buf(),
            line: d.range.start.line,
            col: d.range.start.character,
        });
    }
    rows
}

fn style(row: Option<&Row>) -> StyledRow {
    let plain = |color| SpanStyle {
        color,
        ..SpanStyle::default()
    };
    match row {
        None => StyledRow::default(),
        Some(Row::Empty) => StyledRow {
            text: "No problems".into(),
            spans: vec![(0..11, plain(theme::TEXT_MUTED))],
            indent: 24.0,
        },
        Some(Row::File { rel, count }) => {
            let tail = format!("  {count} problem{}", if *count == 1 { "" } else { "s" });
            let text = format!("{rel}{tail}");
            StyledRow {
                spans: vec![
                    (0..rel.len(), plain(theme::TEXT)),
                    (rel.len()..text.len(), plain(theme::TEXT_MUTED)),
                ],
                text,
                indent: 0.0,
            }
        }
        Some(Row::Problem {
            error,
            message,
            line,
            col,
            ..
        }) => {
            let mark = if *error { "●  " } else { "▲  " };
            let at = format!("  :{}:{}", line + 1, col + 1);
            let text = format!("{mark}{message}{at}");
            let (a, b) = (mark.len(), mark.len() + message.len());
            StyledRow {
                spans: vec![
                    (0..a, plain(if *error { ERROR } else { WARNING })),
                    (a..b, plain(theme::TEXT)),
                    (b..text.len(), plain(theme::TEXT_MUTED)),
                ],
                text,
                indent: 12.0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::{Position, Range};

    fn diag(line: u32, severity: Severity, message: &str) -> Diagnostic {
        let p = Position { line, character: 4 };
        Diagnostic {
            range: Range { start: p, end: p },
            severity,
            message: message.into(),
            code: None,
            source: None,
        }
    }

    #[test]
    fn errors_first_then_by_line_hints_left_out() {
        let ds = vec![
            diag(9, Severity::Warning, "unused variable"),
            diag(20, Severity::Error, "mismatched types\nexpected u32"),
            diag(3, Severity::Error, "cannot find value"),
            diag(1, Severity::Hint, "consider"),
        ];
        let rows = rows_for(Some(Path::new("/r/src/a.rs")), &ds, Path::new("/r"));
        let text: Vec<String> = rows.iter().map(|r| style(Some(r)).text).collect();
        assert_eq!(
            text,
            [
                "src/a.rs  3 problems",
                "●  cannot find value  :4:5",
                "●  mismatched types  :21:5",
                "▲  unused variable  :10:5",
            ]
        );
        let none = rows_for(Some(Path::new("/r/b.rs")), &[], Path::new("/r"));
        assert_eq!(style(none.get(1)).text, "No problems");
    }
}
