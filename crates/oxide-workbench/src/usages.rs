//! Find Usages (⌥F7, D-099): the language server's references in the Find
//! tool window, grouped by file like IntelliJ's: a title row, then each
//! file with its count, then its usages (line number and the code, the
//! usage in bold). Enter or a double-click opens one.
//!
//! Each search's results are a tab in the window's header (D-199): a new
//! one replaces the current tab, unless it asks for a tab of its own
//! (Find in Files' "Open results in new tab"). Tabs close with their ×.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Color, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{ListView, Panel, StyledRow, TabBar, TabItem};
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

/// The results' tabs: each a title and its rows, and the one shown.
#[derive(Default)]
struct Tabs {
    tabs: Vec<(String, Vec<Row>)>,
    current: usize,
}

impl Tabs {
    fn rows(&self) -> &[Row] {
        self.tabs.get(self.current).map_or(&[], |t| &t.1)
    }
}

enum TabRequest {
    Select(usize),
    Close(usize),
}

#[derive(Default)]
pub struct Usages {
    tabs: Rc<RefCell<Tabs>>,
    list: Rc<Cell<Option<WidgetId>>>,
    /// The header's tab bar, and its clicks.
    bar: Rc<Cell<Option<WidgetId>>>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
}

impl Usages {
    pub fn action() -> Action {
        Action(format!("toolwindow.{ID}").into())
    }

    /// The Find tool window (bottom, ⌘3 as in IntelliJ).
    pub fn tool_window(&self) -> ToolWindow {
        let (rows, list) = (self.tabs.clone(), self.list.clone());
        let (bar_cell, requests) = (self.bar.clone(), self.requests.clone());
        ToolWindow {
            id: ID.into(),
            title: "Find".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_find().clone()),
            stripe_label: "F".into(),
            keys: Some("cmd+3".into()),
            open: false,
            // The results' tabs, in the header.
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::auto(),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let (sel, close) = (requests.clone(), requests.clone());
                let bar = tree.add_child(
                    row,
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i))),
                );
                bar_cell.set(Some(bar));
                row
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let (r, a, handle) = (rows.clone(), rows.clone(), wb.clone());
                let view = ListView::styled(0, move |i| style(r.borrow().rows().get(i)))
                    .on_activate(move |_, i| {
                        if let Some(Row::Usage { usage, .. }) = a.borrow().rows().get(i) {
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
        self.show_titled(tree, "Usages of ", name, usages, root, text_of, false);
    }

    /// [`show`](Self::show) under another title (`head` then `name`): Find
    /// in Files' results (D-116), in a new tab if `new_tab`.
    #[allow(clippy::too_many_arguments)]
    pub fn show_titled(
        &self,
        tree: &mut WidgetTree,
        head: &str,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
        new_tab: bool,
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
        // A tab of its own, or in place of the current one.
        let title = format!(
            "{}{name}",
            head.trim_end_matches([':', ' ']).to_string() + " "
        );
        {
            let mut t = self.tabs.borrow_mut();
            if new_tab || t.tabs.is_empty() {
                t.tabs.push((title, rows));
                t.current = t.tabs.len() - 1;
            } else {
                let i = t.current;
                t.tabs[i] = (title, rows);
            }
        }
        self.refresh(tree);
    }

    /// Show the current tab's rows (the first usage selected) and the tabs.
    fn refresh(&self, tree: &mut WidgetTree) {
        let (n, first_usage, items, current) = {
            let t = self.tabs.borrow();
            let rows = t.rows();
            let items: Vec<TabItem> = t
                .tabs
                .iter()
                .map(|(title, _)| TabItem {
                    title: title.clone(),
                    ..Default::default()
                })
                .collect();
            (
                rows.len(),
                rows.iter().position(|r| matches!(r, Row::Usage { .. })),
                items,
                t.current,
            )
        };
        if let Some(id) = self.list.get()
            && let Some(list) = tree.get_mut::<ListView>(id)
        {
            list.set_rows(n);
            list.selected = first_usage;
        }
        if let Some(bar) = self.bar.get()
            && let Some(b) = tree.get_mut::<TabBar>(bar)
        {
            let selected = (!items.is_empty()).then_some(current);
            let r = b.set_tabs(items, selected);
            tree.invalidate(r);
        }
    }

    /// Each frame: switch or close tabs as asked.
    pub fn sync(&self, tree: &mut WidgetTree) {
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        if requests.is_empty() {
            return;
        }
        {
            let mut t = self.tabs.borrow_mut();
            for r in requests {
                match r {
                    TabRequest::Select(i) if i < t.tabs.len() => t.current = i,
                    TabRequest::Close(i) if i < t.tabs.len() => {
                        t.tabs.remove(i);
                        if t.current > i || t.current >= t.tabs.len() {
                            t.current = t.current.saturating_sub(1);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.refresh(tree);
    }

    /// How many tabs of results there are.
    #[cfg(test)]
    fn tab_count(&self) -> usize {
        self.tabs.borrow().tabs.len()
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
        let tabs = usages.tabs.borrow();
        let rows = tabs.rows();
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

    /// Results replace the current tab, or open one of their own; tabs
    /// switch and close (D-199).
    #[test]
    fn results_go_in_tabs() {
        let u = |line| Usage {
            path: PathBuf::from("/r/a.rs"),
            line,
            start: 0,
            end: 1,
        };
        let usages = Usages::default();
        let mut tree = WidgetTree::new();
        let text = |_: &Path| Some("x\ny".to_string());
        let show = |tree: &mut WidgetTree, name: &str, new_tab| {
            usages.show_titled(
                tree,
                "Find in Files: ",
                name,
                vec![u(0)],
                Path::new("/r"),
                &text,
                new_tab,
            );
        };
        show(&mut tree, "'a'", false);
        show(&mut tree, "'b'", false);
        assert_eq!(usages.tab_count(), 1, "replaced");
        show(&mut tree, "'c'", true);
        assert_eq!(usages.tab_count(), 2);
        let title = |i: usize| usages.tabs.borrow().tabs[i].0.clone();
        assert_eq!(
            (title(0), title(1)),
            ("Find in Files 'b'".into(), "Find in Files 'c'".into())
        );
        assert_eq!(usages.tabs.borrow().current, 1);
        usages.requests.borrow_mut().push(TabRequest::Select(0));
        usages.sync(&mut tree);
        assert_eq!(usages.tabs.borrow().current, 0);
        usages.requests.borrow_mut().push(TabRequest::Close(0));
        usages.sync(&mut tree);
        assert_eq!(
            (usages.tab_count(), title(0)),
            (1, "Find in Files 'c'".into())
        );
    }
}
