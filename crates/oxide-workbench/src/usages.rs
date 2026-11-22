//! Find Usages (⌥F7, D-099): the language server's references in the Find
//! tool window, grouped by file like IntelliJ's: a title row, then each
//! file with its count, then its usages (line number and the code, the
//! usage in bold). Enter or a double-click opens one.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Color, SpanStyle};
use oxide_ui::kit::widgets::{ListView, StyledRow};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::{Anchor, ToolWindow};

/// The tool window's id (`toolwindow.find`).
pub const ID: &str = "find";

/// One usage: file, LSP position (line, UTF-16 columns of its start and
/// end on that line).
#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub path: PathBuf,
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug)]
enum Row {
    Title {
        /// "Usages of ", "Find in Files: "…
        head: String,
        name: String,
        count: usize,
    },
    File {
        rel: String,
        count: usize,
    },
    Usage {
        usage: Usage,
        code: String,
        hit: Range<usize>,
    },
}

#[derive(Default)]
pub struct Usages {
    rows: Rc<RefCell<Vec<Row>>>,
    list: Rc<Cell<Option<WidgetId>>>,
}

impl Usages {
    pub fn action() -> Action {
        Action(format!("toolwindow.{ID}").into())
    }

    /// The Find tool window (bottom, ⌘3 as in IntelliJ).
    pub fn tool_window(&self) -> ToolWindow {
        let (rows, list) = (self.rows.clone(), self.list.clone());
        ToolWindow {
            id: ID.into(),
            title: "Find".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_find().clone()),
            stripe_label: "F".into(),
            keys: Some("cmd+3".into()),
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let (r, a, handle) = (rows.clone(), rows.clone(), wb.clone());
                let view = ListView::styled(0, move |i| style(r.borrow().get(i)))
                    .on_activate(move |_, i| {
                        if let Some(Row::Usage { usage, .. }) = a.borrow().get(i) {
                            handle.open_at(usage.path.clone(), (usage.line, usage.start));
                        }
                    })
                    .labeled("Usages");
                let id = tree.add(view);
                list.set(Some(id));
                id
            }),
        }
    }

    /// Show `usages` of `name` (sorted as they should appear). `text_of`
    /// gives a file's text (an open editor's, else the disk's).
    pub fn show(
        &self,
        tree: &mut WidgetTree,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
    ) {
        self.show_titled(tree, "Usages of ", name, usages, root, text_of);
    }

    /// [`show`](Self::show) under another title (`head` then `name`): Find
    /// in Files' results (D-116).
    pub fn show_titled(
        &self,
        tree: &mut WidgetTree,
        head: &str,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
    ) {
        let mut rows = vec![Row::Title {
            head: head.to_string(),
            name: name.to_string(),
            count: usages.len(),
        }];
        let mut i = 0;
        while i < usages.len() {
            let path = usages[i].path.clone();
            let n = usages[i..].iter().take_while(|u| u.path == path).count();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            rows.push(Row::File { rel, count: n });
            let text = text_of(&path).unwrap_or_default();
            for u in &usages[i..i + n] {
                let line = text.lines().nth(u.line as usize).unwrap_or("");
                let (code, hit) = trimmed(line, u.start, u.end);
                rows.push(Row::Usage {
                    usage: u.clone(),
                    code,
                    hit,
                });
            }
            i += n;
        }
        let first_usage = rows.iter().position(|r| matches!(r, Row::Usage { .. }));
        let n = rows.len();
        *self.rows.borrow_mut() = rows;
        if let Some(id) = self.list.get()
            && let Some(list) = tree.get_mut::<ListView>(id)
        {
            list.set_rows(n);
            list.selected = first_usage;
        }
    }

    /// The list, to focus.
    pub fn list(&self) -> Option<WidgetId> {
        self.list.get()
    }
}

/// `line` without its indentation, and the usage's bytes in what's left
/// (from UTF-16 columns).
fn trimmed(line: &str, start: u32, end: u32) -> (String, Range<usize>) {
    let byte = |col: u32| {
        let mut n = 0;
        for (b, c) in line.char_indices() {
            if n >= col {
                return b;
            }
            n += c.len_utf16() as u32;
        }
        line.len()
    };
    let indent = line.len() - line.trim_start().len();
    let code = line.trim().to_string();
    let a = byte(start).saturating_sub(indent).min(code.len());
    let b = byte(end).saturating_sub(indent).clamp(a, code.len());
    (code, a..b)
}

fn style(row: Option<&Row>) -> StyledRow {
    let muted = SpanStyle {
        color: theme::TEXT_MUTED,
        ..SpanStyle::default()
    };
    let text = SpanStyle {
        color: theme::TEXT,
        ..SpanStyle::default()
    };
    match row {
        None => StyledRow::default(),
        Some(Row::Title { head, name, count }) => {
            let head = head.as_str();
            let tail = format!(
                "  {count} {}",
                if *count == 1 { "result" } else { "results" }
            );
            let t = format!("{head}{name}{tail}");
            let n = head.len() + name.len();
            StyledRow {
                spans: vec![
                    (0..head.len(), text),
                    (head.len()..n, SpanStyle { bold: true, ..text }),
                    (n..t.len(), muted),
                ],
                text: t,
                indent: 0.0,
            }
        }
        Some(Row::File { rel, count }) => {
            let t = format!("{rel}  {count}");
            StyledRow {
                spans: vec![(0..rel.len(), text), (rel.len()..t.len(), muted)],
                text: t,
                indent: 12.0,
            }
        }
        Some(Row::Usage { usage, code, hit }) => {
            let num = format!("{:>4}  ", usage.line + 1);
            let t = format!("{num}{code}");
            let mono = |s: SpanStyle| SpanStyle {
                family: Some(theme::MONO_FONT),
                ..s
            };
            let at = num.len();
            StyledRow {
                spans: vec![
                    (0..at, mono(muted)),
                    (at..at + hit.start, mono(text)),
                    (
                        at + hit.start..at + hit.end,
                        mono(SpanStyle {
                            color: Color::hex(0xe8bf6a),
                            bold: true,
                            ..text
                        }),
                    ),
                    (at + hit.end..t.len(), mono(text)),
                ],
                text: t,
                indent: 24.0,
            }
        }
    }
}

/// The identifier around byte `at` of `line`, if any.
pub fn word_at(line: &str, at: usize) -> Option<String> {
    let is = |c: char| c.is_alphanumeric() || c == '_';
    let at = at.min(line.len());
    let start = line[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = line[at..]
        .char_indices()
        .find(|(_, c)| !is(*c))
        .map_or(line.len(), |(i, _)| at + i);
    (start < end).then(|| line[start..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_group_by_file_and_mark_the_usage() {
        let (code, hit) = trimmed("    let s = AppState::new();", 12, 20);
        assert_eq!(code, "let s = AppState::new();");
        assert_eq!(&code[hit], "AppState");
        assert_eq!(
            word_at("use crate::state::AppState;", 20).as_deref(),
            Some("AppState")
        );
        assert_eq!(word_at("a + b", 2), None);

        let u = |p: &str, line| Usage {
            path: PathBuf::from(p),
            line,
            start: 0,
            end: 1,
        };
        let usages = Usages::default();
        let mut tree = WidgetTree::new();
        let text = |_: &Path| Some("x\ny\nz".to_string());
        usages.show(
            &mut tree,
            "x",
            vec![u("/r/a.rs", 0), u("/r/a.rs", 2), u("/r/b.rs", 1)],
            Path::new("/r"),
            &text,
        );
        let rows = usages.rows.borrow();
        let kinds: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Title { count, .. } => format!("title {count}"),
                Row::File { rel, count } => format!("{rel} {count}"),
                Row::Usage { code, .. } => format!("  {code}"),
            })
            .collect();
        assert_eq!(kinds, ["title 3", "a.rs 2", "  x", "  z", "b.rs 1", "  y"]);
        assert_eq!(style(rows.get(2)).text, "   1  x");
    }
}
