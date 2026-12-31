//! Reviewing a pull request (S15), IntelliJ's review mode: a tab listing
//! the pull request's changed files, each ticked once viewed (GitHub's own
//! viewed marks), with Submit Review… (Approve, Request Changes or
//! Comment, with the comments kept for it) and Refresh. A file opens as a
//! diff of the base against the pull request, its review threads shown
//! as hints over their lines (on the side they're on): resolved or not,
//! the first comment and how many replies; a click opens the thread
//! (Reply, Resolve, react, Apply Suggestion). A right-click on a line
//! adds a comment to the review (kept until it's submitted), a single
//! comment (sent at once), or a suggested change. The workbench does the
//! asking (`github`, off the UI thread).

use std::cell::RefCell;
use std::rc::Rc;

use oxide_editor::HintPart;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, StyledRow};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::github::{NewComment, Pr, PrFile, Thread};

/// What a review's tab asks of the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewAsk {
    /// A file's diff, with its threads.
    Open(String),
    /// Mark a file viewed, or not.
    Viewed(String, bool),
    Submit,
    Refresh,
}

#[derive(Default)]
struct Shared {
    files: Vec<PrFile>,
    asks: Vec<ReviewAsk>,
}

/// A review: its pull request, files, threads and the comments kept for
/// it; its tab's widgets; and its files' diffs open (container, path,
/// panes: old, new).
pub struct Review {
    pub pr: Pr,
    pub threads: Vec<Thread>,
    pub pending: Vec<NewComment>,
    shared: Rc<RefCell<Shared>>,
    list: Option<WidgetId>,
    header: Option<WidgetId>,
    pub diffs: Vec<(WidgetId, String, [WidgetId; 2])>,
}

fn row(f: &PrFile) -> StyledRow {
    let detail = format!(
        "   +{} \u{2212}{}  {}",
        f.additions,
        f.deletions,
        f.change.to_lowercase()
    );
    let text = format!("{}{detail}", f.path);
    StyledRow {
        spans: vec![(
            f.path.len()..text.len(),
            oxide_ui::theme::UI_TEXT_SECONDARY.get().into(),
        )],
        text,
        check: Some(f.viewed),
        ..Default::default()
    }
}

/// A thread's one line, for its hint: resolved or not, who began it and
/// how, how many replies.
pub fn thread_line(t: &Thread) -> String {
    let first = t.comments.first();
    let text: String = first
        .map(|c| {
            c.body
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect()
        })
        .unwrap_or_default();
    let replies = t.comments.len().saturating_sub(1);
    format!(
        "{}{}: {text}{}",
        if t.resolved {
            "\u{2713} Resolved \u{b7} "
        } else {
            ""
        },
        first.map_or("", |c| c.author.as_str()),
        match replies {
            0 => String::new(),
            1 => "  (1 reply)".into(),
            n => format!("  ({n} replies)"),
        }
    )
}

/// A thread as Markdown, with its actions as links the workbench reads
/// (`review:reply:<comment>`, `review:resolve:<thread>:<1|0>`,
/// `review:react:<comment>:<content>`, `review:apply:<comment>`).
pub fn thread_markdown(t: &Thread) -> String {
    let mut md = format!("**{}** line {}\n\n", t.path, t.line);
    for c in &t.comments {
        md.push_str(&format!(
            "**{}** \u{b7} {}\n\n{}\n\n",
            c.author,
            crate::github::day(&c.created),
            c.body.trim()
        ));
        if crate::github::suggestion(&c.body).is_some() {
            md.push_str(&format!("[Apply Suggestion](review:apply:{})\n\n", c.id));
        }
    }
    let root = t.comments.first().map_or(0, |c| c.id);
    md.push_str(&format!(
        "---\n\n[Reply\u{2026}](review:reply:{root}) \u{b7} [{}](review:resolve:{}:{}) \u{b7} [\u{1F44D}](review:react:{root}:+1) \u{b7} [\u{2764}](review:react:{root}:heart)",
        if t.resolved { "Unresolve" } else { "Resolve" },
        t.id,
        if t.resolved { 0 } else { 1 }
    ));
    md
}

impl Review {
    pub fn new(pr: Pr) -> Self {
        Self {
            pr,
            threads: Vec::new(),
            pending: Vec::new(),
            shared: Rc::default(),
            list: None,
            header: None,
            diffs: Vec::new(),
        }
    }

    /// Its tab: the header (counts, Submit Review…, Refresh) over the
    /// files.
    pub fn tab(&mut self, tree: &mut WidgetTree) -> WidgetId {
        let fill = |dir: FlexDirection| Style {
            flex_direction: dir,
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        };
        let host = tree.add(Panel::new(Style {
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..fill(FlexDirection::Column)
        }));
        let bar = tree.add_child(
            host,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                gap: Size {
                    width: LengthPercentage::length(8.0),
                    height: LengthPercentage::length(0.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(10.0),
                    right: LengthPercentage::length(10.0),
                    top: LengthPercentage::length(8.0),
                    bottom: LengthPercentage::length(8.0),
                },
                ..Default::default()
            }),
        );
        self.header = Some(tree.add_child(
            bar,
            Label::new("").color(oxide_ui::theme::UI_TEXT_SECONDARY),
        ));
        tree.add_child(bar, Panel::new(fill(FlexDirection::Row)));
        for (title, ask) in [
            ("Submit Review…", ReviewAsk::Submit),
            ("Refresh", ReviewAsk::Refresh),
        ] {
            let s = self.shared.clone();
            let mut b = Button::new(title).on_click(move |_| s.borrow_mut().asks.push(ask.clone()));
            if title.starts_with("Submit") {
                b = b.default_button();
            }
            tree.add_child(bar, b);
        }
        let body = tree.add_child(host, Panel::new(fill(FlexDirection::Column)));
        let (s1, s2, s3) = (
            self.shared.clone(),
            self.shared.clone(),
            self.shared.clone(),
        );
        let list = tree.add_child(
            body,
            ListView::styled(0, move |i| {
                s1.borrow().files.get(i).map(row).unwrap_or_default()
            })
            .labeled("Changed files")
            .on_activate(move |_, i| {
                let mut s = s2.borrow_mut();
                if let Some(f) = s.files.get(i).map(|f| f.path.clone()) {
                    s.asks.push(ReviewAsk::Open(f));
                }
            })
            .on_check(move |cx, i| {
                let mut s = s3.borrow_mut();
                if let Some(f) = s.files.get_mut(i) {
                    f.viewed = !f.viewed;
                    let ask = ReviewAsk::Viewed(f.path.clone(), f.viewed);
                    s.asks.push(ask);
                }
                cx.set_needs_display();
            }),
        );
        self.list = Some(list);
        host
    }

    /// The files and threads as read again; the header and the open
    /// diffs' hints follow.
    pub fn set(&mut self, tree: &mut WidgetTree, files: Vec<PrFile>, threads: Vec<Thread>) {
        let n = files.len();
        self.shared.borrow_mut().files = files;
        self.threads = threads;
        if let Some(l) = self.list
            && let Some(v) = tree.get_mut::<ListView>(l)
        {
            v.set_rows(n);
            v.refresh();
        }
        self.refresh_header(tree);
        for (_, path, panes) in self.diffs.clone() {
            self.apply_hints(tree, &path, panes);
        }
    }

    /// "3 files, 1 viewed · 2 comments pending".
    pub fn refresh_header(&self, tree: &mut WidgetTree) {
        let s = self.shared.borrow();
        let viewed = s.files.iter().filter(|f| f.viewed).count();
        let text = format!(
            "#{} {} \u{b7} {} file{}, {viewed} viewed \u{b7} {} comment{} pending",
            self.pr.number,
            self.pr.title,
            s.files.len(),
            if s.files.len() == 1 { "" } else { "s" },
            self.pending.len(),
            if self.pending.len() == 1 { "" } else { "s" },
        );
        if let Some(h) = self.header
            && let Some(l) = tree.get_mut::<Label>(h)
        {
            l.set_text(text);
        }
    }

    /// The hints over a file's lines: its threads, and the comments kept
    /// for the review, on their side.
    pub fn hints(&self, path: &str, side: &str) -> Vec<(usize, Vec<HintPart>)> {
        let mut out: Vec<(usize, Vec<HintPart>)> = Vec::new();
        let mut add = |line: usize, text: String| {
            let l = line.saturating_sub(1);
            match out.iter_mut().find(|(x, _)| *x == l) {
                Some((_, parts)) => parts.push(HintPart { text, icon: None }),
                None => out.push((l, vec![HintPart { text, icon: None }])),
            }
        };
        for t in self
            .threads
            .iter()
            .filter(|t| t.path == path && t.side == side)
        {
            add(t.line, format!("\u{1F4AC} {}", thread_line(t)));
        }
        for c in self
            .pending
            .iter()
            .filter(|c| c.path == path && c.side == side)
        {
            let first: String = c
                .body
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect();
            add(c.line, format!("\u{270E} Pending: {first}"));
        }
        out.sort_by_key(|(l, _)| *l);
        out
    }

    /// A file's diff's hints set: the old side's (`LEFT`) and the new's.
    pub fn apply_hints(&self, tree: &mut WidgetTree, path: &str, panes: [WidgetId; 2]) {
        for (pane, side) in [(panes[0], "LEFT"), (panes[1], "RIGHT")] {
            let hints = self.hints(path, side);
            if let Some(e) = tree.get_mut::<oxide_editor::EditorView>(pane) {
                let changed = e.set_line_hints(hints);
                if !changed.is_empty() {
                    tree.set_needs_layout();
                }
                for r in changed {
                    tree.invalidate(r);
                }
            }
        }
    }

    /// The thread a hint on `line` (0-based) of a side stands for.
    pub fn thread_at(&self, path: &str, side: &str, line: usize, piece: usize) -> Option<&Thread> {
        self.threads
            .iter()
            .filter(|t| t.path == path && t.side == side && t.line.saturating_sub(1) == line)
            .nth(piece)
    }

    /// What the tab asked since the last call.
    pub fn take(&self) -> Vec<ReviewAsk> {
        std::mem::take(&mut self.shared.borrow_mut().asks)
    }

    #[cfg(test)]
    pub fn files_for_tests(&self) -> Vec<(String, bool)> {
        self.shared
            .borrow()
            .files
            .iter()
            .map(|f| (f.path.clone(), f.viewed))
            .collect()
    }

    #[cfg(test)]
    pub fn ask_for_tests(&self, ask: ReviewAsk) {
        self.shared.borrow_mut().asks.push(ask);
    }
}

/// Submit Review (S15): the review's text, and Approve, Request Changes
/// or Comment (the comments kept for it go with it).
pub struct SubmitDialog {
    pub overlay: WidgetId,
    choice: Rc<std::cell::Cell<Option<usize>>>,
    editor: Rc<std::cell::Cell<Option<WidgetId>>>,
}

/// Submit Review's buttons, as GitHub's events.
pub const EVENTS: [&str; 3] = ["APPROVE", "REQUEST_CHANGES", "COMMENT"];

impl SubmitDialog {
    pub fn show(tree: &mut WidgetTree, pending: usize) -> Self {
        let editor: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
        let e = editor.clone();
        let note = match pending {
            0 => "No comments are pending.".to_string(),
            1 => "1 pending comment goes with it.".to_string(),
            n => format!("{n} pending comments go with it."),
        };
        let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show_with(
            tree,
            "Submit Review",
            &[&note],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: Size {
                            width: Dimension::length(520.0),
                            height: Dimension::length(150.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let view = oxide_editor::EditorView::new("", None, Box::new(|_| Vec::new()))
                    .plain("Leave a comment (optional for Approve)");
                let id = tree.add_child(frame, view);
                tree.set_focus(Some(id));
                e.set(Some(id));
            })),
            &["Approve", "Request Changes", "Comment", "Cancel"],
            2,
            3,
        );
        Self {
            overlay,
            choice,
            editor,
        }
    }

    /// `Some(Some((event, text)))` once chosen, `Some(None)` cancelled.
    /// Request Changes and Comment need text.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<(&'static str, String)>> {
        let c = self.choice.take()?;
        let text = self
            .editor
            .get()
            .and_then(|e| tree.get_mut_quiet::<oxide_editor::EditorView>(e))
            .map(|e| e.buffer.text().trim().to_string())
            .unwrap_or_default();
        if c < 3 && c > 0 && text.is_empty() {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some(EVENTS.get(c).map(|e| (*e, text)))
    }

    #[cfg(test)]
    pub fn answer_for_tests(&self, tree: &mut WidgetTree, button: usize, text: &str) {
        if let Some(e) = self
            .editor
            .get()
            .and_then(|e| tree.get_mut_quiet::<oxide_editor::EditorView>(e))
        {
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, text.to_string())], 0);
        }
        self.choice.set(Some(button));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::ReviewComment;

    #[test]
    fn hints_and_thread_text() {
        let mut r = Review::new(Pr::default());
        r.threads = vec![Thread {
            id: "T1".into(),
            resolved: false,
            path: "a.rs".into(),
            line: 3,
            side: "RIGHT".into(),
            comments: vec![
                ReviewComment {
                    id: 10,
                    author: "bob".into(),
                    body: "Rename this?\n```suggestion\nlet y = 1;\n```".into(),
                    created: "2026-11-30T10:00:00Z".into(),
                },
                ReviewComment {
                    id: 11,
                    author: "ann".into(),
                    body: "Done.".into(),
                    created: "2026-11-30T11:00:00Z".into(),
                },
            ],
        }];
        r.pending.push(NewComment {
            path: "a.rs".into(),
            line: 1,
            side: "LEFT".into(),
            body: "Why?".into(),
            start_line: None,
        });
        let right = r.hints("a.rs", "RIGHT");
        assert_eq!(right.len(), 1);
        assert_eq!(right[0].0, 2, "0-based");
        assert_eq!(right[0].1[0].text, "\u{1F4AC} bob: Rename this?  (1 reply)");
        assert_eq!(
            r.hints("a.rs", "LEFT")[0].1[0].text,
            "\u{270E} Pending: Why?"
        );
        assert_eq!(r.thread_at("a.rs", "RIGHT", 2, 0).unwrap().id, "T1");
        let md = thread_markdown(&r.threads[0]);
        assert!(md.contains("[Apply Suggestion](review:apply:10)"));
        assert!(md.contains("(review:resolve:T1:1)"));
        assert_eq!(
            crate::github::suggestion(&r.threads[0].comments[0].body).as_deref(),
            Some("let y = 1;\n")
        );
    }
}
