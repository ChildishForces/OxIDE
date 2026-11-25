//! The Git tool window's Log (ADR 0007, D-155), IntelliJ's ⌘9: every
//! branch's history newest first, with the commit graph, branch and tag
//! labels, author and date; the selected commit's message and files on the
//! right. Double-click a file to see what the commit changed in it.
//!
//! Over the log, IntelliJ's filters (D-309, D-312): text or a hash, a
//! branch (the commits it reaches), a user, a date and paths. They search
//! the whole history through `git log`; while git looks, the loaded
//! history filtered here shows (except for paths, which need git). The
//! graph is drawn for what's shown.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_git::graph::GraphRow;
use oxide_git::{Commit, Ref, RefKind};
use oxide_render::{Color, Icon, Quad, Rect, ShapedLine, SpanStyle};
use oxide_ui::kit::taffy::{AlignItems, LengthPercentage};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Panel, PopUpButton, SearchField, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::{Anchor, ToolWindow};

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// A commit was selected: load its files.
    Select(String),
    /// Show what `commit` changed in `path` (against `parent`).
    Diff {
        commit: String,
        parent: Option<String>,
        path: PathBuf,
    },
    /// Create Git Repository… (D-158).
    Init,
    /// Search the whole history (D-312).
    Query(oxide_git::cli::LogQuery),
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

const ROW: f32 = 22.0;
const LANE: f32 = 12.0;
const AUTHOR_W: f32 = 150.0;
const DATE_W: f32 = 130.0;

/// The graph's line colours (IntelliJ's log palette, approximately; the
/// theme's `vcs.graph_*`).
const LANES: [oxide_ui::theme::Token; 7] = oxide_ui::theme::GRAPH;

fn lane_color(i: usize) -> Color {
    LANES[i % LANES.len()].get()
}

/// A line from (x0, y0) to (x1, y1), 2 px wide, as small quads (quads are
/// all the renderer draws).
fn line(cx: &mut DrawCx, (x0, y0): (f32, f32), (x1, y1): (f32, f32), color: Color) {
    if (x0 - x1).abs() < 0.5 {
        cx.scene.quad(Quad::fill(
            Rect::new(x0 - 1.0, y0.min(y1), 2.0, (y1 - y0).abs()),
            color,
        ));
        return;
    }
    let steps = ((y1 - y0).abs().max((x1 - x0).abs())).ceil() as usize;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        cx.scene
            .quad(Quad::fill(Rect::new(x - 1.0, y - 1.0, 2.0, 2.0), color));
    }
}

/// How far back the Date filter looks (D-312).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    Day,
    Week,
    Month,
}

impl Since {
    fn secs(self) -> i64 {
        match self {
            Since::Day => 86_400,
            Since::Week => 7 * 86_400,
            Since::Month => 30 * 86_400,
        }
    }

    /// As `git log --since` reads it.
    fn git(self) -> &'static str {
        match self {
            Since::Day => "24 hours ago",
            Since::Week => "7 days ago",
            Since::Month => "30 days ago",
        }
    }
}

/// What the log is filtered by (D-309, D-312).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Text in a commit's message, or the start of its hash.
    pub text: String,
    /// A branch's name: the commits it reaches.
    pub branch: Option<String>,
    pub user: Option<String>,
    pub since: Option<Since>,
    /// Commits touching any of these (relative to the repository).
    pub paths: Vec<String>,
}

impl Filter {
    fn is_empty(&self) -> bool {
        self.text.is_empty()
            && self.branch.is_none()
            && self.user.is_none()
            && self.since.is_none()
            && self.paths.is_empty()
    }

    /// The search for git.
    pub fn query(&self) -> oxide_git::cli::LogQuery {
        oxide_git::cli::LogQuery {
            text: self.text.clone(),
            branch: self.branch.clone(),
            user: self.user.clone(),
            since: self.since.map(|s| s.git().to_string()),
            paths: self.paths.clone(),
        }
    }
}

/// The commits of `all` that `filter` keeps, in order (as git would find
/// them, but for paths, which need git); branches' heads from `refs`;
/// `now` for the date (seconds since the epoch).
pub fn filtered(all: &[Commit], refs: &[Ref], filter: &Filter, now: i64) -> Vec<Commit> {
    if filter.is_empty() {
        return all.to_vec();
    }
    // The commits a branch reaches, through the parents loaded.
    let reached: Option<std::collections::HashSet<&str>> = filter.branch.as_ref().map(|b| {
        let by_id: HashMap<&str, &Commit> = all.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut todo: Vec<&str> = refs
            .iter()
            .filter(|r| r.name == *b)
            .map(|r| r.commit.as_str())
            .collect();
        while let Some(id) = todo.pop() {
            if seen.insert(id)
                && let Some(c) = by_id.get(id)
            {
                todo.extend(c.parents.iter().map(String::as_str));
            }
        }
        seen
    });
    let text = filter.text.to_lowercase();
    all.iter()
        .filter(|c| reached.as_ref().is_none_or(|r| r.contains(c.id.as_str())))
        .filter(|c| filter.user.as_ref().is_none_or(|u| c.author == *u))
        .filter(|c| filter.since.is_none_or(|s| c.time >= now - s.secs()))
        .filter(|c| {
            text.is_empty() || c.id.starts_with(&text) || c.message.to_lowercase().contains(&text)
        })
        .cloned()
        .collect()
}

pub struct LogView {
    /// Everything loaded, its refs, and the filter; `commits` is what
    /// shows.
    all: Vec<Commit>,
    all_refs: Vec<Ref>,
    filter: Filter,
    /// What git found for a filter (D-312), shown once it's for this one.
    found: Option<(Filter, Vec<Commit>)>,
    commits: Vec<Commit>,
    graph: Vec<GraphRow>,
    refs: HashMap<String, Vec<Ref>>,
    head: Option<String>,
    selected: Option<usize>,
    shaped: HashMap<usize, (f32, ShapedLine, ShapedLine, ShapedLine)>,
    requests: Requests,
    now: i64,
}

impl LogView {
    fn set(&mut self, commits: Vec<Commit>, refs: Vec<Ref>, head: Option<String>) -> bool {
        if commits == self.all && head == self.head && refs == self.all_refs {
            return false;
        }
        self.all = commits;
        self.refs.clear();
        for r in &refs {
            self.refs
                .entry(r.commit.clone())
                .or_default()
                .push(r.clone());
        }
        self.all_refs = refs;
        self.head = head;
        self.refilter();
        true
    }

    /// Filtered again (after the log or the filter changed): the
    /// selection kept if it's still shown.
    fn refilter(&mut self) {
        let selected = self
            .selected
            .and_then(|i| self.commits.get(i))
            .map(|c| c.id.clone());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.commits = match &self.found {
            _ if self.filter.is_empty() => self.all.clone(),
            Some((f, found)) if *f == self.filter => found.clone(),
            // Git hasn't answered: the loaded history, filtered here.
            // Paths need git: nothing until it answers.
            _ if !self.filter.paths.is_empty() => Vec::new(),
            _ => filtered(&self.all, &self.all_refs, &self.filter, now),
        };
        // Filtered, the graph joins only commits that show: edges to ones
        // left out would hang (D-309).
        self.graph = if self.filter.is_empty() {
            oxide_git::graph::graph(&self.commits)
        } else {
            let shown: std::collections::HashSet<&str> =
                self.commits.iter().map(|c| c.id.as_str()).collect();
            let joined: Vec<Commit> = self
                .commits
                .iter()
                .map(|c| Commit {
                    parents: c
                        .parents
                        .iter()
                        .filter(|p| shown.contains(p.as_str()))
                        .cloned()
                        .collect(),
                    ..c.clone()
                })
                .collect();
            oxide_git::graph::graph(&joined)
        };
        self.selected = selected.and_then(|id| self.commits.iter().position(|c| c.id == id));
        self.shaped.clear();
        self.now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
    }

    fn select(&mut self, cx: &mut EventCx, i: usize) {
        if i >= self.commits.len() {
            return;
        }
        self.selected = Some(i);
        self.requests
            .borrow_mut()
            .push(Request::Select(self.commits[i].id.clone()));
        cx.set_needs_display();
        // Keep it in view (inside the scroll view).
        let b = cx.bounds();
        cx.reveal_rect(Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW));
    }
}

impl Widget for LogView {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.clear();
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
        (200.0, self.commits.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let clip = cx.scene.current_clip().intersect(&b);
        if self.commits.is_empty() {
            let searching = !self.filter.is_empty()
                && self.found.as_ref().is_none_or(|(f, _)| *f != self.filter);
            let what = if self.all.is_empty() {
                "No commits"
            } else if searching {
                "Searching…"
            } else {
                "No commits match the filters"
            };
            let l = cx
                .text
                .shape_line(what, &[], theme::TEXT_MUTED.get(), &ui_style(12.0), s);
            cx.text.paint_line(cx.scene, &l, (b.x + 12.0, b.y + 4.0));
            return;
        }
        let first = (((clip.y - b.y) / ROW).floor().max(0.0)) as usize;
        let last = ((((clip.y + clip.h) - b.y) / ROW).ceil() as usize).min(self.commits.len());
        let focused = cx.is_focused();
        let style = ui_style(12.0);
        for i in first..last {
            let y = b.y + i as f32 * ROW;
            if Some(i) == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene
                    .quad(Quad::fill(Rect::new(b.x, y, b.w, ROW), c.get()));
            }
            // The graph.
            let g = &self.graph[i];
            let gx = |lane: usize| b.x + 10.0 + lane as f32 * LANE;
            let mid = y + ROW / 2.0;
            for &(a, c) in &g.upper {
                line(cx, (gx(a), y), (gx(c), mid), lane_color(a));
            }
            for &(a, c) in &g.lower {
                line(cx, (gx(a), mid), (gx(c), y + ROW), lane_color(c));
            }
            let dot = 8.0;
            cx.scene.quad(
                Quad::fill(
                    Rect::new(gx(g.lane) - dot / 2.0, mid - dot / 2.0, dot, dot),
                    lane_color(g.lane),
                )
                .rounded(dot / 2.0),
            );
            // Subject, then the refs at its end; author; date.
            let c = &self.commits[i];
            let (subject, author, date) = match self.shaped.get(&i) {
                Some((sc, a, b2, d)) if *sc == s => (a.clone(), b2.clone(), d.clone()),
                _ => {
                    let subject =
                        cx.text
                            .shape_line(&c.summary, &[], theme::UI_TEXT.get(), &style, s);
                    let author = cx.text.shape_line(
                        &c.author,
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &style,
                        s,
                    );
                    let date = cx.text.shape_line(
                        &c.when(self.now),
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &style,
                        s,
                    );
                    self.shaped
                        .insert(i, (s, subject.clone(), author.clone(), date.clone()));
                    (subject, author, date)
                }
            };
            let width = self
                .graph
                .iter()
                .skip(first)
                .take(last - first)
                .map(|r| r.width)
                .max()
                .unwrap_or(1);
            let sx = b.x + 16.0 + width as f32 * LANE;
            let author_x = b.x + b.w - AUTHOR_W - DATE_W;
            let ty = y + (ROW - subject.height / s) / 2.0;
            // Labels right-aligned in the subject column.
            let mut lx = author_x - 8.0;
            if let Some(refs) = self.refs.get(&c.id) {
                for r in refs.iter().rev() {
                    let current = r.kind == RefKind::Local && self.head.as_deref() == Some(&r.name);
                    let (bg, fg) = match r.kind {
                        RefKind::Local => {
                            (oxide_ui::theme::REF_LOCAL, oxide_ui::theme::REF_LOCAL_TEXT)
                        }
                        RefKind::Remote => (
                            oxide_ui::theme::REF_REMOTE,
                            oxide_ui::theme::REF_REMOTE_TEXT,
                        ),
                        RefKind::Tag => (oxide_ui::theme::REF_TAG, oxide_ui::theme::REF_TAG_TEXT),
                    };
                    let label = cx.text.shape_line_styled(
                        &r.name,
                        &[(
                            0..r.name.len(),
                            SpanStyle {
                                color: fg.get(),
                                bold: current,
                                ..Default::default()
                            },
                        )],
                        fg.get(),
                        &ui_style(11.0),
                        s,
                    );
                    let w = label.width / s + 10.0;
                    lx -= w;
                    if lx < sx + 40.0 {
                        break;
                    }
                    cx.scene.quad(
                        Quad::fill(Rect::new(lx, y + 3.0, w, ROW - 6.0), bg.get()).rounded(4.0),
                    );
                    cx.text.paint_line(
                        cx.scene,
                        &label,
                        (lx + 5.0, y + (ROW - label.height / s) / 2.0),
                    );
                    lx -= 4.0;
                }
            }
            cx.scene
                .push_clip(Rect::new(sx, y, (lx - sx - 6.0).max(0.0), ROW));
            cx.text.paint_line(cx.scene, &subject, (sx, ty));
            cx.scene.pop_clip();
            cx.scene
                .push_clip(Rect::new(author_x, y, AUTHOR_W - 10.0, ROW));
            cx.text.paint_line(cx.scene, &author, (author_x, ty));
            cx.scene.pop_clip();
            cx.text
                .paint_line(cx.scene, &date, (b.x + b.w - DATE_W, ty));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                if i >= 0.0 {
                    let me = cx.id();
                    cx.focus(me);
                    self.select(cx, i as usize);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.commits.len();
        if n == 0 {
            return false;
        }
        let to = match self.selected {
            None => 0,
            Some(i) if *action == actions::MOVE_DOWN => (i + 1).min(n - 1),
            Some(i) if *action == actions::MOVE_UP => i.saturating_sub(1),
            _ => return false,
        };
        self.select(cx, to);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node
            .set_label(format!("Git log, {} commits", self.commits.len()));
    }

    oxide_ui::impl_as_any!();
}

/// The selected commit: its message, author, id and files.
pub struct Details {
    commit: Option<Commit>,
    files: Vec<(char, PathBuf)>,
    root: PathBuf,
    lines: Vec<(f32, ShapedLine)>,
    /// Where the file rows start (window y), as drawn.
    files_top: f32,
    selected: Option<usize>,
    icon_for: Rc<dyn Fn(&str) -> Icon>,
    requests: Requests,
}

const FILE_ROW: f32 = 22.0;

impl Details {
    fn set(&mut self, commit: Option<Commit>, files: Vec<(char, PathBuf)>) {
        self.commit = commit;
        self.files = files;
        self.lines.clear();
        self.selected = None;
    }

    fn open(&self, i: usize) {
        let (Some(c), Some((_, path))) = (&self.commit, self.files.get(i)) else {
            return;
        };
        self.requests.borrow_mut().push(Request::Diff {
            commit: c.id.clone(),
            parent: c.parents.first().cloned(),
            path: path.clone(),
        });
    }
}

impl Widget for Details {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.lines.clear();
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
        let text_lines = self
            .commit
            .as_ref()
            .map_or(1, |c| c.message.lines().count() + 3);
        (
            200.0,
            text_lines as f32 * 18.0 + 20.0 + self.files.len() as f32 * FILE_ROW + 30.0,
        )
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let Some(c) = self.commit.clone() else {
            let l = cx.text.shape_line(
                "Select a commit",
                &[],
                theme::TEXT_MUTED.get(),
                &ui_style(12.0),
                s,
            );
            cx.text.paint_line(cx.scene, &l, (b.x + 12.0, b.y + 8.0));
            return;
        };
        if self.lines.is_empty() || self.lines[0].0 != s {
            let mut out = Vec::new();
            for (n, l) in c.message.lines().enumerate() {
                let (color, bold) = if n == 0 {
                    (theme::UI_TEXT, true)
                } else {
                    (theme::UI_TEXT, false)
                };
                out.push((
                    s,
                    cx.text.shape_line_styled(
                        l,
                        &[(
                            0..l.len(),
                            SpanStyle {
                                color: color.get(),
                                bold,
                                ..Default::default()
                            },
                        )],
                        color.get(),
                        &ui_style(13.0),
                        s,
                    ),
                ));
            }
            let meta = format!(
                "{} <{}>  ·  {}",
                c.author,
                c.email,
                &c.id[..c.id.len().min(10)]
            );
            out.push((
                s,
                cx.text
                    .shape_line("", &[], theme::UI_TEXT.get(), &ui_style(12.0), s),
            ));
            out.push((
                s,
                cx.text.shape_line(
                    &meta,
                    &[],
                    theme::UI_TEXT_SECONDARY.get(),
                    &ui_style(12.0),
                    s,
                ),
            ));
            let n = self.files.len();
            out.push((
                s,
                cx.text.shape_line(
                    &format!("{n} file{} changed", if n == 1 { "" } else { "s" }),
                    &[],
                    theme::UI_TEXT_SECONDARY.get(),
                    &ui_style(12.0),
                    s,
                ),
            ));
            self.lines = out;
        }
        let mut y = b.y + 10.0;
        for (_, l) in &self.lines {
            cx.text.paint_line(cx.scene, l, (b.x + 12.0, y));
            y += 18.0;
        }
        y += 6.0;
        self.files_top = y;
        let focused = cx.is_focused();
        for (i, (k, path)) in self.files.iter().enumerate() {
            let ry = y + i as f32 * FILE_ROW;
            if Some(i) == self.selected {
                let col = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, ry, b.w - 8.0, FILE_ROW), col.get())
                        .rounded(4.0),
                );
            }
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let icon = (self.icon_for)(&name);
            cx.text
                .paint_icon(cx.scene, &icon, (b.x + 12.0, ry + 3.0), 16.0, 1.0);
            let dir = path
                .parent()
                .and_then(|p| p.strip_prefix(&self.root).ok())
                .map_or_else(String::new, |p| p.display().to_string());
            let kind = match k {
                'A' => oxide_git::StatusKind::Added,
                'D' => oxide_git::StatusKind::Deleted,
                _ => oxide_git::StatusKind::Modified,
            };
            let text = format!("{name}  {dir}");
            let l = cx.text.shape_line_styled(
                &text,
                &[
                    (
                        0..name.len(),
                        SpanStyle {
                            color: crate::git::status_color(kind).get(),
                            ..Default::default()
                        },
                    ),
                    (
                        name.len()..text.len(),
                        SpanStyle {
                            color: theme::UI_TEXT_SECONDARY.get(),
                            ..Default::default()
                        },
                    ),
                ],
                theme::UI_TEXT.get(),
                &ui_style(12.0),
                s,
            );
            cx.text.paint_line(
                cx.scene,
                &l,
                (b.x + 34.0, ry + (FILE_ROW - l.height / s) / 2.0),
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos, click_count, ..
            } => {
                let i = ((pos.1 - self.files_top) / FILE_ROW).floor();
                if i >= 0.0 && (i as usize) < self.files.len() {
                    let me = cx.id();
                    cx.focus(me);
                    self.selected = Some(i as usize);
                    if *click_count == 2 {
                        self.open(i as usize);
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.files.len();
        if n == 0 {
            return false;
        }
        if *action == actions::INSERT_NEWLINE {
            if let Some(i) = self.selected {
                self.open(i);
            }
            return true;
        }
        self.selected = Some(match self.selected {
            None => 0,
            Some(i) if *action == actions::MOVE_DOWN => (i + 1).min(n - 1),
            Some(i) if *action == actions::MOVE_UP => i.saturating_sub(1),
            _ => return false,
        });
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::INSERT_NEWLINE,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(
            self.commit
                .as_ref()
                .map_or("No commit selected".to_string(), |c| c.message.clone()),
        );
    }

    oxide_ui::impl_as_any!();
}

#[derive(Clone, Copy)]
struct Ids {
    view: WidgetId,
    /// The Branch and User filters (their choices follow the log).
    branch: WidgetId,
    user: WidgetId,
    details: WidgetId,
    parts: [WidgetId; 2],
    empty: WidgetId,
}

/// The Git tool window and its state.
pub struct Log {
    requests: Requests,
    ids: Rc<RefCell<Option<Ids>>>,
    /// The filter as set, and whether the view has it yet.
    filter: Rc<RefCell<Filter>>,
    filter_dirty: Rc<std::cell::Cell<bool>>,
    /// The Branch and User filters' choices (after "All").
    choices: Rc<RefCell<(Vec<String>, Vec<String>)>>,
}

impl Log {
    pub fn new() -> Self {
        Self {
            requests: Rc::default(),
            ids: Rc::default(),
            filter: Rc::default(),
            filter_dirty: Rc::default(),
            choices: Rc::default(),
        }
    }

    /// The Git tool window (bottom, ⌘9).
    pub fn tool_window(&self, root: PathBuf, icon_for: Rc<dyn Fn(&str) -> Icon>) -> ToolWindow {
        let (requests, ids) = (self.requests.clone(), self.ids.clone());
        let (filter, dirty, choices) = (
            self.filter.clone(),
            self.filter_dirty.clone(),
            self.choices.clone(),
        );
        ToolWindow {
            controls: crate::Controls::default(),
            id: "git".into(),
            title: "Git".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_vcs().clone()),
            stripe_label: "Gi".into(),
            keys: Some("cmd+9".into()),
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let fill = |grow: f32| Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: grow,
                    flex_basis: Dimension::length(0.0),
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                };
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    flex_grow: 1.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::auto(),
                    },
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let r = requests.clone();
                let empty = crate::commit::no_repository(tree, row, move |_| {
                    r.borrow_mut().push(Request::Init)
                });
                let left = tree.add_child(row, Panel::new(fill(2.0)));
                // The filters (D-309): text or hash, branch, user.
                let bar = tree.add_child(
                    left,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_shrink: 0.0,
                        align_items: AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(6.0),
                            height: LengthPercentage::length(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(8.0),
                            right: LengthPercentage::length(8.0),
                            top: LengthPercentage::length(2.0),
                            bottom: LengthPercentage::length(6.0),
                        },
                        ..Default::default()
                    }),
                );
                let field = tree.add_child(
                    bar,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        max_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(360.0),
                            height: LengthPercentageAuto::auto(),
                        },
                        ..Default::default()
                    }),
                );
                let (f, d) = (filter.clone(), dirty.clone());
                tree.add_child(
                    field,
                    SearchField::new("Text or hash")
                        .leading(oxide_ui::icons::general_search().clone(), |_, _| {})
                        .on_change(move |_, text| {
                            f.borrow_mut().text = text.trim().to_string();
                            d.set(true);
                        }),
                );
                let (f, d, c) = (filter.clone(), dirty.clone(), choices.clone());
                let branch = tree.add_child(
                    bar,
                    PopUpButton::new(vec!["Branch: All".into()], 0)
                        .flat()
                        .chevron()
                        .on_change(move |_, i| {
                            f.borrow_mut().branch =
                                i.checked_sub(1).and_then(|k| c.borrow().0.get(k).cloned());
                            d.set(true);
                        }),
                );
                let (f, d, c) = (filter.clone(), dirty.clone(), choices.clone());
                let user = tree.add_child(
                    bar,
                    PopUpButton::new(vec!["User: All".into()], 0)
                        .flat()
                        .chevron()
                        .on_change(move |_, i| {
                            f.borrow_mut().user =
                                i.checked_sub(1).and_then(|k| c.borrow().1.get(k).cloned());
                            d.set(true);
                        }),
                );
                let (f, d) = (filter.clone(), dirty.clone());
                tree.add_child(
                    bar,
                    PopUpButton::new(
                        vec![
                            "Date: All".into(),
                            "Date: Last 24 hours".into(),
                            "Date: Last 7 days".into(),
                            "Date: Last 30 days".into(),
                        ],
                        0,
                    )
                    .flat()
                    .chevron()
                    .on_change(move |_, i| {
                        f.borrow_mut().since = match i {
                            1 => Some(Since::Day),
                            2 => Some(Since::Week),
                            3 => Some(Since::Month),
                            _ => None,
                        };
                        d.set(true);
                    }),
                );
                let paths = tree.add_child(
                    bar,
                    Panel::new(Style {
                        flex_shrink: 1.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(180.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }),
                );
                let (f, d) = (filter.clone(), dirty.clone());
                tree.add_child(
                    paths,
                    SearchField::new("Paths (comma-separated)").on_change(move |_, text| {
                        f.borrow_mut().paths = text
                            .split(',')
                            .map(|p| p.trim().trim_start_matches("./").to_string())
                            .filter(|p| !p.is_empty())
                            .collect();
                        d.set(true);
                    }),
                );
                let (_, doc) = scroll_view(tree, left, Style::default());
                let view = tree.add_child(
                    doc,
                    LogView {
                        all: Vec::new(),
                        all_refs: Vec::new(),
                        filter: Filter::default(),
                        found: None,
                        commits: Vec::new(),
                        graph: Vec::new(),
                        refs: HashMap::new(),
                        head: None,
                        selected: None,
                        shaped: HashMap::new(),
                        requests: requests.clone(),
                        now: 0,
                    },
                );
                let right = tree.add_child(row, Panel::new(fill(1.0)));
                let (_, doc) = scroll_view(tree, right, Style::default());
                let details = tree.add_child(
                    doc,
                    Details {
                        commit: None,
                        files: Vec::new(),
                        root: root.clone(),
                        lines: Vec::new(),
                        files_top: 0.0,
                        selected: None,
                        icon_for: icon_for.clone(),
                        requests: requests.clone(),
                    },
                );
                *ids.borrow_mut() = Some(Ids {
                    view,
                    branch,
                    user,
                    details,
                    parts: [left, right],
                    empty,
                });
                row
            }),
        }
    }

    /// Whether there's a repository: the log, or Create Git Repository…
    /// (D-158).
    pub fn set_repository(&self, tree: &mut WidgetTree, has: bool) {
        if let Some(ids) = *self.ids.borrow() {
            crate::commit::show_repository(tree, &ids.parts, ids.empty, has);
        }
    }

    /// Whether the window has been built (so it wants the log).
    pub fn built(&self) -> bool {
        self.ids.borrow().is_some()
    }

    pub fn set_log(
        &self,
        tree: &mut WidgetTree,
        commits: Vec<Commit>,
        refs: Vec<Ref>,
        head: Option<String>,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        // The filters' choices: branches (local, then remote) and authors.
        let mut branches: Vec<String> = refs
            .iter()
            .filter(|r| r.kind == RefKind::Local)
            .chain(refs.iter().filter(|r| r.kind == RefKind::Remote))
            .map(|r| r.name.clone())
            .collect();
        branches.dedup();
        let mut users: Vec<String> = commits.iter().map(|c| c.author.clone()).collect();
        users.sort();
        users.dedup();
        if *self.choices.borrow() != (branches.clone(), users.clone()) {
            for (w, what, list) in [
                (ids.branch, "Branch", &branches),
                (ids.user, "User", &users),
            ] {
                if let Some(p) = tree.get_mut::<PopUpButton>(w) {
                    let chosen = p.selected();
                    let old = {
                        let c = self.choices.borrow();
                        let l = if what == "Branch" { &c.0 } else { &c.1 };
                        chosen.checked_sub(1).and_then(|k| l.get(k).cloned())
                    };
                    let mut options = vec![format!("{what}: All")];
                    options.extend(list.iter().map(|n| format!("{what}: {n}")));
                    p.set_options(options);
                    // The same choice, where it is now (else All).
                    p.set_selected(
                        old.and_then(|o| list.iter().position(|n| *n == o))
                            .map_or(0, |k| k + 1),
                    );
                }
            }
            *self.choices.borrow_mut() = (branches, users);
            tree.set_needs_layout();
        }
        if tree
            .get_mut_quiet::<LogView>(ids.view)
            .is_some_and(|v| v.set(commits, refs, head))
        {
            // The history changed: search it again (D-312).
            let filter = self.filter.borrow().clone();
            if !filter.is_empty() {
                self.requests
                    .borrow_mut()
                    .push(Request::Query(filter.query()));
            }
            let f = tree.frame(ids.view);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// A commit's files arrived: show it in the details.
    pub fn set_details(&self, tree: &mut WidgetTree, id: &str, files: Vec<(char, PathBuf)>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let commit = tree.get_mut_quiet::<LogView>(ids.view).and_then(|v| {
            let sel = v.selected?;
            v.commits.get(sel).filter(|c| c.id == id).cloned()
        });
        if commit.is_none() {
            return; // another commit is selected by now
        }
        if let Some(d) = tree.get_mut::<Details>(ids.details) {
            d.set(commit, files);
        }
        tree.set_needs_layout();
    }

    /// Select commit `id` (an annotation clicked), if it's loaded.
    pub fn select(&self, tree: &mut WidgetTree, id: &str) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let Some(v) = tree.get_mut::<LogView>(ids.view) else {
            return;
        };
        if let Some(i) = v.commits.iter().position(|c| c.id == id) {
            v.selected = Some(i);
            self.requests
                .borrow_mut()
                .push(Request::Select(id.to_string()));
            let f = tree.frame(ids.view);
            let row = Rect::new(f.x, f.y + i as f32 * ROW, f.w, ROW);
            tree.reveal_rect(ids.view, row);
        }
    }

    /// Show `branch`'s history (the Branches popup's Show History,
    /// D-319): the Branch filter set to it, the rest cleared.
    pub fn show_branch(&self, tree: &mut WidgetTree, branch: &str) {
        {
            let mut f = self.filter.borrow_mut();
            *f = Filter {
                branch: Some(branch.to_string()),
                ..Default::default()
            };
        }
        self.filter_dirty.set(true);
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let at = self.choices.borrow().0.iter().position(|b| b == branch);
        if let Some(p) = tree.get_mut::<PopUpButton>(ids.branch) {
            p.set_selected(at.map_or(0, |i| i + 1));
        }
    }

    /// What git found for `q` (D-312): shown if it's still the filter.
    pub fn set_found(
        &self,
        tree: &mut WidgetTree,
        q: &oxide_git::cli::LogQuery,
        commits: Vec<Commit>,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(v) = tree.get_mut_quiet::<LogView>(ids.view)
            && v.filter.query() == *q
        {
            v.found = Some((v.filter.clone(), commits));
            v.refilter();
            let f = tree.frame(ids.view);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// Each frame: a changed filter applied to the log (D-309).
    pub fn sync(&self, tree: &mut WidgetTree) {
        if !self.filter_dirty.replace(false) {
            return;
        }
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let filter = self.filter.borrow().clone();
        if let Some(v) = tree.get_mut_quiet::<LogView>(ids.view)
            && v.filter != filter
        {
            // The whole history searched, by git (D-312).
            if !filter.is_empty() {
                self.requests
                    .borrow_mut()
                    .push(Request::Query(filter.query()));
            }
            v.filter = filter;
            v.refilter();
            let f = tree.frame(ids.view);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    pub fn take(&self) -> Vec<Request> {
        self.requests.borrow_mut().drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, parents: &[&str], author: &str, message: &str) -> Commit {
        Commit {
            id: id.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: author.into(),
            email: String::new(),
            time: 0,
            offset: 0,
            summary: message.lines().next().unwrap_or("").into(),
            message: message.into(),
        }
    }

    /// Text (message, author, or the start of a hash), a branch (what it
    /// reaches), a user, and all of them together (D-309).
    #[test]
    fn the_filters_keep_what_they_say() {
        // main: m2 → m1 → base; other: o1 → base.
        let all = vec![
            commit("m2aa", &["m1aa"], "Ann", "Merge the parser"),
            commit("o1bb", &["base"], "Bob", "Fix the lexer"),
            commit("m1aa", &["base"], "Bob", "Add a parser"),
            commit("base", &[], "Ann", "Start"),
        ];
        let refs = vec![
            Ref {
                name: "main".into(),
                commit: "m2aa".into(),
                kind: RefKind::Local,
            },
            Ref {
                name: "other".into(),
                commit: "o1bb".into(),
                kind: RefKind::Local,
            },
        ];
        let ids = |f: Filter| -> Vec<String> {
            filtered(&all, &refs, &f, 0)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(ids(Filter::default()).len(), 4);
        let text = |t: &str| Filter {
            text: t.into(),
            ..Default::default()
        };
        assert_eq!(ids(text("PARSER")), ["m2aa", "m1aa"]);
        assert_eq!(ids(text("o1")), ["o1bb"], "a hash's start");
        assert!(ids(text("bob")).is_empty(), "authors are the User filter's");
        // Since when: commits at time 0 are 10 days before `now`.
        let since = |s| -> usize {
            filtered(
                &all,
                &refs,
                &Filter {
                    since: Some(s),
                    ..Default::default()
                },
                10 * 86_400,
            )
            .len()
        };
        assert_eq!((since(Since::Week), since(Since::Month)), (0, 4));
        let branch = |b: &str| Filter {
            branch: Some(b.into()),
            ..Default::default()
        };
        assert_eq!(ids(branch("main")), ["m2aa", "m1aa", "base"]);
        assert_eq!(ids(branch("other")), ["o1bb", "base"]);
        assert_eq!(
            ids(Filter {
                branch: Some("main".into()),
                user: Some("Bob".into()),
                text: "add".into(),
                ..Default::default()
            }),
            ["m1aa"]
        );
    }
}
