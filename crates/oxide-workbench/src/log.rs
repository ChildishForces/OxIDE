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
use oxide_ui::kit::widgets::{
    IconBar, Panel, PopUpButton, ScrollView, SearchField, scroll_view, ui_style,
};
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
    /// A branch operation from the branches pane (D-428), as the Branches
    /// popup's.
    Branch(crate::branches::popup::Outcome),
    /// The Worktrees page's (D-428).
    Worktree(crate::git_worktrees::Request),
    /// Load the log again (the toolbar's Refresh).
    Refresh,
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

const ROW: f32 = 22.0;
const LANE: f32 = 12.0;
const AUTHOR_W: f32 = 150.0;
const DATE_W: f32 = 130.0;

/// When a commit was, as RustRover's log shows it (D-428): `Moments ago`,
/// `11 minutes ago` within the hour, then `Today 10:28` and so on
/// (`Commit::when`).
pub fn relative_when(c: &Commit, now: i64) -> String {
    let ago = now - c.time;
    if (0..60).contains(&ago) {
        "Moments ago".into()
    } else if (60..3600).contains(&ago) {
        let m = ago / 60;
        format!("{m} minute{} ago", if m == 1 { "" } else { "s" })
    } else {
        c.when(now)
    }
}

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
    /// The text is a regular expression; it matches case as typed (the
    /// field's `.*` and `Cc`, D-428).
    pub regex: bool,
    pub match_case: bool,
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
            regex: self.regex,
            match_case: self.match_case,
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
    // The text: a regular expression or plain, any case or as typed
    // (D-428). A pattern that doesn't parse (half typed) matches nothing.
    let text = filter.text.as_str();
    let pattern = filter.regex.then(|| {
        regex::RegexBuilder::new(text)
            .case_insensitive(!filter.match_case)
            .build()
            .ok()
    });
    let lower = text.to_lowercase();
    let matches = |c: &Commit| -> bool {
        if text.is_empty() || c.id.starts_with(&lower) {
            return true;
        }
        match &pattern {
            Some(Some(re)) => re.is_match(&c.message),
            Some(None) => false,
            None if filter.match_case => c.message.contains(text),
            None => c.message.to_lowercase().contains(&lower),
        }
    };
    all.iter()
        .filter(|c| reached.as_ref().is_none_or(|r| r.contains(c.id.as_str())))
        .filter(|c| filter.user.as_ref().is_none_or(|u| c.author == *u))
        .filter(|c| filter.since.is_none_or(|s| c.time >= now - s.secs()))
        .filter(|c| matches(c))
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
        let style = ui_style(theme::UI_FONT_SIZE);
        // HEAD's commit: its dot a ring (D-428).
        let head_commit = self.head.as_ref().and_then(|h| {
            self.all_refs
                .iter()
                .find(|r| r.kind == RefKind::Local && r.name == *h)
                .map(|r| r.commit.clone())
        });
        for i in first..last {
            let y = b.y + i as f32 * ROW;
            // The selection as a tree's (D-433): rounded, inset.
            if Some(i) == self.selected {
                let c = if focused {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c.get())
                        .rounded(4.0),
                );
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
            let ring = head_commit.as_deref() == Some(self.commits[i].id.as_str());
            let r = Rect::new(gx(g.lane) - dot / 2.0, mid - dot / 2.0, dot, dot);
            if ring {
                let r = Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0);
                cx.scene.quad(
                    Quad::fill(r, theme::PANEL.get())
                        .rounded(r.w / 2.0)
                        .border(2.0, lane_color(g.lane)),
                );
            } else {
                cx.scene
                    .quad(Quad::fill(r, lane_color(g.lane)).rounded(dot / 2.0));
            }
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
                        &relative_when(c, self.now),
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
            // Labels right-aligned in the subject column, as RustRover's:
            // the ref's icon and its name, muted (HEAD's branch bold).
            let mut lx = author_x - 8.0;
            if let Some(refs) = self.refs.get(&c.id) {
                for r in refs.iter().rev() {
                    let current = r.kind == RefKind::Local && self.head.as_deref() == Some(&r.name);
                    let icon = match r.kind {
                        RefKind::Tag => oxide_ui::icons::vcs_tag(),
                        _ if current => oxide_ui::icons::vcs_current_branch(),
                        _ => oxide_ui::icons::vcs_branch(),
                    };
                    let fg = theme::UI_TEXT_SECONDARY;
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
                        &style,
                        s,
                    );
                    let w = 14.0 + 3.0 + label.width / s;
                    lx -= w;
                    if lx < sx + 40.0 {
                        break;
                    }
                    let iy = ((y + (ROW - 14.0) / 2.0) * s).round() / s;
                    cx.text.paint_icon(cx.scene, icon, (lx, iy), 14.0, 0.9);
                    cx.text.paint_line(
                        cx.scene,
                        &label,
                        (lx + 17.0, y + (ROW - label.height / s) / 2.0),
                    );
                    lx -= 10.0;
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

/// Which part of the selected commit a `Details` shows (D-428), as
/// RustRover's panes: its changed files above, its message and author
/// below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Changes,
    Message,
}

/// The selected commit: its message, author, id and files.
pub struct Details {
    part: Part,
    commit: Option<Commit>,
    files: Vec<(char, PathBuf)>,
    root: PathBuf,
    /// The message wrapped (mono) and the author's line, for a width and
    /// scale (D-433).
    message: Option<(f32, f32, ShapedLine, ShapedLine)>,
    /// Where the file rows start (window y), as drawn.
    files_top: f32,
    selected: Option<usize>,
    icon_for: Rc<dyn Fn(&str) -> Icon>,
    requests: Requests,
}

const FILE_ROW: f32 = 22.0;
/// The message's margin, and the gap above the author's line.
const MESSAGE_PAD: f32 = 12.0;

impl Details {
    fn set(&mut self, commit: Option<Commit>, files: Vec<(char, PathBuf)>) {
        self.commit = commit;
        self.files = files;
        self.message = None;
        self.selected = None;
    }

    /// The message, in the editor's font wrapped to `width` (its subject
    /// bold), and the author's line under it (D-433).
    fn shape_message(
        &mut self,
        text: &mut oxide_render::TextSystem,
        width: f32,
        scale: f32,
    ) -> Option<&(f32, f32, ShapedLine, ShapedLine)> {
        let c = self.commit.as_ref()?;
        let width = (width - 2.0 * MESSAGE_PAD).max(40.0);
        if self
            .message
            .as_ref()
            .is_none_or(|m| m.0 != width || m.1 != scale)
        {
            let body = c.message.trim_end();
            let subject = body.find('\n').unwrap_or(body.len());
            let mono = oxide_render::TextStyle {
                family: theme::MONO_FONT.into(),
                size: 12.0,
                line_height: 1.5,
                cell_grid: false,
                weight: 400.0,
            };
            let fg = theme::UI_TEXT.get();
            let block = text.shape_block(
                body,
                &[
                    (
                        0..subject,
                        SpanStyle {
                            color: fg,
                            bold: true,
                            ..Default::default()
                        },
                    ),
                    (subject..body.len(), fg.into()),
                ],
                fg,
                &mono,
                scale,
                width,
            );
            let meta = format!(
                "{} <{}>  ·  {}",
                c.author,
                c.email,
                &c.id[..c.id.len().min(10)]
            );
            let secondary = theme::UI_TEXT_SECONDARY.get();
            let meta = text.shape_block(
                &meta,
                &[(0..meta.len(), secondary.into())],
                secondary,
                &ui_style(12.0),
                scale,
                width,
            );
            self.message = Some((width, scale, block, meta));
        }
        self.message.as_ref()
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
        self.message = None;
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

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        match self.part {
            Part::Changes => (0.0, self.files.len() as f32 * FILE_ROW + 12.0),
            // As tall as the message wrapped to the pane (D-433).
            Part::Message => {
                let s = cx.scale;
                let h = self
                    .shape_message(cx.text, width.unwrap_or(320.0), s)
                    .map_or(18.0, |(_, _, block, meta)| {
                        (block.height + meta.height) / s + MESSAGE_PAD
                    });
                (0.0, (h + 2.0 * MESSAGE_PAD).ceil())
            }
        }
    }

    fn accepts_focus(&self) -> bool {
        self.part == Part::Changes
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.commit.is_none() {
            // RustRover's placeholders, centred in the pane.
            let what = match self.part {
                Part::Changes => "Select commit to view changes",
                Part::Message => "Commit details",
            };
            let l = cx.text.shape_line(
                what,
                &[],
                theme::TEXT_MUTED.get(),
                &ui_style(theme::UI_FONT_SIZE),
                s,
            );
            let view = cx.scene.current_clip().intersect(&b);
            let (vx, vy, vw, vh) = if view.w > 0.0 && view.h > 0.0 {
                (view.x, view.y, view.w, view.h)
            } else {
                (b.x, b.y, b.w, b.h)
            };
            cx.text.paint_line(
                cx.scene,
                &l,
                (
                    (vx + (vw - l.width / s) / 2.0).max(b.x + 12.0),
                    vy + (vh - l.height / s) / 2.0,
                ),
            );
            return;
        }
        if self.part == Part::Message {
            // As measured for the width laid out (shaped now if it wasn't).
            let shaped = match &self.message {
                Some(m) if m.1 == s => Some(m.clone()),
                _ => self.shape_message(cx.text, b.w, s).cloned(),
            };
            if let Some((_, _, block, meta)) = shaped {
                let x = b.x + MESSAGE_PAD;
                let y = ((b.y + MESSAGE_PAD) * s).round() / s;
                cx.text.paint_line(cx.scene, &block, (x, y));
                let y = ((y + block.height / s + MESSAGE_PAD) * s).round() / s;
                cx.text.paint_line(cx.scene, &meta, (x, y));
            }
            return;
        }
        let y = b.y + 6.0;
        self.files_top = y;
        let focused = cx.is_focused();
        for (i, (k, path)) in self.files.iter().enumerate() {
            let ry = y + i as f32 * FILE_ROW;
            if Some(i) == self.selected {
                let col = if focused {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                };
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(b.x + 4.0, ry + 1.0, b.w - 8.0, FILE_ROW - 2.0),
                        col.get(),
                    )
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
            Event::MouseDown { .. } if self.part == Part::Message => true,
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
        if n == 0 || self.part == Part::Message {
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

/// The Git window's pages, its header's tabs (D-428), as RustRover's: the
/// Log, the Console (the git commands run) and the Worktrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Log,
    Console,
    Worktrees,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Log => "Log",
            Page::Console => "Console",
            Page::Worktrees => "Worktrees",
        }
    }

    fn index(self) -> usize {
        match self {
            Page::Log => 0,
            Page::Console => 1,
            Page::Worktrees => 2,
        }
    }
}

/// A click on the header's tabs.
enum TabEvent {
    Select(usize),
    Close(usize),
}

#[derive(Clone, Copy)]
struct Ids {
    view: WidgetId,
    /// The Branch, User and Paths filters (their choices follow the log).
    branch: WidgetId,
    user: WidgetId,
    /// The selected commit's files, and its message.
    changes: WidgetId,
    message: WidgetId,
    /// What holds the pages, and each page (by `Page::index`).
    deck: WidgetId,
    pages: [WidgetId; 3],
    empty: WidgetId,
    /// The branches pane: its tree, and the split it's the sized side of.
    branch_tree: WidgetId,
    branch_split: WidgetId,
    /// The split the details are the sized side of.
    details_split: WidgetId,
    toolbar: WidgetId,
    console: WidgetId,
    console_scroll: WidgetId,
    worktrees: WidgetId,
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
    /// The branches pane's asks (D-428).
    pane_events: crate::git_branches::PaneEvents,
    /// The branches pane's model (its tree view shows it, D-433).
    pane: crate::git_branches::Pane,
    /// What the branch field was typed to, not yet applied.
    branch_query: Rc<RefCell<Option<String>>>,
    pane_hidden: std::cell::Cell<bool>,
    /// The header's tabs: clicks, their bar, the pages open (in order)
    /// and the one shown.
    tab_events: Rc<RefCell<Vec<TabEvent>>>,
    tab_bar: Rc<std::cell::Cell<Option<WidgetId>>>,
    tabs: RefCell<(Vec<Page>, Page)>,
    tabs_dirty: std::cell::Cell<bool>,
    worktree_requests: crate::git_worktrees::Requests,
    /// The Worktrees page has asked for its list.
    worktrees_asked: std::cell::Cell<bool>,
    console_cleared: Rc<RefCell<bool>>,
    /// The toolbar's Show Details, clicked.
    details_toggle: Rc<std::cell::Cell<bool>>,
}

/// The repository's top folders (not hidden ones), for the Paths filter.
fn top_folders(root: &std::path::Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

impl Log {
    pub fn new() -> Self {
        Self {
            requests: Rc::default(),
            ids: Rc::default(),
            filter: Rc::default(),
            filter_dirty: Rc::default(),
            choices: Rc::default(),
            pane_events: Rc::default(),
            pane: Rc::default(),
            branch_query: Rc::default(),
            pane_hidden: Default::default(),
            tab_events: Rc::default(),
            tab_bar: Rc::default(),
            tabs: RefCell::new((vec![Page::Log, Page::Console, Page::Worktrees], Page::Log)),
            tabs_dirty: std::cell::Cell::new(true),
            worktree_requests: Rc::default(),
            worktrees_asked: Default::default(),
            console_cleared: Rc::default(),
            details_toggle: Rc::default(),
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
        let (pane_events, branch_query) = (self.pane_events.clone(), self.branch_query.clone());
        let pane = self.pane.clone();
        let (tab_events, tab_bar) = (self.tab_events.clone(), self.tab_bar.clone());
        let (worktree_requests, console_cleared) =
            (self.worktree_requests.clone(), self.console_cleared.clone());
        let details_toggle = self.details_toggle.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "git".into(),
            title: "Git".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_vcs().clone()),
            stripe_label: "Gi".into(),
            keys: Some("cmd+9".into()),
            open: false,
            title_widget: None,
            // Its pages' tabs: Log, Console, Worktrees (D-428).
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let (sel, close) = (tab_events.clone(), tab_events.clone());
                let bar = tree.add(
                    oxide_ui::kit::widgets::TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabEvent::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabEvent::Close(i))),
                );
                tab_bar.set(Some(bar));
                bar
            })),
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
                let row_style = Style {
                    flex_direction: FlexDirection::Row,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                };
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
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
                let empty = crate::commit::no_repository(tree, column, move |_| {
                    r.borrow_mut().push(Request::Init)
                });
                // A hairline under the header (D-433), as the Run window's.
                crate::build::hairline(tree, column, false);
                let deck = tree.add_child(column, Panel::new(fill(1.0)));

                // ── The Log page (D-428): the branches' toolbar and pane,
                // the log, and the selected commit's changes and details.
                let log_page = tree.add_child(deck, Panel::new(row_style.clone()));
                let (pe, pn) = (pane_events.clone(), pane.clone());
                let toolbar = tree.add_child(
                    log_page,
                    IconBar::new(crate::git_branches::toolbar_buttons())
                        .vertical()
                        .groups(&[1, 4, 1, 2, 2])
                        .on_click(move |_, i| {
                            let sel = pn.borrow().selected_branch();
                            if let Some(e) = crate::git_branches::toolbar_event(i, sel) {
                                pe.borrow_mut().push(e);
                            } else if i == crate::git_branches::EXPAND
                                || i == crate::git_branches::COLLAPSE
                            {
                                pe.borrow_mut().push(crate::git_branches::PaneEvent::Expand(
                                    i == crate::git_branches::EXPAND,
                                ));
                            }
                        }),
                );
                // A hairline between the toolbar and the panes (D-433).
                crate::build::hairline(tree, log_page, true);
                let rest = tree.add_child(log_page, Panel::new(row_style.clone()));
                // The branches: "Branch or tag", then the tree.
                let branches_col = tree.add(Panel::new(fill(1.0)));
                let field = tree.add_child(
                    branches_col,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(6.0),
                            right: LengthPercentage::length(6.0),
                            top: LengthPercentage::length(2.0),
                            bottom: LengthPercentage::length(4.0),
                        },
                        ..Default::default()
                    }),
                );
                let bq = branch_query.clone();
                tree.add_child(
                    field,
                    SearchField::new("Branch or tag").on_change(move |_, t| {
                        *bq.borrow_mut() = Some(t.to_string());
                    }),
                );
                // The tree (D-433): a `TreeView`, as every tool window's.
                let tree_box = tree.add_child(branches_col, Panel::new(fill(1.0)));
                let branch_tree =
                    tree.add_child(tree_box, crate::git_branches::view(&pane, &pane_events));
                // The log: its filters, then its rows.
                let center = tree.add(Panel::new(fill(1.0)));
                let bar = tree.add_child(
                    center,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_shrink: 0.0,
                        align_items: AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(4.0),
                            height: LengthPercentage::length(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(6.0),
                            right: LengthPercentage::length(4.0),
                            top: LengthPercentage::length(2.0),
                            bottom: LengthPercentage::length(4.0),
                        },
                        ..Default::default()
                    }),
                );
                let text_box = tree.add_child(
                    bar,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        flex_shrink: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(120.0),
                            height: LengthPercentageAuto::auto(),
                        },
                        max_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(260.0),
                            height: LengthPercentageAuto::auto(),
                        },
                        ..Default::default()
                    }),
                );
                let (f, d) = (filter.clone(), dirty.clone());
                let (f2, d2) = (filter.clone(), dirty.clone());
                tree.add_child(
                    text_box,
                    SearchField::new("Text or hash")
                        .toggle(oxide_ui::icons::inline_regex().clone(), "Regex", false)
                        .toggle(
                            oxide_ui::icons::inline_match_case().clone(),
                            "Match Case",
                            false,
                        )
                        .on_toggle(move |_, i, on| {
                            let mut f = f2.borrow_mut();
                            if i == 0 {
                                f.regex = on;
                            } else {
                                f.match_case = on;
                            }
                            d2.set(true);
                        })
                        .on_change(move |_, text| {
                            f.borrow_mut().text = text.trim().to_string();
                            d.set(true);
                        }),
                );
                let (f, d, c) = (filter.clone(), dirty.clone(), choices.clone());
                let branch = tree.add_child(
                    bar,
                    PopUpButton::new(vec!["Branch".into()], 0)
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
                    PopUpButton::new(vec!["User".into()], 0)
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
                            "Date".into(),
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
                // Paths: the repository's top folders (D-428).
                let folders = top_folders(&root);
                let mut options = vec!["Paths".to_string()];
                options.extend(folders.iter().map(|p| format!("Paths: {p}")));
                let (f, d) = (filter.clone(), dirty.clone());
                tree.add_child(
                    bar,
                    PopUpButton::new(options, 0)
                        .flat()
                        .chevron()
                        .on_change(move |_, i| {
                            f.borrow_mut().paths = i
                                .checked_sub(1)
                                .and_then(|k| folders.get(k).cloned())
                                .into_iter()
                                .collect();
                            d.set(true);
                        }),
                );
                // Right: Refresh, and the details shown or not.
                let actions_box = tree.add_child(
                    bar,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        margin: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentageAuto::auto(),
                            right: LengthPercentageAuto::length(0.0),
                            top: LengthPercentageAuto::length(0.0),
                            bottom: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let (r, dt) = (requests.clone(), details_toggle.clone());
                tree.add_child(
                    actions_box,
                    IconBar::new(vec![
                        (oxide_ui::icons::refresh().clone(), "Refresh".into()),
                        (
                            oxide_ui::icons::split_right().clone(),
                            "Show Details".into(),
                        ),
                    ])
                    .on_click(move |_, i| {
                        if i == 0 {
                            r.borrow_mut().push(Request::Refresh);
                        } else {
                            dt.set(true);
                        }
                    }),
                );
                let (scroll, doc) = scroll_view(tree, center, Style::default());
                // A hairline under the filters once the log is scrolled
                // (D-433).
                if let Some(s) = tree.get_mut_quiet::<ScrollView>(scroll) {
                    s.set_top_hairline(true);
                }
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
                // The details: the commit's changes, its message below.
                let right = tree.add(Panel::new(fill(1.0)));
                let changes_col = tree.add(Panel::new(fill(1.0)));
                let changes_cell: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
                let cc = changes_cell.clone();
                tree.add_child(
                    changes_col,
                    IconBar::new(vec![(
                        oxide_ui::icons::vcs_diff().clone(),
                        "Show Diff".into(),
                    )])
                    .on_click(move |cx, _| {
                        if let Some(c) = cc.get()
                            && let Some(d) = cx.widget_mut::<Details>(c)
                            && let Some(i) = d.selected
                        {
                            d.open(i);
                        }
                    }),
                );
                let (scroll, doc) = scroll_view(tree, changes_col, Style::default());
                if let Some(s) = tree.get_mut_quiet::<ScrollView>(scroll) {
                    s.set_top_hairline(true);
                }
                let details = |part| Details {
                    part,
                    commit: None,
                    files: Vec::new(),
                    root: root.clone(),
                    message: None,
                    files_top: 0.0,
                    selected: None,
                    icon_for: icon_for.clone(),
                    requests: requests.clone(),
                };
                let changes = tree.add_child(doc, details(Part::Changes));
                changes_cell.set(Some(changes));
                let message_col = tree.add(Panel::new(fill(1.0)));
                let (_, doc) = scroll_view(tree, message_col, Style::default());
                let message = tree.add_child(doc, details(Part::Message));
                oxide_ui::kit::widgets::split(
                    tree,
                    right,
                    changes_col,
                    message_col,
                    oxide_ui::kit::widgets::SplitOptions {
                        min: 40.0,
                        ..oxide_ui::kit::widgets::SplitOptions::new(
                            oxide_ui::kit::widgets::Axis::Vertical,
                            oxide_ui::kit::widgets::Side::Trailing,
                            120.0,
                        )
                    },
                );
                let inner = tree.add(Panel::new(row_style.clone()));
                let details_split = oxide_ui::kit::widgets::split(
                    tree,
                    inner,
                    center,
                    right,
                    oxide_ui::kit::widgets::SplitOptions {
                        min: 160.0,
                        ..oxide_ui::kit::widgets::SplitOptions::new(
                            oxide_ui::kit::widgets::Axis::Horizontal,
                            oxide_ui::kit::widgets::Side::Trailing,
                            320.0,
                        )
                    },
                );
                let branch_split = oxide_ui::kit::widgets::split(
                    tree,
                    rest,
                    branches_col,
                    inner,
                    oxide_ui::kit::widgets::SplitOptions {
                        min: 140.0,
                        ..oxide_ui::kit::widgets::SplitOptions::new(
                            oxide_ui::kit::widgets::Axis::Horizontal,
                            oxide_ui::kit::widgets::Side::Leading,
                            240.0,
                        )
                    },
                );

                // ── The Console and Worktrees pages (D-428).
                let (console_page, console, console_scroll) =
                    crate::git_console::page(tree, console_cleared.clone());
                tree.append(deck, console_page);
                tree.set_hidden(console_page, true);
                let (worktrees_page, worktrees) =
                    crate::git_worktrees::page(tree, worktree_requests.clone());
                tree.append(deck, worktrees_page);
                tree.set_hidden(worktrees_page, true);

                *ids.borrow_mut() = Some(Ids {
                    view,
                    branch,
                    user,
                    changes,
                    message,
                    deck,
                    pages: [log_page, console_page, worktrees_page],
                    empty,
                    branch_tree,
                    branch_split,
                    details_split,
                    toolbar,
                    console,
                    console_scroll,
                    worktrees,
                });
                column
            }),
        }
    }

    /// Whether there's a repository: the log, or Create Git Repository…
    /// (D-158).
    pub fn set_repository(&self, tree: &mut WidgetTree, has: bool) {
        if let Some(ids) = *self.ids.borrow() {
            crate::commit::show_repository(tree, &[ids.deck], ids.empty, has);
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
                    let mut options = vec![what.to_string()];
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
        for part in [ids.changes, ids.message] {
            if let Some(d) = tree.get_mut::<Details>(part) {
                d.set(commit.clone(), files.clone());
            }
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

    /// The branches (D-428): the pane's tree follows them, and the
    /// popup's remembered favorites.
    pub fn set_branches(
        &self,
        tree: &mut WidgetTree,
        b: &oxide_git::Branches,
        memory: &crate::branches::model::Memory,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        self.pane.borrow_mut().set(b, memory);
        self.sync_branch_view(tree, &ids);
    }

    /// The worktrees git listed (D-428).
    pub fn set_worktrees(
        &self,
        tree: &mut WidgetTree,
        result: Result<Vec<oxide_git::worktree::Listed>, String>,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(w) = tree.get_mut::<crate::git_worktrees::WorktreeList>(ids.worktrees) {
            w.set(result);
        }
    }

    /// Show a page, its tab opened again if it was closed (Show Git
    /// Console, Show Worktrees).
    pub fn show_page(&self, page: Page) {
        let mut t = self.tabs.borrow_mut();
        if !t.0.contains(&page) {
            t.0.push(page);
            t.0.sort_by_key(|p| p.index());
        }
        t.1 = page;
        self.tabs_dirty.set(true);
    }

    /// The tabs and pages as `tabs` says (each frame, when it changed).
    fn sync_tabs(&self, tree: &mut WidgetTree, ids: &Ids) {
        // Clicks on the tabs.
        let events: Vec<TabEvent> = self.tab_events.borrow_mut().drain(..).collect();
        for e in events {
            let mut t = self.tabs.borrow_mut();
            match e {
                TabEvent::Select(i) => {
                    if let Some(&p) = t.0.get(i) {
                        t.1 = p;
                    }
                }
                TabEvent::Close(i) => {
                    if t.0.get(i).is_some_and(|p| *p != Page::Log) {
                        let p = t.0.remove(i);
                        if t.1 == p {
                            t.1 = Page::Log;
                        }
                    }
                }
            }
            self.tabs_dirty.set(true);
        }
        if !self.tabs_dirty.replace(false) {
            return;
        }
        let (open, shown) = self.tabs.borrow().clone();
        if let Some(bar) = self.tab_bar.get()
            && let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::TabBar>(bar)
        {
            let items = open
                .iter()
                .map(|p| oxide_ui::kit::widgets::TabItem {
                    title: p.title().into(),
                    fixed: *p == Page::Log,
                    ..Default::default()
                })
                .collect();
            b.set_tabs(items, open.iter().position(|p| *p == shown));
        }
        for p in [Page::Log, Page::Console, Page::Worktrees] {
            let page = ids.pages[p.index()];
            if tree.is_hidden(page) != (p != shown) {
                tree.set_hidden(page, p != shown);
            }
        }
        // The Worktrees ask for their list the first time they show.
        if shown == Page::Worktrees && !self.worktrees_asked.replace(true) {
            self.requests
                .borrow_mut()
                .push(Request::Worktree(crate::git_worktrees::Request::Refresh));
        }
        tree.set_needs_layout();
    }

    /// The branches pane's asks: the log filtered or moved to a branch,
    /// the pane hidden, operations for the workbench.
    fn sync_pane(&self, tree: &mut WidgetTree, ids: &Ids) {
        if let Some(q) = self.branch_query.borrow_mut().take() {
            self.pane.borrow_mut().set_query(&q);
            self.sync_branch_view(tree, ids);
        }
        // A choice in a branch's menu: its operation for the workbench.
        let menu = self.pane.borrow_mut().take_menu();
        if let Some((overlay, chosen, ops)) = menu {
            match chosen.get() {
                Some(i) => {
                    tree.close_overlay(overlay);
                    if let Some(op) = ops.get(i).cloned() {
                        self.requests
                            .borrow_mut()
                            .push(Request::Branch(crate::branches::popup::Outcome::Op(op)));
                    }
                }
                None if tree.is_overlay(overlay) => {
                    self.pane.borrow_mut().put_menu((overlay, chosen, ops));
                }
                None => {}
            }
        }
        let events: Vec<crate::git_branches::PaneEvent> =
            self.pane_events.borrow_mut().drain(..).collect();
        for e in events {
            use crate::git_branches::PaneEvent;
            match e {
                PaneEvent::Filter(Some(b)) => self.show_branch(tree, &b),
                PaneEvent::Filter(None) => self.show_branch_all(tree),
                PaneEvent::Navigate(b) => {
                    let head = tree.get_mut_quiet::<LogView>(ids.view).and_then(|v| {
                        v.all_refs
                            .iter()
                            .find(|r| r.name == b)
                            .map(|r| r.commit.clone())
                    });
                    if let Some(id) = head {
                        self.select(tree, &id);
                    }
                }
                PaneEvent::Outcome(o) => self.requests.borrow_mut().push(Request::Branch(o)),
                PaneEvent::Expand(open) => {
                    if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(ids.branch_tree)
                    {
                        if open {
                            v.expand_all();
                        } else {
                            v.collapse_all();
                        }
                        let f = tree.frame(ids.branch_tree);
                        tree.invalidate(f);
                    }
                }
                PaneEvent::Toggle => {
                    let hide = !self.pane_hidden.get();
                    self.pane_hidden.set(hide);
                    oxide_ui::kit::widgets::set_pane_visible(tree, ids.branch_split, !hide, true);
                    if let Some(bar) = tree.get_mut::<IconBar>(ids.toolbar) {
                        bar.set_icon(
                            crate::git_branches::HIDE,
                            if hide {
                                oxide_ui::icons::general_right().clone()
                            } else {
                                oxide_ui::icons::general_left().clone()
                            },
                            if hide {
                                "Show Branches"
                            } else {
                                "Hide Branches"
                            },
                        );
                    }
                }
            }
        }
        if self.details_toggle.replace(false) {
            let shown = oxide_ui::kit::widgets::is_pane_visible(tree, ids.details_split);
            oxide_ui::kit::widgets::set_pane_visible(tree, ids.details_split, !shown, true);
        }
    }

    /// The branches' tree caught up with the pane, if it changed.
    fn sync_branch_view(&self, tree: &mut WidgetTree, ids: &Ids) {
        if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(ids.branch_tree)
            && crate::git_branches::sync_view(&self.pane, v)
        {
            let f = tree.frame(ids.branch_tree);
            tree.invalidate(f);
        }
    }

    /// The console caught up with the commands run (following the end if
    /// it was there); Clear All.
    fn sync_console(&self, tree: &mut WidgetTree, ids: &Ids) {
        if std::mem::take(&mut *self.console_cleared.borrow_mut()) {
            oxide_git::console::clear();
        }
        if tree.is_hidden(ids.pages[Page::Console.index()]) {
            return;
        }
        let offset = i64::from(oxide_ui::local_utc_offset());
        let changed = tree
            .get_mut_quiet::<crate::git_console::ConsoleView>(ids.console)
            .is_some_and(|c| c.update(offset));
        if changed {
            let at_end = {
                let v = tree.frame(ids.console);
                let s = tree.frame(ids.console_scroll);
                v.y + v.h <= s.y + s.h + 24.0
            };
            // Measured again: more lines.
            let _ = tree.get_mut::<crate::git_console::ConsoleView>(ids.console);
            let f = tree.frame(ids.console);
            tree.invalidate(f);
            if at_end {
                let end = Rect::new(f.x, f.y + f.h.max(1.0) - 1.0, f.w, 1.0);
                tree.reveal_rect(ids.console, end);
            }
        }
        let asks: Vec<crate::git_worktrees::Request> =
            self.worktree_requests.borrow_mut().drain(..).collect();
        self.requests
            .borrow_mut()
            .extend(asks.into_iter().map(Request::Worktree));
    }

    /// The Branch filter back to All.
    fn show_branch_all(&self, tree: &mut WidgetTree) {
        self.filter.borrow_mut().branch = None;
        self.filter_dirty.set(true);
        if let Some(ids) = *self.ids.borrow()
            && let Some(p) = tree.get_mut::<PopUpButton>(ids.branch)
        {
            p.set_selected(0);
        }
    }

    /// Each frame: the tabs, the branches pane and the console; a changed
    /// filter applied to the log (D-309).
    pub fn sync(&self, tree: &mut WidgetTree) {
        if let Some(ids) = *self.ids.borrow() {
            self.sync_tabs(tree, &ids);
            self.sync_pane(tree, &ids);
            self.sync_console(tree, &ids);
        }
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
        // `.*` and `Cc` (D-428): a pattern, any case or as typed; one half
        // typed (not a pattern yet) keeps nothing.
        let re = |t: &str, case: bool| Filter {
            text: t.into(),
            regex: true,
            match_case: case,
            ..Default::default()
        };
        assert_eq!(ids(re("^(add|fix) ", false)), ["o1bb", "m1aa"]);
        assert_eq!(ids(re("^(add|fix) ", true)), Vec::<String>::new());
        assert!(ids(re("(unclosed", false)).is_empty());
        assert_eq!(
            ids(Filter {
                text: "Parser".into(),
                match_case: true,
                ..Default::default()
            }),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(Filter {
                text: "parser".into(),
                match_case: true,
                ..Default::default()
            }),
            ["m2aa", "m1aa"]
        );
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
