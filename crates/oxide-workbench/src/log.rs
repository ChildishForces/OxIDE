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
use oxide_ui::tree::FileTree;
use oxide_vcs::{Commit, FileStatus, GraphRow, Ref, RefKind, StatusKind, When};

use crate::log_changes::{self, ChangeOp};
use crate::{Anchor, ToolWindow};

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// A commit was selected: load its files.
    Select(String),
    /// Show what `commit` changed in `path` (against `parent`); `files`,
    /// all it changed, to move through (D-661).
    Diff {
        commit: String,
        parent: Option<String>,
        path: PathBuf,
        files: Vec<PathBuf>,
    },
    /// Create Git Repository… (D-158).
    Init,
    /// Search the whole history (D-312).
    Query(oxide_vcs::LogQuery),
    /// A branch operation from the branches pane (D-428), as the Branches
    /// popup's.
    Branch(crate::branches::popup::Outcome),
    /// The Worktrees page's (D-428).
    Worktree(crate::git_worktrees::Request),
    /// The Operations page's.
    Operation(crate::operations::Request),
    /// Load the log again (the toolbar's Refresh).
    Refresh,
    /// A file named in the Console clicked: opened, at a line and column
    /// (0-based) when it names them.
    Open {
        path: PathBuf,
        at: Option<(u32, u32)>,
    },
    /// A commit's context menu (D-658).
    Commit(CommitOp),
    /// A commit selected in History tab `history` (D-659): load its files.
    HistorySelect { history: u32, commit: String },
    /// Several commits selected (S24, IntelliJ's): their changes combined.
    /// Each is (id, first parent), newest first.
    SelectMany(Vec<(String, Option<String>)>),
    /// The same in History or Compare tab `history`.
    HistorySelectMany {
        history: u32,
        commits: Vec<(String, Option<String>)>,
    },
    /// A file of combined changes opened (S24): every file's versions
    /// (commit, the version before), to move through, and the one opened.
    CombinedDiff {
        files: Vec<(String, Option<String>, PathBuf)>,
        at: usize,
    },
    /// A merge's resolved file opened (S24): the versions at its first
    /// parent, the merge and its second parent, side by side.
    MergeDiff {
        commit: String,
        parents: Vec<String>,
        path: PathBuf,
    },
    /// The changes' View Options (S24): its menu at this point.
    DetailsOptions((f32, f32)),
    /// The log's View Options (S24): its menu at this point.
    LogOptions((f32, f32)),
    /// A file selected in a changes tree (S24): its diff previewed.
    Preview(WidgetId),
    /// A Compare tab's Swap Branches (S24).
    SwapCompare(u32),
    /// A Compare tab's Show Diff (S24): all its commits' changes.
    CompareAll(u32),
    /// A right-click on a commit's file (D-660): its menu at `at`.
    FileMenu {
        commit: String,
        parent: Option<String>,
        path: PathBuf,
        at: (f32, f32),
        /// The changes' tree (for the files selected with it; D-665).
        tree: Option<WidgetId>,
    },
}

/// What a commit's context menu asked for (D-658), as IntelliJ's log's.
#[derive(Clone, Debug, PartialEq)]
pub enum CommitOp {
    /// Copy Revision Number: the selected commits' hashes, oldest first.
    CopyRevision(Vec<String>),
    /// Open on GitHub (S15): the commit's page.
    OpenOnGitHub(String),
    /// Checkout Revision (a detached `HEAD`).
    Checkout(String),
    /// Compare with Local: what differs between it and the working tree.
    CompareWithLocal(String),
    /// Compare Versions: two commits' differences, `old` the older.
    CompareVersions {
        old: String,
        new: String,
    },
    NewBranch(String),
    NewTag(String),
    /// Cherry-Pick (D-663): oldest first.
    CherryPick(Vec<String>),
    /// Revert Commit: newest first.
    Revert(Vec<String>),
    /// Undo Commit: `HEAD`'s.
    Undo(String),
    /// Reset Current Branch to Here…
    Reset(String),
    /// Edit Commit Message…, with its message now.
    EditMessage {
        id: String,
        message: String,
    },
    /// Fixup… and Squash Into…: a commit of what's staged, to squash into
    /// this one (its subject).
    FixupInto {
        subject: String,
        squash: bool,
    },
    /// Drop Commits.
    Drop(Vec<String>),
    /// Squash Commits…: oldest first, their messages joined.
    Squash {
        ids: Vec<String>,
        message: String,
    },
    /// Interactively Rebase from Here… (D-664).
    InteractiveRebase(String),
    /// Create Patch… (D-667): oldest first.
    CreatePatch(Vec<String>),
    /// Delete Tag (S19): a tag on the commit.
    DeleteTag(String),
    /// What's done with changes, in a system that rewrites them.
    Change(ChangeOp),
    /// Move a Branch Here…'s choice.
    BranchTo {
        name: String,
        id: String,
    },
}

impl CommitOp {
    /// A commit it's about (S16: its repository answers for it).
    pub fn commit(&self) -> Option<&str> {
        match self {
            CommitOp::CopyRevision(v)
            | CommitOp::CherryPick(v)
            | CommitOp::Revert(v)
            | CommitOp::Drop(v)
            | CommitOp::CreatePatch(v) => v.first().map(String::as_str),
            CommitOp::OpenOnGitHub(id)
            | CommitOp::Checkout(id)
            | CommitOp::CompareWithLocal(id)
            | CommitOp::NewBranch(id)
            | CommitOp::NewTag(id)
            | CommitOp::Undo(id)
            | CommitOp::Reset(id)
            | CommitOp::InteractiveRebase(id)
            | CommitOp::EditMessage { id, .. } => Some(id),
            CommitOp::CompareVersions { new, .. } => Some(new),
            CommitOp::BranchTo { id, .. } => Some(id),
            CommitOp::Change(op) => op.commit(),
            CommitOp::Squash { ids, .. } => ids.first().map(String::as_str),
            CommitOp::FixupInto { .. } | CommitOp::DeleteTag(_) => None,
        }
    }
}

/// A row of a commit's menu.
#[derive(Clone, Debug, PartialEq)]
enum MenuChoice {
    Op(CommitOp),
    /// Go to Parent Commit, Go to Child Commit.
    Parent,
    Child,
    /// A greyed row.
    Disabled,
}

type CommitMenu = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    Vec<MenuChoice>,
);

pub type Requests = Rc<RefCell<Vec<Request>>>;

/// The signed commits (S24): each one's `%G?`.
type Signed = Rc<RefCell<HashMap<String, char>>>;

/// The log's View Options (S24, IntelliJ's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogOptions {
    /// Only each commit's first label, and how many more.
    pub compact_refs: bool,
    /// Tags with their names (else just their icon).
    pub tag_names: bool,
    /// The date column: when committed, rather than authored.
    pub commit_time: bool,
    /// The columns shown.
    pub author: bool,
    pub date: bool,
    pub hash: bool,
    /// My commits bold, merges muted, the current branch's tinted.
    pub mine: bool,
    pub merges: bool,
    pub branch: bool,
}

impl Default for LogOptions {
    fn default() -> Self {
        Self {
            compact_refs: false,
            tag_names: true,
            commit_time: false,
            author: true,
            date: true,
            hash: false,
            mine: true,
            merges: true,
            branch: false,
        }
    }
}

/// What every commit list draws by (S24): the options, commit times
/// (when asked for) and the user's email.
#[derive(Clone, Default)]
pub struct Look {
    pub options: Rc<std::cell::Cell<LogOptions>>,
    pub times: Rc<RefCell<HashMap<String, i64>>>,
    pub me: Rc<RefCell<String>>,
    /// Bumped when the times or the user change: shaped again.
    pub generation: Rc<std::cell::Cell<u64>>,
}

/// The hash column's width.
const HASH_W: f32 = 80.0;

/// Issue navigation's links (S24), with a version bumped when the rules
/// change: the commit details' messages link by them.
pub type Linker = Rc<RefCell<(u64, crate::issue_links::Linker)>>;

/// A message's spans: the subject bold, links in the link colour and
/// underlined, the rest `fg`.
fn message_spans(
    len: usize,
    subject: usize,
    links: &[(std::ops::Range<usize>, String)],
    fg: Color,
) -> Vec<(std::ops::Range<usize>, SpanStyle)> {
    let mut cuts: Vec<usize> = vec![0, subject.min(len), len];
    for (r, _) in links {
        cuts.push(r.start.min(len));
        cuts.push(r.end.min(len));
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter(|w| w[0] < w[1])
        .map(|w| {
            let link = links.iter().any(|(r, _)| r.start <= w[0] && w[1] <= r.end);
            (
                w[0]..w[1],
                SpanStyle {
                    color: if link { theme::LINK.get() } else { fg },
                    bold: w[1] <= subject,
                    underline: link,
                    ..Default::default()
                },
            )
        })
        .collect()
}

const ROW: f32 = 22.0;
/// The Log page's toolbar line: "Branch or tag", the log's filters and the
/// details' buttons, each row this tall with its content centred, so the
/// fields (a small `SearchField`, 26 px) have `TOOLBAR_PAD` on every side
/// and the buttons line up with them.
const TOOLBAR_PAD: f32 = 6.0;
/// The column a Git window page's vertical toolbar goes in, under
/// `page` (a row): its first button on the Log's toolbar line, as the
/// fields. Every page's toolbar sits the same, so switching tabs leaves
/// the buttons in place; a hairline follows it (D-433).
pub(crate) fn toolbar_box(tree: &mut WidgetTree, page: WidgetId) -> WidgetId {
    tree.add_child(
        page,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(0.0),
                right: LengthPercentage::length(0.0),
                top: LengthPercentage::length(TOOLBAR_PAD),
                bottom: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    )
}

const FILTER_ROW: f32 = oxide_ui::kit::widgets::search_field::SMALL_HEIGHT + 2.0 * TOOLBAR_PAD;
const LANE: f32 = 12.0;
/// The first lane's centre from the log's left: clear of the selection's
/// rounded edge (inset 4 px), as RustRover's (D-436).
const GRAPH_X: f32 = 18.0;
const AUTHOR_W: f32 = 150.0;
const DATE_W: f32 = 130.0;

/// When a commit was, as RustRover's log shows it (D-428): `Moments ago`,
/// `11 minutes ago` within the hour, then `Today 10:28` and so on
/// (`Commit::when`).
pub fn relative_when(c: &Commit, now: i64) -> String {
    let ago = now - c.time;
    if !oxide_vcs::pretty_dates() {
        c.when(now)
    } else if (0..60).contains(&ago) {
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

/// What the Date filter keeps (D-312): the last day or week, or a
/// period chosen with Select… (D-436), from one day's start to another's
/// end (`YYYY-MM-DD`, local time), either open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Since {
    Day,
    Week,
    Range(Option<String>, Option<String>),
}

impl Since {
    /// The times it keeps (seconds since the epoch, both ends included),
    /// at `now`, the local zone `offset` seconds east of UTC.
    fn bounds(&self, now: i64, offset: i64) -> (Option<i64>, Option<i64>) {
        let day = |s: &Option<String>| {
            s.as_deref()
                .and_then(crate::log_filters::parse_day)
                .map(|d| d * 86_400 - offset)
        };
        match self {
            Since::Day => (Some(now - 86_400), None),
            Since::Week => (Some(now - 7 * 86_400), None),
            Since::Range(from, to) => (day(from), day(to).map(|t| t + 86_400 - 1)),
        }
    }

    /// The search's bounds.
    fn query(&self) -> (Option<When>, Option<When>) {
        match self {
            Since::Day => (Some(When::Ago(86_400)), None),
            Since::Week => (Some(When::Ago(7 * 86_400)), None),
            Since::Range(from, to) => (
                from.as_ref().map(|d| When::Local(format!("{d} 00:00:00"))),
                to.as_ref().map(|d| When::Local(format!("{d} 23:59:59"))),
            ),
        }
    }

    /// As the Date button shows it.
    pub fn title(&self) -> String {
        match self {
            Since::Day => "Last 24 hours".into(),
            Since::Week => "Last 7 days".into(),
            Since::Range(Some(a), Some(b)) => format!("{a} – {b}"),
            Since::Range(Some(a), None) => format!("since {a}"),
            Since::Range(None, Some(b)) => format!("until {b}"),
            Since::Range(None, None) => "any".into(),
        }
    }
}

/// What the log is filtered by (D-309, D-312).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Text in a commit's message, or the start of its hash.
    pub text: String,
    /// Branches' names (or `HEAD`): the commits any of them reaches
    /// (several since D-436).
    pub branches: Vec<String>,
    /// Authors, any of them; and the user git commits as ("me", D-436).
    pub users: Vec<String>,
    pub me: bool,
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
            && self.branches.is_empty()
            && self.users.is_empty()
            && !self.me
            && self.since.is_none()
            && self.paths.is_empty()
    }

    /// The search of the whole history.
    pub fn query(&self) -> oxide_vcs::LogQuery {
        let (since, until) = self.since.as_ref().map(Since::query).unwrap_or_default();
        oxide_vcs::LogQuery {
            text: self.text.clone(),
            branches: self.branches.clone(),
            users: self.users.clone(),
            me: self.me,
            since,
            until,
            paths: self.paths.clone(),
            regex: self.regex,
            match_case: self.match_case,
        }
    }
}

/// The commits of `all` that `filter` keeps, in order (as git would find
/// them, but for paths and "me", which need git); branches' heads from
/// `refs`, `HEAD`'s commit `head`; `now` for the date (seconds since the
/// epoch), the local zone `offset` seconds east of UTC.
pub fn filtered(
    all: &[Commit],
    refs: &[Ref],
    head: Option<&str>,
    filter: &Filter,
    now: i64,
    offset: i64,
) -> Vec<Commit> {
    if filter.is_empty() {
        return all.to_vec();
    }
    // The commits the branches reach, through the parents loaded.
    let reached: Option<std::collections::HashSet<&str>> =
        (!filter.branches.is_empty()).then(|| {
            let by_id: HashMap<&str, &Commit> = all.iter().map(|c| (c.id.as_str(), c)).collect();
            // A name's commit: a ref's, `HEAD`, or a commit id's start.
            let tip = |name: &str| -> Option<&str> {
                if name == "HEAD" {
                    return head;
                }
                refs.iter()
                    .find(|r| r.name == name)
                    .map(|r| r.commit.as_str())
                    .or_else(|| {
                        (name.len() >= 4)
                            .then(|| all.iter().find(|c| c.id.starts_with(name)))
                            .flatten()
                            .map(|c| c.id.as_str())
                    })
            };
            fn reach_from<'a>(
                by_id: &HashMap<&'a str, &'a Commit>,
                from: Vec<&'a str>,
            ) -> std::collections::HashSet<&'a str> {
                let mut seen = std::collections::HashSet::new();
                let mut todo = from;
                while let Some(id) = todo.pop() {
                    if seen.insert(id)
                        && let Some(c) = by_id.get(id)
                    {
                        todo.extend(c.parents.iter().map(String::as_str));
                    }
                }
                seen
            }

            let mut seen = std::collections::HashSet::new();
            let mut plain = Vec::new();
            for b in &filter.branches {
                // `a..b` (S19, git's): what `b` reaches and `a` doesn't.
                if let Some((a, b)) = b.split_once("..") {
                    let (a, b) = (a.trim_end_matches('.'), b.trim_start_matches('.'));
                    let a = if a.is_empty() { "HEAD" } else { a };
                    let b = if b.is_empty() { "HEAD" } else { b };
                    let not = reach_from(&by_id, tip(a).into_iter().collect());
                    seen.extend(
                        reach_from(&by_id, tip(b).into_iter().collect())
                            .into_iter()
                            .filter(|id| !not.contains(id)),
                    );
                } else if let Some(t) = tip(b) {
                    plain.push(t);
                }
            }
            seen.extend(reach_from(&by_id, plain));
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
        let own = c.change.as_ref().is_some_and(|c| c.id.starts_with(&lower));
        if text.is_empty() || c.id.starts_with(&lower) || own {
            return true;
        }
        match &pattern {
            Some(Some(re)) => re.is_match(&c.message),
            Some(None) => false,
            None if filter.match_case => c.message.contains(text),
            None => c.message.to_lowercase().contains(&lower),
        }
    };
    let (from, to) = filter
        .since
        .as_ref()
        .map(|s| s.bounds(now, offset))
        .unwrap_or_default();
    all.iter()
        .filter(|c| reached.as_ref().is_none_or(|r| r.contains(c.id.as_str())))
        .filter(|c| filter.users.is_empty() || filter.users.contains(&c.author))
        .filter(|c| from.is_none_or(|f| c.time >= f) && to.is_none_or(|t| c.time <= t))
        .filter(|c| matches(c))
        .cloned()
        .collect()
}

pub struct LogView {
    /// The repository has a GitHub remote (S15): Open on GitHub enabled.
    github: Rc<std::cell::Cell<bool>>,
    shared_only: Rc<std::cell::Cell<bool>>,
    patches: Rc<std::cell::Cell<bool>>,
    /// The signed commits (S24) and each one's `%G?`, shared by the log
    /// and its tabs.
    signed: Signed,
    /// The View Options (S24), and those it was last drawn with.
    look: Look,
    seen: LogOptions,
    seen_gen: u64,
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
    /// The other commits selected (⌘-click, ⇧-click; D-658), by id.
    marked: Vec<String>,
    /// `HEAD`'s commit and the loaded commits it reaches (D-663: what's
    /// on the current branch).
    head_id: Option<String>,
    on_branch: std::collections::HashSet<String>,
    /// The commit menu open, and where the last was opened.
    menu: Option<CommitMenu>,
    menu_at: (f32, f32),
    shaped: HashMap<usize, (f32, ShapedLine, ShapedLine, ShapedLine, ShapedLine)>,
    requests: Requests,
    now: i64,
}

/// What the details say of a change: its id, and what's particular.
fn change_notes(change: &oxide_vcs::LogChange) -> String {
    let mut out = format!("  ·  change {}", change.short_id());
    for (on, note) in [
        (change.current, "The current change: your files are in it"),
        (change.conflict, "It has files in conflict"),
        (change.empty, "It changes no file"),
        (
            change.divergent,
            "Rewritten in two ways at once: another commit has the same change ID",
        ),
        (change.fixed, "Can't be rewritten: others may have it"),
    ] {
        if on {
            out.push('\n');
            out.push_str(note);
        }
    }
    out
}

const PATCH: &str = "Create Patch\u{2026}";

/// Whether a row of the commits' menu is only Git's: history rewritten,
/// patches, tags, GitHub.
fn only_git(title: &str) -> bool {
    const TITLES: &[&str] = &[
        PATCH,
        "Cherry-Pick",
        "Reset Current Branch to Here\u{2026}",
        "Revert Commit",
        "Undo Commit\u{2026}",
        "Edit Commit Message\u{2026}",
        "Fixup\u{2026}",
        "Squash Into\u{2026}",
        "Drop Commits",
        "Squash Commits\u{2026}",
        "Interactively Rebase from Here\u{2026}",
        "New Tag\u{2026}",
        "Open on GitHub",
    ];
    TITLES.contains(&title) || title.starts_with("Delete Tag '")
}

impl LogView {
    fn new(
        requests: Requests,
        [github, shared_only, patches]: [Rc<std::cell::Cell<bool>>; 3],
        signed: Signed,
        look: Look,
    ) -> Self {
        LogView {
            github,
            shared_only,
            patches,
            signed,
            seen: look.options.get(),
            seen_gen: look.generation.get(),
            look,
            all: Vec::new(),
            all_refs: Vec::new(),
            filter: Filter::default(),
            found: None,
            commits: Vec::new(),
            graph: Vec::new(),
            refs: HashMap::new(),
            head: None,
            selected: None,
            marked: Vec::new(),
            head_id: None,
            on_branch: Default::default(),
            menu: None,
            menu_at: (0.0, 0.0),
            shaped: HashMap::new(),
            requests,
            now: 0,
        }
    }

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
        // What's on the branch, again for the new history.
        self.on_branch.clear();
        let h = self.head_id.take();
        self.set_head_id(h);
        self.refilter();
        true
    }

    /// Whether any of `ids` is on a remote branch (pushed), as far as the
    /// loaded history shows.
    fn pushed(&self, ids: &[String]) -> bool {
        let by_id: HashMap<&str, &Commit> = self.all.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut stack: Vec<String> = self
            .all_refs
            .iter()
            .filter(|r| r.kind == RefKind::Remote)
            .map(|r| r.commit.clone())
            .collect();
        while let Some(id) = stack.pop() {
            if ids.contains(&id) {
                return true;
            }
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(c) = by_id.get(id.as_str()) {
                stack.extend(c.parents.iter().cloned());
            }
        }
        false
    }

    /// Filtered again (after the log or the filter changed): the
    /// selection kept if it's still shown.
    fn refilter(&mut self) {
        let selected = self
            .selected
            .and_then(|i| self.commits.get(i))
            .map(|c| (c.id.clone(), c.change.as_ref().map(|c| c.id.clone())));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.commits = match &self.found {
            _ if self.filter.is_empty() => self.all.clone(),
            Some((f, found)) if *f == self.filter => found.clone(),
            // Git hasn't answered: the loaded history, filtered here.
            // Paths and "me" need git: nothing until it answers.
            _ if !self.filter.paths.is_empty() || self.filter.me => Vec::new(),
            _ => {
                let head = self.head.as_ref().and_then(|h| {
                    self.all_refs
                        .iter()
                        .find(|r| r.kind == RefKind::Local && r.name == *h)
                        .map(|r| r.commit.as_str())
                });
                let offset = i64::from(oxide_ui::local_utc_offset());
                filtered(&self.all, &self.all_refs, head, &self.filter, now, offset)
            }
        };
        // Filtered, the graph joins only commits that show: edges to ones
        // left out would hang (D-309).
        self.graph = if self.filter.is_empty() {
            oxide_vcs::graph(&self.commits)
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
            oxide_vcs::graph(&joined)
        };
        // A change rewritten is still the one selected.
        self.selected = selected.and_then(|(id, change)| {
            let mut all = self.commits.iter();
            let same = |c: &Commit| {
                change.is_some() && c.change.as_ref().map(|c| &c.id) == change.as_ref()
            };
            let found = all.position(|c| c.id == id);
            found.or_else(|| self.commits.iter().position(same))
        });
        let shown: std::collections::HashSet<&str> =
            self.commits.iter().map(|c| c.id.as_str()).collect();
        self.marked.retain(|id| shown.contains(id.as_str()));
        self.shaped.clear();
        self.now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
    }

    /// Whether row `i` is selected.
    fn is_selected(&self, i: usize) -> bool {
        Some(i) == self.selected
            || self
                .commits
                .get(i)
                .is_some_and(|c| self.marked.contains(&c.id))
    }

    /// What the selection asks for (S24): one commit's files, or several
    /// commits' changes combined.
    fn announce(&self) {
        let rows = self.selection();
        let r = if rows.len() > 1 {
            Request::SelectMany(
                rows.iter()
                    .map(|i| {
                        let c = &self.commits[*i];
                        (c.id.clone(), c.parents.first().cloned())
                    })
                    .collect(),
            )
        } else if let Some(c) = self.selected.and_then(|i| self.commits.get(i)) {
            Request::Select(c.id.clone())
        } else {
            return;
        };
        self.requests.borrow_mut().push(r);
    }

    /// Every commit selected (a Compare tab's Show Diff, S24).
    fn select_all(&mut self) {
        if self.commits.is_empty() {
            return;
        }
        self.selected = Some(0);
        self.marked = self.commits[1..].iter().map(|c| c.id.clone()).collect();
        self.announce();
    }

    /// The selected commits' rows, top (newest) first.
    fn selection(&self) -> Vec<usize> {
        (0..self.commits.len())
            .filter(|i| self.is_selected(*i))
            .collect()
    }

    /// A click on row `i`: alone, ⌘ adds or takes it away, ⇧ takes the rows
    /// from the last one clicked.
    fn click(&mut self, cx: &mut EventCx, i: usize, cmd: bool, shift: bool) {
        if i >= self.commits.len() {
            return;
        }
        match (cmd, shift, self.selected) {
            (_, true, Some(from)) => {
                let (a, b) = (from.min(i), from.max(i));
                for k in a..=b {
                    let id = self.commits[k].id.clone();
                    if k != i && !self.marked.contains(&id) {
                        self.marked.push(id);
                    }
                }
                self.marked.retain(|id| *id != self.commits[i].id);
            }
            (true, _, Some(lead)) if self.is_selected(i) => {
                let id = self.commits[i].id.clone();
                if i == lead {
                    // Another becomes the lead.
                    if let Some(next) = self.marked.pop()
                        && let Some(k) = self.commits.iter().position(|c| c.id == next)
                    {
                        self.select(cx, k);
                    }
                } else {
                    self.marked.retain(|m| *m != id);
                    self.announce();
                }
                cx.set_needs_display();
                return;
            }
            (true, _, Some(lead)) => {
                let id = self.commits[lead].id.clone();
                if !self.marked.contains(&id) {
                    self.marked.push(id);
                }
            }
            _ => self.marked.clear(),
        }
        self.select(cx, i);
    }

    /// The menu for the selected commits (D-658), as IntelliJ's log's:
    /// what needs one commit or two greyed otherwise.
    fn show_menu(&mut self, cx: &mut EventCx, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        let rows = self.selection();
        let ids: Vec<String> = rows.iter().map(|i| self.commits[*i].id.clone()).collect();
        let one = (ids.len() == 1).then(|| ids[0].clone());
        // Rows (`None`: a separator); a row without a choice greyed.
        let op = |f: fn(String) -> CommitOp| one.clone().map(|id| MenuChoice::Op(f(id)));
        let versions = (ids.len() == 2).then(|| {
            MenuChoice::Op(CommitOp::CompareVersions {
                old: ids[1].clone(),
                new: ids[0].clone(),
            })
        });
        // What changes history (D-663): only on the current branch.
        let commits: Vec<&Commit> = rows.iter().map(|i| &self.commits[*i]).collect();
        let all_on = !commits.is_empty() && commits.iter().all(|c| self.on_branch.contains(&c.id));
        let none_on = commits.iter().all(|c| !self.on_branch.contains(&c.id));
        let no_merges = commits.iter().all(|c| c.parents.len() <= 1);
        let oldest_first: Vec<String> = ids.iter().rev().cloned().collect();
        let mine = |c: Option<MenuChoice>, ok: bool| c.filter(|_| ok);
        let pick = mine(
            Some(MenuChoice::Op(CommitOp::CherryPick(oldest_first.clone()))),
            !ids.is_empty() && none_on && no_merges,
        );
        let revert = mine(
            Some(MenuChoice::Op(CommitOp::Revert(ids.clone()))),
            all_on && no_merges,
        );
        let is_head = one.is_some() && one == self.head_id;
        let undo = mine(
            one.clone().map(|id| MenuChoice::Op(CommitOp::Undo(id))),
            is_head && no_merges,
        );
        let reset = mine(op(CommitOp::Reset), all_on);
        let edit = mine(
            commits.first().map(|c| {
                MenuChoice::Op(CommitOp::EditMessage {
                    id: c.id.clone(),
                    message: c.message.trim_end().to_string(),
                })
            }),
            all_on && one.is_some() && no_merges,
        );
        let into = |squash: bool| {
            mine(
                commits.first().map(|c| {
                    MenuChoice::Op(CommitOp::FixupInto {
                        subject: c.summary.clone(),
                        squash,
                    })
                }),
                all_on && one.is_some() && no_merges,
            )
        };
        let drop = mine(
            Some(MenuChoice::Op(CommitOp::Drop(oldest_first.clone()))),
            all_on && no_merges,
        );
        let squash = mine(
            Some(MenuChoice::Op(CommitOp::Squash {
                ids: oldest_first.clone(),
                message: commits
                    .iter()
                    .rev()
                    .map(|c| c.message.trim_end())
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            })),
            all_on && ids.len() >= 2 && no_merges,
        );
        let rebase = mine(op(CommitOp::InteractiveRebase), all_on && no_merges);
        let child = one
            .as_ref()
            .and_then(|id| self.child_of(id))
            .map(|_| MenuChoice::Child);
        let parent = one
            .as_ref()
            .and_then(|id| self.parent_of(id))
            .map(|_| MenuChoice::Parent);
        // The commit's tags (S19): Delete Tag for each.
        let tags: Vec<(String, String)> = one
            .as_ref()
            .map(|id| {
                self.all_refs
                    .iter()
                    .filter(|r| r.kind == oxide_vcs::RefKind::Tag && &r.commit == id)
                    .map(|r| (format!("Delete Tag '{}'", r.name), r.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // Changes, in a system that rewrites them: rows of their own.
        let rewritten = commits.iter().all(|c| c.change.is_some());
        let mut rows: Vec<Option<(&str, Option<MenuChoice>)>> = Vec::new();
        if rewritten {
            let copy = CommitOp::CopyRevision(oldest_first.clone());
            rows.push(Some(("Copy Revision Number", Some(MenuChoice::Op(copy)))));
            let own = log_changes::rows(&commits, &self.all).into_iter();
            rows.extend(own.map(|row| {
                let (title, op) = row?;
                Some((title, op.map(|op| MenuChoice::Op(CommitOp::Change(op)))))
            }));
            // After the ids.
            let patch = CommitOp::CreatePatch(oldest_first.clone());
            rows.insert(2, Some((PATCH, Some(MenuChoice::Op(patch)))));
            rows.extend([
                Some(("New Branch\u{2026}", op(CommitOp::NewBranch))),
                Some(("New Tag\u{2026}", op(CommitOp::NewTag))),
            ]);
        }
        let of_commits: Vec<Option<(&str, Option<MenuChoice>)>> = vec![
            Some((
                "Copy Revision Number",
                Some(MenuChoice::Op(CommitOp::CopyRevision(oldest_first.clone()))),
            )),
            Some((
                PATCH,
                Some(MenuChoice::Op(CommitOp::CreatePatch(oldest_first))),
            )),
            None,
            Some(("Cherry-Pick", pick)),
            Some(("Checkout Revision", op(CommitOp::Checkout))),
            Some(("Compare with Local", op(CommitOp::CompareWithLocal))),
            Some(("Compare Versions", versions)),
            None,
            Some(("Reset Current Branch to Here\u{2026}", reset)),
            Some(("Revert Commit", revert)),
            Some(("Undo Commit\u{2026}", undo)),
            None,
            Some(("Edit Commit Message\u{2026}", edit)),
            Some(("Fixup\u{2026}", into(false))),
            Some(("Squash Into\u{2026}", into(true))),
            Some(("Drop Commits", drop)),
            Some(("Squash Commits\u{2026}", squash)),
            Some(("Interactively Rebase from Here\u{2026}", rebase)),
            None,
            Some(("New Branch\u{2026}", op(CommitOp::NewBranch))),
            Some(("New Tag\u{2026}", op(CommitOp::NewTag))),
        ];
        if !rewritten {
            rows = of_commits;
        }
        for (title, tag) in &tags {
            rows.push(Some((
                title.as_str(),
                Some(MenuChoice::Op(CommitOp::DeleteTag(tag.clone()))),
            )));
        }
        if rewritten {
            let versions = (ids.len() == 2).then(|| {
                MenuChoice::Op(CommitOp::CompareVersions {
                    old: ids[1].clone(),
                    new: ids[0].clone(),
                })
            });
            rows.extend([
                None,
                Some(("Compare with Local", op(CommitOp::CompareWithLocal))),
                Some(("Compare Versions", versions)),
            ]);
        }
        rows.extend([
            None,
            Some(("Go to Child Commit", child)),
            Some(("Go to Parent Commit", parent)),
            None,
            Some((
                "Open on GitHub",
                one.clone()
                    .filter(|_| self.github.get())
                    .map(|id| MenuChoice::Op(CommitOp::OpenOnGitHub(id))),
            )),
        ]);
        let mut choices = Vec::new();
        let mut entries = Vec::new();
        let git = !self.shared_only.get();
        for r in crate::vcs_features::kept(rows, Option::is_none, |r| {
            let open = |title: &str| title == "Open on GitHub";
            let hidden = |title: &str| match rewritten {
                true => {
                    (open(title) && !self.github.get()) || (title == PATCH && !self.patches.get())
                }
                false => only_git(title),
            };
            git || !r.as_ref().is_some_and(|(title, _)| hidden(title))
        }) {
            match r {
                None => entries.push(MenuEntry::Separator),
                Some((title, choice)) => {
                    entries.push(MenuEntry::from(
                        MenuRow::new(title, choices.len()).enabled(choice.is_some()),
                    ));
                    choices.push(choice.unwrap_or(MenuChoice::Disabled));
                }
            }
        }
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = cx.show_overlay(
            ContextMenu::new(entries, chosen.clone()),
            Rect::new(at.0, at.1, 1.0, 1.0),
            oxide_ui::kit::OverlayOptions {
                placement: oxide_ui::kit::Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        self.menu = Some((menu, chosen, choices));
        self.menu_at = at;
    }

    /// `HEAD`'s commit (D-663): the loaded commits it reaches are on the
    /// current branch.
    fn set_head_id(&mut self, head: Option<String>) {
        if head == self.head_id && !self.on_branch.is_empty() {
            return;
        }
        let by_id: HashMap<&str, &Commit> = self.all.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut stack: Vec<String> = head.iter().cloned().collect();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(c) = by_id.get(id.as_str()) {
                stack.extend(c.parents.iter().cloned());
            }
        }
        self.on_branch = seen;
        self.head_id = head;
    }

    /// The row of `id`'s first parent, if it shows.
    fn parent_of(&self, id: &str) -> Option<usize> {
        let c = self.commits.iter().find(|c| c.id == id)?;
        let p = c.parents.first()?;
        self.commits.iter().position(|c| c.id == *p)
    }

    /// The row of the nearest commit above `id` that has it as a parent.
    fn child_of(&self, id: &str) -> Option<usize> {
        let at = self.commits.iter().position(|c| c.id == id)?;
        (0..at)
            .rev()
            .find(|k| self.commits[*k].parents.iter().any(|p| p == id))
    }

    fn select(&mut self, cx: &mut EventCx, i: usize) {
        if i >= self.commits.len() {
            return;
        }
        self.selected = Some(i);
        self.announce();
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
        // The View Options changed (S24): everything shaped again.
        let o = self.look.options.get();
        let g = self.look.generation.get();
        if o != self.seen || g != self.seen_gen {
            self.seen = o;
            self.seen_gen = g;
            self.shaped.clear();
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
            // The current branch's commits tinted (S24, Highlight ▸
            // Current Branch).
            if o.branch && !self.is_selected(i) && self.on_branch.contains(&self.commits[i].id) {
                cx.scene.quad(Quad::fill(
                    Rect::new(b.x, y, b.w, ROW),
                    theme::LOG_CURRENT_BRANCH.get(),
                ));
            }
            // The selection as a tree's (D-433): rounded, inset.
            if self.is_selected(i) {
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
            let gx = |lane: usize| b.x + GRAPH_X + lane as f32 * LANE;
            let mid = y + ROW / 2.0;
            for &(a, c) in &g.upper {
                line(cx, (gx(a), y), (gx(c), mid), lane_color(a));
            }
            for &(a, c) in &g.lower {
                line(cx, (gx(a), mid), (gx(c), y + ROW), lane_color(c));
            }
            let dot = 8.0;
            // The current change, where the system has one: it's what's
            // worked on.
            let ring = match &self.commits[i].change {
                Some(change) => change.current,
                None => head_commit.as_deref() == Some(self.commits[i].id.as_str()),
            };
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
            let (subject, author, date, hash) = match self.shaped.get(&i) {
                Some((sc, a, b2, d, h)) if *sc == s => {
                    (a.clone(), b2.clone(), d.clone(), h.clone())
                }
                _ => {
                    // My commits bold, merges muted (S24).
                    let mine = o.mine && {
                        let me = self.look.me.borrow();
                        !me.is_empty() && c.email.eq_ignore_ascii_case(&me)
                    };
                    let bare = c.change.is_some() && c.message.is_empty();
                    let fg = if bare || (o.merges && c.parents.len() > 1) {
                        theme::UI_TEXT_SECONDARY.get()
                    } else {
                        theme::UI_TEXT.get()
                    };
                    let subject = cx.text.shape_line_styled(
                        &c.summary,
                        &[(
                            0..c.summary.len(),
                            SpanStyle {
                                color: fg,
                                bold: mine,
                                ..Default::default()
                            },
                        )],
                        fg,
                        &style,
                        s,
                    );
                    let author = cx.text.shape_line(
                        &c.author,
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &style,
                        s,
                    );
                    // When committed (S24), once known; else authored.
                    let committed = o
                        .commit_time
                        .then(|| self.look.times.borrow().get(&c.id).copied())
                        .flatten();
                    let when = match committed {
                        Some(t) => relative_when(
                            &Commit {
                                time: t,
                                ..c.clone()
                            },
                            self.now,
                        ),
                        None => relative_when(c, self.now),
                    };
                    let date =
                        cx.text
                            .shape_line(&when, &[], theme::UI_TEXT_SECONDARY.get(), &style, s);
                    let hash = cx.text.shape_line(
                        c.shown_id(),
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &style,
                        s,
                    );
                    self.shaped.insert(
                        i,
                        (
                            s,
                            subject.clone(),
                            author.clone(),
                            date.clone(),
                            hash.clone(),
                        ),
                    );
                    (subject, author, date, hash)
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
            let sx = b.x + GRAPH_X + 6.0 + width as f32 * LANE;
            // The columns (S24): author, date, hash, each when shown.
            let (author_w, date_w, hash_w) = (
                if o.author { AUTHOR_W } else { 0.0 },
                if o.date { DATE_W } else { 0.0 },
                if o.hash { HASH_W } else { 0.0 },
            );
            let hash_x = b.x + b.w - hash_w;
            let date_x = hash_x - date_w;
            let author_x = date_x - author_w;
            let ty = y + (ROW - subject.height / s) / 2.0;
            // A change with files in conflict.
            let conflict = c.change.as_ref().is_some_and(|c| c.conflict);
            if conflict {
                let iy = ((y + (ROW - 14.0) / 2.0) * s).round() / s;
                let icon = oxide_ui::icons::status_error();
                cx.text.paint_icon(cx.scene, icon, (sx, iy), 14.0, 1.0);
            }
            let sx = if conflict { sx + 18.0 } else { sx };
            // Labels right-aligned in the subject column, as RustRover's:
            // the ref's icon and its name, muted (HEAD's branch bold).
            let mut lx = author_x - 8.0;
            // Signed (S24): a lock, faint unless the signature's verified.
            if let Some(&sig) = self.signed.borrow().get(&c.id) {
                lx -= 14.0;
                let iy = ((y + (ROW - 14.0) / 2.0) * s).round() / s;
                let alpha = if sig == 'G' { 0.9 } else { 0.4 };
                cx.text
                    .paint_icon(cx.scene, oxide_ui::icons::lock(), (lx, iy), 14.0, alpha);
                lx -= 8.0;
            }
            if let Some(refs) = self.refs.get(&c.id) {
                // Compact (S24): the first label, and how many more.
                let shown = if o.compact_refs {
                    refs.len().min(1)
                } else {
                    refs.len()
                };
                if shown < refs.len() {
                    let more = format!("+{}", refs.len() - shown);
                    let l =
                        cx.text
                            .shape_line(&more, &[], theme::UI_TEXT_SECONDARY.get(), &style, s);
                    lx -= l.width / s;
                    cx.text
                        .paint_line(cx.scene, &l, (lx, y + (ROW - l.height / s) / 2.0));
                    lx -= 6.0;
                }
                for r in refs[..shown].iter().rev() {
                    let current = r.kind == RefKind::Local && self.head.as_deref() == Some(&r.name);
                    let icon = match r.kind {
                        RefKind::Tag => oxide_ui::icons::vcs_tag(),
                        _ if current => oxide_ui::icons::vcs_current_branch(),
                        _ => oxide_ui::icons::vcs_branch(),
                    };
                    let fg = theme::UI_TEXT_SECONDARY;
                    // Tags without their names (S24): just the icon.
                    let name = if r.kind == RefKind::Tag && !o.tag_names {
                        ""
                    } else {
                        r.name.as_str()
                    };
                    let label = cx.text.shape_line_styled(
                        name,
                        &[(
                            0..name.len(),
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
            if o.author {
                cx.scene
                    .push_clip(Rect::new(author_x, y, AUTHOR_W - 10.0, ROW));
                cx.text.paint_line(cx.scene, &author, (author_x, ty));
                cx.scene.pop_clip();
            }
            if o.date {
                cx.text.paint_line(cx.scene, &date, (date_x, ty));
            }
            if o.hash {
                cx.text.paint_line(cx.scene, &hash, (hash_x, ty));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, button, .. } => {
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                let m = cx.modifiers();
                // ⌃-click is a right-click on macOS.
                let right = *button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && m.control_key());
                if i >= 0.0 && (i as usize) < self.commits.len() {
                    let me = cx.id();
                    cx.focus(me);
                    let i = i as usize;
                    if right {
                        if !self.is_selected(i) {
                            self.marked.clear();
                            self.select(cx, i);
                        }
                        self.show_menu(cx, *pos);
                    } else {
                        self.click(cx, i, m.super_key(), m.shift_key());
                    }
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
        self.marked.clear();
        self.select(cx, to);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node
            .set_label(format!("Log, {} commits", self.commits.len()));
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

/// The selected commit's message and author (`Part::Message`), or a
/// pane's placeholder while none is selected (the changes, whose files
/// are a tree beside it, D-433).
pub struct Details {
    part: Part,
    commit: Option<Commit>,
    /// Several commits selected (S24): each listed.
    many: Vec<Commit>,
    /// The commit's signature, described (S24).
    signature: Option<String>,
    /// A line about what the changes show (S24: a merge's).
    note: Option<String>,
    /// Issue navigation (S24): the rules, the version the message was
    /// linked with, its links, and where its block was drawn.
    linker: Option<Linker>,
    linked: u64,
    links: Vec<(std::ops::Range<usize>, String)>,
    origin: (f32, f32),
    /// The message wrapped (mono) and the author's line, for a width and
    /// scale (D-433).
    message: Option<(f32, f32, ShapedLine, ShapedLine)>,
}

/// The message's margin, and the gap above the author's line.
const MESSAGE_PAD: f32 = 12.0;

impl Details {
    fn new(part: Part) -> Self {
        Self {
            part,
            commit: None,
            many: Vec::new(),
            signature: None,
            note: None,
            linker: None,
            linked: 0,
            links: Vec::new(),
            origin: (0.0, 0.0),
            message: None,
        }
    }

    fn set(&mut self, commit: Option<Commit>) {
        self.commit = commit;
        self.many.clear();
        self.signature = None;
        self.note = None;
        self.message = None;
    }

    /// Several commits (S24): each one's hash and subject, newest first.
    fn set_many(&mut self, commits: Vec<Commit>) {
        self.commit = commits.first().cloned();
        self.many = commits;
        self.signature = None;
        self.message = None;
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
        // The rules changed (S24): linked again.
        let version = self.linker.as_ref().map_or(0, |l| l.borrow().0);
        if version != self.linked {
            self.linked = version;
            self.message = None;
        }
        if self
            .message
            .as_ref()
            .is_none_or(|m| m.0 != width || m.1 != scale)
        {
            let listed: String;
            let (body, subject) = if self.many.len() > 1 {
                listed = self
                    .many
                    .iter()
                    .map(|c| format!("{}  {}", c.shown_id(), c.summary))
                    .collect::<Vec<_>>()
                    .join("\n");
                (listed.as_str(), 0)
            } else {
                let body = c.message.trim_end();
                (body, body.find('\n').unwrap_or(body.len()))
            };
            let mono = oxide_render::TextStyle {
                family: theme::MONO_FONT.into(),
                size: 12.0,
                line_height: 1.5,
                cell_grid: false,
                weight: 400.0,
                ligatures: true,
            };
            let fg = theme::UI_TEXT.get();
            // Issue ids and addresses as links (S24).
            self.links = match &self.linker {
                Some(l) if self.many.len() <= 1 => l.borrow().1.links(body),
                _ => Vec::new(),
            };
            let block = text.shape_block(
                body,
                &message_spans(body.len(), subject, &self.links, fg),
                fg,
                &mono,
                scale,
                width,
            );
            let meta = if self.many.len() > 1 {
                format!("{} commits selected", self.many.len())
            } else {
                let mut m = format!(
                    "{} <{}>  ·  {}",
                    c.author,
                    c.email,
                    &c.id[..c.id.len().min(10)]
                );
                if let Some(change) = &c.change {
                    m.push_str(&change_notes(change));
                }
                for line in [&self.signature, &self.note].into_iter().flatten() {
                    m.push('\n');
                    m.push_str(line);
                }
                m
            };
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
}

impl Details {
    /// The link under `pos` (S24), if the message shows one there.
    fn link_at(&self, pos: (f32, f32), scale: f32) -> Option<&str> {
        let (_, _, block, _) = self.message.as_ref()?;
        let (x, y) = (
            (pos.0 - self.origin.0) * scale,
            (pos.1 - self.origin.1) * scale,
        );
        if x < 0.0 || y < 0.0 || y >= block.height || x > block.width {
            return None;
        }
        let byte = block.byte_at(x, y);
        self.links
            .iter()
            .find(|(r, _)| r.start <= byte && byte < r.end)
            .map(|(_, u)| u.as_str())
    }
}

impl Widget for Details {
    /// The pointing hand over a link (S24).
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let (scale, ..) = self.message.as_ref()?;
        (self.part == Part::Message && self.link_at(pos, *scale).is_some())
            .then_some(winit::window::CursorIcon::Pointer)
    }

    /// A click on a link opens it (S24).
    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.part != Part::Message || self.links.is_empty() {
            return false;
        }
        match event {
            Event::MouseDown { pos, .. } => match self.link_at(*pos, cx.scale()) {
                Some(url) => {
                    oxide_ui::open_url(url);
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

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
            flex_grow: 1.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        match self.part {
            Part::Changes => (0.0, 40.0),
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
        if self.part != Part::Message {
            return;
        }
        // As measured for the width laid out (shaped now if it wasn't).
        let shaped = match &self.message {
            Some(m) if m.1 == s => Some(m.clone()),
            _ => self.shape_message(cx.text, b.w, s).cloned(),
        };
        if let Some((_, _, block, meta)) = shaped {
            let x = b.x + MESSAGE_PAD;
            let y = ((b.y + MESSAGE_PAD) * s).round() / s;
            self.origin = (x, y);
            cx.text.paint_line(cx.scene, &block, (x, y));
            let y = ((y + block.height / s + MESSAGE_PAD) * s).round() / s;
            cx.text.paint_line(cx.scene, &meta, (x, y));
        }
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

/// A commit's changed files as a tree by folder (D-433), as RustRover's:
/// a folder holding only one folder joined with it (`crates/oxide-git/src`),
/// folders before files, each file in its status's colour with its icon.
/// The tree's root is `root`; each file's node path maps back to its file.
pub struct ChangesTree {
    pub tree: FileTree,
    pub icons: Vec<Option<Icon>>,
    pub spans: Vec<Option<oxide_ui::tree::NodeSpans>>,
    /// Each file's path as the tree gives it (`root` joined with its
    /// node's path) → the file.
    pub files: HashMap<PathBuf, PathBuf>,
}

pub fn changes_tree(
    root: &std::path::Path,
    files: &[FileStatus],
    icon_for: &dyn Fn(&str) -> Icon,
) -> ChangesTree {
    #[derive(Default)]
    struct Dir {
        dirs: std::collections::BTreeMap<String, Dir>,
        files: Vec<(StatusKind, String, PathBuf)>,
    }
    let mut top = Dir::default();
    for FileStatus { kind, path } in files {
        // Outside the root (another repository's project): by its folder.
        let rel = path.strip_prefix(root).unwrap_or(path);
        let mut parts: Vec<String> = rel
            .components()
            .filter(|c| !matches!(c, std::path::Component::RootDir))
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let Some(name) = parts.pop() else { continue };
        let mut d = &mut top;
        for p in parts {
            d = d.dirs.entry(p).or_default();
        }
        d.files.push((*kind, name, path.clone()));
    }
    let mut out = ChangesTree {
        tree: FileTree {
            root: root.to_path_buf(),
            nodes: vec![oxide_ui::tree::Node {
                name: "".into(),
                parent: 0,
                children: Vec::new(),
                is_dir: true,
                depth: 0,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            }],
            mounts: Vec::new(),
        },
        icons: vec![None],
        spans: vec![None],
        files: HashMap::new(),
    };
    fn add(out: &mut ChangesTree, parent: u32, name: String, is_dir: bool) -> u32 {
        let id = out.tree.nodes.len() as u32;
        let depth = out.tree.nodes[parent as usize].depth + 1;
        out.tree.nodes.push(oxide_ui::tree::Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        out.tree.nodes[parent as usize].children.push(id);
        out.icons.push(None);
        out.spans.push(None);
        id
    }
    fn emit(out: &mut ChangesTree, parent: u32, dir: Dir, icon_for: &dyn Fn(&str) -> Icon) {
        for (mut name, mut d) in dir.dirs {
            // One folder in a folder with no files: one row.
            while d.files.is_empty() && d.dirs.len() == 1 {
                let (child, inner) = d.dirs.into_iter().next().unwrap();
                name = format!("{name}/{child}");
                d = inner;
            }
            let id = add(out, parent, name, true);
            emit(out, id, d, icon_for);
        }
        let mut files = dir.files;
        files.sort_by_key(|f| f.1.to_lowercase());
        for (kind, name, path) in files {
            let id = add(out, parent, name.clone(), false);
            out.icons[id as usize] = Some(icon_for(&name));
            out.spans[id as usize] = Some(vec![(
                0..name.len(),
                SpanStyle {
                    color: crate::git::status_color(kind).get(),
                    ..Default::default()
                },
            )]);
            let shown = out.tree.root.join(out.tree.path(id));
            out.files.insert(shown, path);
        }
    }
    emit(&mut out, 0, top, icon_for);
    out
}

/// The Git window's pages, its header's tabs (D-428), as RustRover's: the
/// Log, the Console (the git commands run) and the Worktrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The Commit window's changes, when shown here (S24).
    LocalChanges,
    Log,
    Console,
    Worktrees,
    /// What was done to the repository, in a system that records it.
    Operations,
    /// A History tab (D-659), by its id.
    History(u32),
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::LocalChanges => "Local Changes",
            Page::Log => "Log",
            Page::Console => "Console",
            Page::Worktrees => "Worktrees",
            Page::Operations => "Operations",
            Page::History(_) => "History",
        }
    }

    /// The fixed pages' place in `Ids::pages`.
    fn index(self) -> usize {
        match self {
            Page::Log => 0,
            Page::Console => 1,
            Page::Worktrees => 2,
            Page::LocalChanges => 3,
            Page::Operations => 4,
            Page::History(_) => usize::MAX,
        }
    }

    /// Where its tab goes: Local Changes first, as IntelliJ's.
    fn order(self) -> usize {
        match self {
            Page::LocalChanges => 0,
            p => p.index().saturating_add(1),
        }
    }
}

/// A History tab (D-659), as IntelliJ's: a file's, a folder's or a
/// selection's commits, newest first, and the selected one's changes to
/// it with its message. Its commits have the log's menu.
struct HistoryTab {
    id: u32,
    title: String,
    /// The file or folder (absolute); a file's name at each commit.
    path: PathBuf,
    file: bool,
    paths: HashMap<String, PathBuf>,
    page: WidgetId,
    view: WidgetId,
    details: DetailIds,
    changes: Rc<RefCell<Changes>>,
    requests: Requests,
    /// A Compare tab's (S24): the branch whose commits show, the one
    /// they're not in, and the banner's label saying so.
    compare: Option<(String, String, WidgetId)>,
}

/// A Compare tab's banner text.
fn compare_text(branch: &str, current: &str) -> String {
    format!("Commits in {branch} that aren't in {current}")
}

/// A click on the header's tabs.
enum TabEvent {
    Select(usize),
    Close(usize),
}

#[derive(Clone, Copy)]
struct Ids {
    view: WidgetId,
    /// The Branch, User, Date and Paths filters (`log_filters::Kind`'s
    /// order, D-436).
    filters: [WidgetId; 4],
    /// The changes' placeholder, their tree and the hairline over it, and
    /// the selected commit's message.
    changes: WidgetId,
    changes_tree: WidgetId,
    changes_line: WidgetId,
    message: WidgetId,
    /// The hairline under "Branch or tag", shown while the tree's
    /// scrolled (D-434).
    branch_line: WidgetId,
    /// What holds the pages, and each page (by `Page::index`).
    deck: WidgetId,
    pages: [WidgetId; 5],
    empty: WidgetId,
    /// The branches pane: its tree, and the split it's the sized side of.
    branch_tree: WidgetId,
    branch_split: WidgetId,
    /// The split the details are the sized side of.
    details_split: WidgetId,
    toolbar: WidgetId,
    console: WidgetId,
    console_bar: WidgetId,
    worktrees: WidgetId,
    operations: WidgetId,
}

/// A 1 px row for a hairline that shows while a tree under it is
/// scrolled (`sync_scroll_line`); clear until then.
fn hairline_slot() -> Panel {
    Panel::new(Style {
        flex_shrink: 0.0,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::length(1.0),
        },
        ..Default::default()
    })
}

/// `line` (a `hairline_slot`) drawn while the tree `view` is scrolled
/// down; `shown` remembers which, so only a change repaints it.
fn sync_scroll_line(
    tree: &mut WidgetTree,
    view: WidgetId,
    line: WidgetId,
    shown: &std::cell::Cell<bool>,
) {
    let scrolled = tree
        .get_mut_quiet::<oxide_ui::tree::TreeView>(view)
        .is_some_and(|v| v.scroll > 0.0);
    if scrolled != shown.get() {
        shown.set(scrolled);
        if let Some(p) = tree.get_mut_quiet::<Panel>(line) {
            p.background = scrolled.then(|| theme::SHELL.into());
        }
        let f = tree.frame(line);
        tree.invalidate(f);
    }
}

/// A file's icon by its name.
type IconFor = Rc<dyn Fn(&str) -> Icon>;

/// The commit the changes' tree shows, its files by their paths in the
/// tree, and how to draw them (D-433).
#[derive(Default)]
struct Changes {
    commit: Option<Commit>,
    files: HashMap<PathBuf, PathBuf>,
    /// Several commits' changes combined (S24): each file's versions
    /// (commit, the version before), by its path.
    combined: HashMap<PathBuf, (String, Option<String>)>,
    /// A merge's changes to each parent (S24): by the path given the tree
    /// (under its parent's folder), the file, the merge and the parent.
    by_shown: HashMap<PathBuf, (PathBuf, String, Option<String>)>,
    /// A merge's resolutions shown (S24): the merge and its parents.
    merge: Option<(String, Vec<String>)>,
    root: PathBuf,
    icon_for: Option<IconFor>,
}

impl Changes {
    /// A right-click on the tree's file `shown` (D-660): its menu.
    fn menu(
        &self,
        shown: &std::path::Path,
        at: (f32, f32),
        tree: Option<WidgetId>,
    ) -> Option<Request> {
        let c = self.commit.as_ref()?;
        let path = self.files.get(shown)?;
        let (commit, parent, path) = match (self.combined.get(path), self.by_shown.get(path)) {
            (Some((commit, parent)), _) => (commit.clone(), parent.clone(), path.clone()),
            (_, Some((real, commit, parent))) => (commit.clone(), parent.clone(), real.clone()),
            _ => (c.id.clone(), c.parents.first().cloned(), path.clone()),
        };
        Some(Request::FileMenu {
            commit,
            parent,
            path,
            at,
            tree,
        })
    }

    /// What opening the tree's file `shown` asks: its diff in the commit
    /// (none for a folder).
    fn diff(&self, shown: &std::path::Path) -> Option<Request> {
        let c = self.commit.as_ref()?;
        let path = self.files.get(shown)?;
        if !self.combined.is_empty() {
            let mut files: Vec<(String, Option<String>, PathBuf)> = self
                .combined
                .iter()
                .map(|(p, (c, parent))| (c.clone(), parent.clone(), p.clone()))
                .collect();
            files.sort_by(|a, b| a.2.cmp(&b.2));
            let at = files.iter().position(|f| f.2 == *path)?;
            return Some(Request::CombinedDiff { files, at });
        }
        // A merge's changes to each parent (S24): each file's against its
        // parent there.
        if let Some(chosen) = self.by_shown.get(path) {
            let mut files: Vec<(String, Option<String>, PathBuf)> = self
                .by_shown
                .iter()
                .map(|(shown, (real, c, p))| (shown.clone(), (c.clone(), p.clone(), real.clone())))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_values()
                .collect();
            files.dedup();
            let want = (chosen.1.clone(), chosen.2.clone(), chosen.0.clone());
            let at = files.iter().position(|f| *f == want)?;
            return Some(Request::CombinedDiff { files, at });
        }
        // A merge's resolutions (S24): the three versions.
        if let Some((commit, parents)) = &self.merge
            && parents.len() > 1
        {
            return Some(Request::MergeDiff {
                commit: commit.clone(),
                parents: parents.clone(),
                path: path.clone(),
            });
        }
        let mut files: Vec<PathBuf> = self.files.values().cloned().collect();
        files.sort();
        Some(Request::Diff {
            commit: c.id.clone(),
            parent: c.parents.first().cloned(),
            path: path.clone(),
            files,
        })
    }
}

/// A commit's details' widgets (D-433): its changed files (a placeholder,
/// or a tree by folder under Show Diff and a hairline), its message below.
#[derive(Clone, Copy)]
struct DetailIds {
    right: WidgetId,
    changes: WidgetId,
    changes_tree: WidgetId,
    changes_line: WidgetId,
    message: WidgetId,
}

impl Ids {
    /// The Log's own details pane.
    fn details(&self) -> DetailIds {
        DetailIds {
            right: self.changes,
            changes: self.changes,
            changes_tree: self.changes_tree,
            changes_line: self.changes_line,
            message: self.message,
        }
    }
}

/// A commit's details pane, for the Log and each History tab (D-659):
/// opening a file asks for its diff in the commit.
fn details_pane(
    tree: &mut WidgetTree,
    root: &std::path::Path,
    icon_for: &IconFor,
    changes: &Rc<RefCell<Changes>>,
    requests: &Requests,
    linker: &Linker,
) -> DetailIds {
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
    let right = tree.add(Panel::new(fill(1.0)));
    let changes_col = tree.add(Panel::new(fill(1.0)));
    let tree_cell: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
    let (tc, st, rq) = (tree_cell.clone(), changes.clone(), requests.clone());
    // On the Log page's toolbar line, as the fields beside it.
    let details_bar = tree.add_child(
        changes_col,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: AlignItems::CENTER,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(FILTER_ROW),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(TOOLBAR_PAD),
                right: LengthPercentage::length(TOOLBAR_PAD),
                top: LengthPercentage::length(0.0),
                bottom: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        details_bar,
        IconBar::new(vec![
            (oxide_ui::icons::vcs_diff().clone(), "Show Diff".into()),
            (
                oxide_ui::icons::general_settings().clone(),
                "View Options".into(),
            ),
        ])
        .on_click(move |cx, i| {
            if i == 1 {
                let b = cx.bounds();
                rq.borrow_mut()
                    .push(Request::DetailsOptions((b.x + 24.0, b.y + b.h)));
                return;
            }
            let paths = tc
                .get()
                .and_then(|t| cx.widget_mut::<oxide_ui::tree::TreeView>(t))
                .map(|v| v.selected_paths())
                .unwrap_or_default();
            for p in paths {
                if let Some(r) = st.borrow().diff(&p) {
                    rq.borrow_mut().push(r);
                }
            }
        }),
    );
    // A hairline under Show Diff once the files are scrolled
    // (D-433; the tree scrolls itself).
    let changes_line = tree.add_child(changes_col, hairline_slot());
    // The files as a tree by folder (D-433), or the placeholder.
    let changes_empty = tree.add_child(changes_col, Details::new(Part::Changes));
    let (st, rq) = (changes.clone(), requests.clone());
    let mut files = oxide_ui::tree::TreeView::new(
        changes_tree(root, &[], &|_| oxide_ui::icons::folder().clone()).tree,
    )
    .expanding()
    .on_open(move |_, p| {
        if let Some(r) = st.borrow().diff(&p) {
            rq.borrow_mut().push(r);
        }
    })
    .on_select({
        // Show Diff Preview (S24): the file selected, previewed.
        let (rq, tc) = (requests.clone(), tree_cell.clone());
        move |_, _| {
            if let Some(t) = tc.get() {
                rq.borrow_mut().push(Request::Preview(t));
            }
        }
    })
    .on_menu({
        let (st, rq, tc) = (changes.clone(), requests.clone(), tree_cell.clone());
        move |_, p, at| {
            if let Some(r) = st.borrow().menu(&p, at, tc.get()) {
                rq.borrow_mut().push(r);
            }
        }
    });
    files.set_hide_root(true);
    files.set_inset_top(3.0);
    files.set_inset_bottom(3.0);
    let changes_tree_id = tree.add_child(changes_col, files);
    tree.set_hidden(changes_tree_id, true);
    tree_cell.set(Some(changes_tree_id));
    changes.borrow_mut().icon_for = Some(icon_for.clone());
    changes.borrow_mut().root = root.to_path_buf();
    let message_col = tree.add(Panel::new(fill(1.0)));
    let (_, doc) = scroll_view(tree, message_col, Style::default());
    let mut details = Details::new(Part::Message);
    details.linker = Some(linker.clone());
    let message = tree.add_child(doc, details);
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
    DetailIds {
        right,
        changes: changes_empty,
        changes_tree: changes_tree_id,
        changes_line,
        message,
    }
}

/// Show `commit`'s `files` in a details pane (`None`: the placeholder).
fn show_details(
    tree: &mut WidgetTree,
    d: &DetailIds,
    changes: &RefCell<Changes>,
    commit: Option<Commit>,
    files: &[FileStatus],
) {
    for part in [d.changes, d.message] {
        if let Some(w) = tree.get_mut::<Details>(part) {
            w.set(commit.clone());
        }
    }
    // The files as a tree (D-433), every folder open.
    let built = {
        let mut c = changes.borrow_mut();
        let icon_for = c.icon_for.clone();
        let built = changes_tree(&c.root, files, &|n: &str| {
            icon_for
                .as_ref()
                .map_or_else(|| oxide_ui::icons::folder().clone(), |f| f(n))
        });
        c.commit = commit;
        c.files = built.files.clone();
        c.combined.clear();
        c.by_shown.clear();
        c.merge = None;
        built
    };
    if let Some(v) = tree.get_mut::<oxide_ui::tree::TreeView>(d.changes_tree) {
        v.set_tree(built.tree);
        v.set_node_icons(built.icons);
        v.set_node_spans(built.spans);
        v.expand_all();
        v.select(0);
        // Another commit's files: from the top.
        v.scroll = 0.0;
    }
    tree.set_hidden(d.changes, true);
    tree.set_hidden(d.changes_tree, false);
    let f = tree.frame(d.changes_tree);
    tree.invalidate(f);
    tree.set_needs_layout();
}

/// Select commit `id` in the commit list `view`, if it shows: its files
/// asked for through `requests`.
fn select_in(tree: &mut WidgetTree, view: WidgetId, requests: &Requests, id: &str) {
    let Some(v) = tree.get_mut::<LogView>(view) else {
        return;
    };
    if let Some(i) = v.commits.iter().position(|c| c.id == id) {
        v.selected = Some(i);
        v.marked.clear();
        let f = tree.frame(view);
        tree.invalidate(f);
        requests.borrow_mut().push(Request::Select(id.to_string()));
        let row = Rect::new(f.x, f.y + i as f32 * ROW, f.w, ROW);
        tree.reveal_rect(view, row);
    }
}

/// A choice in a commit list's menu (D-658): an operation for the
/// workbench, or a move to the parent or child commit.
fn sync_commit_menu(tree: &mut WidgetTree, view: WidgetId, requests: &Requests) {
    let Some((overlay, chosen, choices)) = tree
        .get_mut_quiet::<LogView>(view)
        .and_then(|v| v.menu.take())
    else {
        return;
    };
    let Some(i) = chosen.get() else {
        if tree.is_overlay(overlay)
            && let Some(v) = tree.get_mut_quiet::<LogView>(view)
        {
            v.menu = Some((overlay, chosen, choices));
        }
        return;
    };
    tree.close_overlay(overlay);
    let to = |tree: &mut WidgetTree, parent: bool| {
        let v = tree.get_mut_quiet::<LogView>(view)?;
        let id = v.commits.get(v.selected?)?.id.clone();
        let k = if parent {
            v.parent_of(&id)?
        } else {
            v.child_of(&id)?
        };
        Some(v.commits[k].id.clone())
    };
    match choices.get(i).cloned() {
        Some(MenuChoice::Op(op)) => requests.borrow_mut().push(Request::Commit(op)),
        Some(MenuChoice::Disabled) => {}
        Some(c) => {
            if let Some(id) = to(tree, c == MenuChoice::Parent) {
                select_in(tree, view, requests, &id);
            }
        }
        None => {}
    }
}

/// The Git tool window and its state.
pub struct Log {
    requests: Requests,
    ids: Rc<RefCell<Option<Ids>>>,
    /// The filter as set, and whether the view has it yet.
    filter: Rc<RefCell<Filter>>,
    filter_dirty: Rc<std::cell::Cell<bool>>,
    /// What the filters' menus offer (D-436).
    choices: Rc<RefCell<crate::log_filters::Choices>>,
    /// A filter's menu open, and a Select… dialog (D-436).
    menu_open: Rc<RefCell<Option<OpenMenu>>>,
    dialog: RefCell<Option<crate::log_filters::OpenDialog>>,
    /// The repository (Select in Tree… lists it).
    root: RefCell<PathBuf>,
    /// The branches pane's asks (D-428).
    pane_events: crate::git_branches::PaneEvents,
    /// The branches pane's model (its tree view shows it, D-433).
    pane: crate::git_branches::Pane,
    /// The selected commit's files, for the changes' tree (D-433).
    changes: Rc<RefCell<Changes>>,
    /// The changes' hairline shown (they're scrolled).
    changes_scrolled: std::cell::Cell<bool>,
    /// The branches' hairline shown (their tree's scrolled, D-434).
    branches_scrolled: std::cell::Cell<bool>,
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
    operation_requests: crate::operations::Requests,
    /// The Operations page has shown, so its list is kept up to date.
    operations_asked: std::cell::Cell<bool>,
    console: Rc<crate::git_console::GitConsole>,
    /// The toolbar's Show Details, clicked.
    details_toggle: Rc<std::cell::Cell<bool>>,
    /// The History tabs open (D-659), the next one's id, and the icons
    /// their files get.
    histories: RefCell<Vec<HistoryTab>>,
    next_history: std::cell::Cell<u32>,
    /// The repository has a GitHub remote (S15), for the commits' menus.
    github: Rc<std::cell::Cell<bool>>,
    /// Another system's repository: what only Git does isn't offered in
    /// the commits' menus.
    shared_only: Rc<std::cell::Cell<bool>>,
    patches: Rc<std::cell::Cell<bool>>,
    /// The signed commits (S24), for every commit list.
    signed: Signed,
    /// The View Options (S24), for every commit list.
    pub look: Look,
    /// Issue navigation (S24), for every commit's details.
    pub linker: Linker,
    icon_for: RefCell<Option<IconFor>>,
}

/// A filter's menu (D-436): which, its overlay, the row chosen, and what
/// its named rows stand for.
struct OpenMenu {
    kind: crate::log_filters::Kind,
    overlay: WidgetId,
    chosen: Rc<std::cell::Cell<Option<usize>>>,
    names: Vec<String>,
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
            menu_open: Rc::default(),
            dialog: RefCell::default(),
            root: RefCell::default(),
            pane_events: Rc::default(),
            pane: Rc::default(),
            changes: Rc::default(),
            changes_scrolled: Default::default(),
            branches_scrolled: Default::default(),
            branch_query: Rc::default(),
            pane_hidden: Default::default(),
            tab_events: Rc::default(),
            tab_bar: Rc::default(),
            tabs: RefCell::new((vec![Page::Log, Page::Console, Page::Worktrees], Page::Log)),
            tabs_dirty: std::cell::Cell::new(true),
            worktree_requests: Rc::default(),
            worktrees_asked: Default::default(),
            operation_requests: Rc::default(),
            operations_asked: Default::default(),
            console: Rc::default(),
            details_toggle: Rc::default(),
            histories: RefCell::default(),
            next_history: Default::default(),
            github: Rc::default(),
            shared_only: Rc::default(),
            patches: Rc::default(),
            signed: Rc::default(),
            look: Look::default(),
            linker: Rc::default(),
            icon_for: RefCell::default(),
        }
    }

    /// The Git tool window (bottom, ⌘9).
    pub fn tool_window(&self, root: PathBuf, icon_for: Rc<dyn Fn(&str) -> Icon>) -> ToolWindow {
        *self.root.borrow_mut() = root.clone();
        *self.icon_for.borrow_mut() = Some(icon_for.clone());
        let (requests, ids) = (self.requests.clone(), self.ids.clone());
        let github = self.github.clone();
        let shared_only = self.shared_only.clone();
        let patches = self.patches.clone();
        let signed = self.signed.clone();
        let look = self.look.clone();
        let linker = self.linker.clone();
        let (filter, dirty, choices) = (
            self.filter.clone(),
            self.filter_dirty.clone(),
            self.choices.clone(),
        );
        let menu_open = self.menu_open.clone();
        let (pane_events, branch_query) = (self.pane_events.clone(), self.branch_query.clone());
        let pane = self.pane.clone();
        let changes = self.changes.clone();
        let (tab_events, tab_bar) = (self.tab_events.clone(), self.tab_bar.clone());
        let (worktree_requests, git_console) =
            (self.worktree_requests.clone(), self.console.clone());
        let operation_requests = self.operation_requests.clone();
        // Where the Console's relative paths resolve.
        let console_root = root.clone();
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
                let toolbar_box = toolbar_box(tree, log_page);
                let toolbar = tree.add_child(
                    toolbar_box,
                    IconBar::new(crate::git_branches::toolbar_buttons())
                        .vertical()
                        .small_hover()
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
                // As tall as the log's filters beside it, the field
                // centred the same way, so the two fields line up.
                let field = tree.add_child(
                    branches_col,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        justify_content: oxide_ui::kit::taffy::JustifyContent::CENTER,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::auto(),
                            height: Dimension::length(FILTER_ROW),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(TOOLBAR_PAD),
                            right: LengthPercentage::length(TOOLBAR_PAD),
                            top: LengthPercentage::length(0.0),
                            bottom: LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let bq = branch_query.clone();
                tree.add_child(
                    field,
                    SearchField::new("Branch or tag")
                        .small()
                        .dark()
                        .on_change(move |_, t| {
                            *bq.borrow_mut() = Some(t.to_string());
                        }),
                );
                // A hairline under the field once the tree is scrolled
                // (D-434; the tree scrolls itself).
                let branch_line = tree.add_child(branches_col, hairline_slot());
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
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::auto(),
                            height: Dimension::length(FILTER_ROW),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(TOOLBAR_PAD),
                            right: LengthPercentage::length(TOOLBAR_PAD),
                            top: LengthPercentage::length(0.0),
                            bottom: LengthPercentage::length(0.0),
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
                        .small()
                        .dark()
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
                // Branch, User, Date and Paths (D-436): RustRover's menus,
                // their text lit on hover.
                choices.borrow_mut().folders = top_folders(&root);
                let mut filter_buttons = Vec::new();
                for kind in crate::log_filters::Kind::ALL {
                    let (c, open) = (choices.clone(), menu_open.clone());
                    filter_buttons.push(
                        tree.add_child(
                            bar,
                            PopUpButton::new(vec![kind.name().into()], 0)
                                .text_hover()
                                .chevron()
                                .on_open(move |cx, b| {
                                    let menu = crate::log_filters::menu(kind, &c.borrow());
                                    let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
                                    let id = cx.show_overlay(
                                        oxide_ui::kit::widgets::ContextMenu::new(
                                            menu.entries,
                                            chosen.clone(),
                                        )
                                        .footer(crate::log_filters::FOOTER)
                                        .on_delete(crate::log_filters::CLEAR),
                                        Rect::new(b.x, b.y + b.h + 2.0, 1.0, 1.0),
                                        oxide_ui::kit::widgets::ContextMenu::overlay_options(),
                                    );
                                    *open.borrow_mut() = Some(OpenMenu {
                                        kind,
                                        overlay: id,
                                        chosen,
                                        names: menu.names,
                                    });
                                    Some(id)
                                }),
                        ),
                    );
                }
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
                        (
                            oxide_ui::icons::general_show().clone(),
                            "View Options".into(),
                        ),
                    ])
                    .on_click(move |cx, i| match i {
                        0 => r.borrow_mut().push(Request::Refresh),
                        1 => dt.set(true),
                        _ => {
                            let b = cx.bounds();
                            r.borrow_mut()
                                .push(Request::LogOptions((b.x + b.w - 24.0, b.y + b.h)));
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
                    LogView::new(
                        requests.clone(),
                        [github.clone(), shared_only.clone(), patches.clone()],
                        signed.clone(),
                        look.clone(),
                    ),
                );
                // The details: the commit's changes, its message below.
                let details = details_pane(tree, &root, &icon_for, &changes, &requests, &linker);
                let right = details.right;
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
                let (console_page, console, console_bar) =
                    crate::git_console::page(tree, &git_console, console_root.clone());
                tree.append(deck, console_page);
                tree.set_hidden(console_page, true);
                let (worktrees_page, worktrees) =
                    crate::git_worktrees::page(tree, worktree_requests.clone());
                tree.append(deck, worktrees_page);
                tree.set_hidden(worktrees_page, true);
                let (operations_page, operations) =
                    crate::operations::page(tree, operation_requests.clone());
                tree.append(deck, operations_page);
                tree.set_hidden(operations_page, true);

                // ── Local Changes (S24): the Commit window's, moved in.
                let local_page = tree.add_child(
                    deck,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.set_hidden(local_page, true);
                *ids.borrow_mut() = Some(Ids {
                    view,
                    filters: filter_buttons.try_into().expect("a button for each filter"),
                    changes: details.changes,
                    changes_tree: details.changes_tree,
                    changes_line: details.changes_line,
                    message: details.message,
                    branch_line,
                    deck,
                    pages: [
                        log_page,
                        console_page,
                        worktrees_page,
                        local_page,
                        operations_page,
                    ],
                    empty,
                    branch_tree,
                    branch_split,
                    details_split,
                    toolbar,
                    console,
                    console_bar,
                    worktrees,
                    operations,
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
        // The filters' choices (D-436): branches (local, then remote) and
        // authors.
        {
            let mut c = self.choices.borrow_mut();
            let names = |kind: RefKind| -> Vec<String> {
                let mut v: Vec<String> = refs
                    .iter()
                    .filter(|r| r.kind == kind)
                    .map(|r| r.name.clone())
                    .collect();
                v.dedup();
                v
            };
            c.locals = names(RefKind::Local);
            c.remotes = names(RefKind::Remote);
            let mut users: Vec<String> = commits.iter().map(|c| c.author.clone()).collect();
            users.sort();
            users.dedup();
            c.users = users;
        }
        let lead = |tree: &mut WidgetTree| {
            let v = tree.get_mut_quiet::<LogView>(ids.view)?;
            v.commits.get(v.selected?).map(|c| c.id.clone())
        };
        let before = lead(tree);
        if tree
            .get_mut_quiet::<LogView>(ids.view)
            .is_some_and(|v| v.set(commits, refs, head))
        {
            // The commit selected is gone, or was rewritten: its details
            // go with it.
            match lead(tree) {
                now if now == before => {}
                Some(id) => self.requests.borrow_mut().push(Request::Select(id)),
                None => self.clear_details(tree, &ids),
            }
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

    /// No commit selected: the details say so.
    fn clear_details(&self, tree: &mut WidgetTree, ids: &Ids) {
        let d = ids.details();
        show_details(tree, &d, &self.changes, None, &[]);
        tree.set_hidden(d.changes, false);
        tree.set_hidden(d.changes_tree, true);
    }

    /// A commit's files arrived: show it in the details.
    pub fn set_details(&self, tree: &mut WidgetTree, id: &str, files: Vec<FileStatus>) {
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
        let d = ids.details();
        show_details(tree, &d, &self.changes, commit, &files);
    }

    /// The files selected in the changes' tree `view` (D-665), as their
    /// paths in the commit: the right-clicked `clicked` with them if it's
    /// one of them, else it alone.
    pub fn selected_files(
        &self,
        tree: &mut WidgetTree,
        view: WidgetId,
        clicked: &std::path::Path,
    ) -> Vec<PathBuf> {
        let changes = {
            let main = self.ids.borrow().is_some_and(|i| i.changes_tree == view);
            if main {
                Some(self.changes.clone())
            } else {
                self.histories
                    .borrow()
                    .iter()
                    .find(|h| h.details.changes_tree == view)
                    .map(|h| h.changes.clone())
            }
        };
        let Some(changes) = changes else {
            return vec![clicked.to_path_buf()];
        };
        let shown = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(view)
            .map(|v| v.selected_paths())
            .unwrap_or_default();
        let c = changes.borrow();
        let files: Vec<PathBuf> = shown
            .iter()
            .filter_map(|s| c.files.get(s).cloned())
            .collect();
        if files.iter().any(|f| f == clicked) {
            files
        } else {
            vec![clicked.to_path_buf()]
        }
    }

    /// The commits and refs the log has loaded.
    pub fn loaded(&self, tree: &mut WidgetTree) -> (Vec<Commit>, Vec<Ref>) {
        let view = self.ids.borrow().map(|i| i.view);
        let view = view.and_then(|v| tree.get_mut_quiet::<LogView>(v));
        view.map(|v| (v.all.clone(), v.all_refs.clone()))
            .unwrap_or_default()
    }

    /// Where the log's menu was last opened.
    pub fn menu_at(&self, tree: &mut WidgetTree) -> (f32, f32) {
        let view = self.ids.borrow().map(|i| i.view);
        let view = view.and_then(|v| tree.get_mut_quiet::<LogView>(v));
        view.map(|v| v.menu_at).unwrap_or_default()
    }

    /// Whether `id` is on the current branch, as the log shows (D-665).
    pub fn on_branch(&self, tree: &mut WidgetTree, id: &str) -> bool {
        let Some(ids) = *self.ids.borrow() else {
            return false;
        };
        tree.get_mut_quiet::<LogView>(ids.view)
            .is_some_and(|v| v.on_branch.contains(id))
    }

    /// `HEAD`'s commit (D-663), for what's on the current branch.
    pub fn set_head_commit(&self, tree: &mut WidgetTree, head: Option<String>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(v) = tree.get_mut_quiet::<LogView>(ids.view) {
            v.set_head_id(head);
        }
    }

    /// Whether any of `ids` has been pushed, as the log shows (D-663).
    pub fn pushed(&self, tree: &mut WidgetTree, ids: &[String]) -> bool {
        let Some(ids_) = *self.ids.borrow() else {
            return false;
        };
        tree.get_mut_quiet::<LogView>(ids_.view)
            .is_some_and(|v| v.pushed(ids))
    }

    /// Select commit `id` (an annotation clicked), if it's loaded.
    pub fn select(&self, tree: &mut WidgetTree, id: &str) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        select_in(tree, ids.view, &self.requests, id);
    }

    /// Open a History tab (D-659) for `path` (a file, or a folder), titled
    /// `title`, and show it; its id, for `set_history`.
    pub fn open_history(
        &self,
        tree: &mut WidgetTree,
        path: PathBuf,
        file: bool,
        title: String,
    ) -> Option<u32> {
        self.open_tab(tree, path, file, title, None)
    }

    /// Open a Compare tab (S24, IntelliJ's Compare with Current): the
    /// commits in `branch` that aren't in `current`, with Swap Branches
    /// and Show Diff above them; its id, for `set_history`.
    pub fn open_compare(
        &self,
        tree: &mut WidgetTree,
        branch: String,
        current: String,
    ) -> Option<u32> {
        let root = self.root.borrow().clone();
        let title = format!("{branch} vs {current}");
        self.open_tab(tree, root, false, title, Some((branch, current)))
    }

    /// What a Compare tab shows: a branch, and the one whose commits are left
    /// out.
    pub fn compared(&self, id: u32) -> Option<(String, String)> {
        let h = self.histories.borrow();
        let (branch, current, _) = h.iter().find(|h| h.id == id)?.compare.as_ref()?;
        Some((branch.clone(), current.clone()))
    }

    /// Swap Branches: the other branch's commits instead (cleared until
    /// they're loaded); what's compared now, as [`compared`](Self::compared).
    pub fn swap_compare(&self, tree: &mut WidgetTree, id: u32) -> Option<(String, String)> {
        {
            let mut h = self.histories.borrow_mut();
            let h = h.iter_mut().find(|h| h.id == id)?;
            let (branch, current, label) = h.compare.as_mut()?;
            std::mem::swap(branch, current);
            h.title = format!("{branch} vs {current}");
            let text = compare_text(branch, current);
            let label = *label;
            if let Some(l) = tree.get_mut::<oxide_ui::kit::widgets::Label>(label) {
                l.set_text(text);
            }
            if let Some(v) = tree.get_mut::<LogView>(h.view) {
                v.set(Vec::new(), Vec::new(), None);
                v.selected = None;
                v.marked.clear();
            }
            show_details(tree, &h.details, &h.changes, None, &[]);
            tree.set_hidden(h.details.changes, false);
            tree.set_hidden(h.details.changes_tree, true);
        }
        self.tabs_dirty.set(true);
        tree.set_needs_layout();
        self.compared(id)
    }

    /// Show Diff: every commit of a Compare tab selected, their changes
    /// combined.
    pub fn compare_select_all(&self, tree: &mut WidgetTree, id: u32) {
        let h = self.histories.borrow();
        let Some(h) = h.iter().find(|h| h.id == id) else {
            return;
        };
        if let Some(v) = tree.get_mut::<LogView>(h.view) {
            v.select_all();
        }
        let f = tree.frame(h.view);
        tree.invalidate(f);
    }

    /// Several commits' changes combined (S24), in the log (`history`
    /// `None`) or a History or Compare tab, if `ids` are still the ones
    /// selected there.
    pub fn set_combined(
        &self,
        tree: &mut WidgetTree,
        history: Option<u32>,
        ids: &[String],
        files: Vec<oxide_vcs::CombinedFile>,
    ) {
        let Some(top) = *self.ids.borrow() else {
            return;
        };
        let hs = self.histories.borrow();
        let tab = match history {
            Some(id) => match hs.iter().find(|h| h.id == id) {
                Some(h) => Some(h),
                None => return,
            },
            None => None,
        };
        let (view, details, changes) = match tab {
            Some(h) => (h.view, h.details, h.changes.clone()),
            None => (top.view, top.details(), self.changes.clone()),
        };
        let Some(commits) = tree.get_mut_quiet::<LogView>(view).map(|v| {
            v.selection()
                .into_iter()
                .map(|i| v.commits[i].clone())
                .collect::<Vec<Commit>>()
        }) else {
            return;
        };
        if commits
            .iter()
            .map(|c| c.id.as_str())
            .ne(ids.iter().map(String::as_str))
        {
            return; // the selection has changed since
        }
        // A History tab's: only its file (by any of its names) or what's
        // under its folder.
        let files: Vec<oxide_vcs::CombinedFile> = files
            .into_iter()
            .filter(|f| match tab {
                Some(h) if h.file => f.path == h.path || h.paths.values().any(|p| *p == f.path),
                Some(h) => f.path.starts_with(&h.path),
                None => true,
            })
            .collect();
        let list: Vec<FileStatus> = files
            .iter()
            .map(|f| FileStatus {
                path: f.path.clone(),
                kind: f.kind,
            })
            .collect();
        show_details(tree, &details, &changes, commits.first().cloned(), &list);
        changes.borrow_mut().combined = files
            .into_iter()
            .map(|f| (f.path, (f.commit, f.parent)))
            .collect();
        if let Some(w) = tree.get_mut::<Details>(details.message) {
            w.set_many(commits);
        }
        tree.set_needs_layout();
    }

    /// What previewing the file selected in changes tree `t` asks (S24):
    /// its diff, as opening it would.
    pub fn preview_request(&self, tree: &mut WidgetTree, t: WidgetId) -> Option<Request> {
        let path = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(t)?
            .selected_paths()
            .into_iter()
            .next()?;
        let top = (*self.ids.borrow())?;
        if top.changes_tree == t {
            return self.changes.borrow().diff(&path);
        }
        let hs = self.histories.borrow();
        let h = hs.iter().find(|h| h.details.changes_tree == t)?;
        h.changes.borrow().diff(&path)
    }

    /// A listed commit's full message (S24), if a list has it.
    pub fn message_of(&self, tree: &mut WidgetTree, id: &str) -> Option<String> {
        let mut views: Vec<WidgetId> = self.ids.borrow().map(|i| i.view).into_iter().collect();
        views.extend(self.histories.borrow().iter().map(|h| h.view));
        views.into_iter().find_map(|v| {
            let v = tree.get_mut_quiet::<LogView>(v)?;
            v.all
                .iter()
                .chain(v.commits.iter())
                .find(|c| c.id == id)
                .map(|c| c.message.clone())
        })
    }

    /// A request made as if from the lists (S24: a preview's diff).
    pub fn push_request(&self, r: Request) {
        self.requests.borrow_mut().push(r);
    }

    /// The commits' details drawn again (S24: issue navigation changed).
    pub fn redraw_details(&self, tree: &mut WidgetTree) {
        let mut panes: Vec<WidgetId> = self
            .histories
            .borrow()
            .iter()
            .map(|h| h.details.message)
            .collect();
        panes.extend(self.ids.borrow().map(|i| i.message));
        for p in panes {
            if tree.get_mut::<Details>(p).is_some() {
                let f = tree.frame(p);
                tree.invalidate(f);
            }
        }
    }

    /// The commit lists drawn again (S24: View Options changed).
    pub fn redraw_lists(&self, tree: &mut WidgetTree) {
        let mut views: Vec<WidgetId> = self.histories.borrow().iter().map(|h| h.view).collect();
        views.extend(self.ids.borrow().map(|i| i.view));
        for v in views {
            let f = tree.frame(v);
            tree.invalidate(f);
        }
    }

    /// A commit's parents, as the log (`history` `None`) or a tab lists
    /// it.
    pub fn parents_of(
        &self,
        tree: &mut WidgetTree,
        history: Option<u32>,
        id: &str,
    ) -> Option<Vec<String>> {
        let view = match history {
            Some(h) => self.histories.borrow().iter().find(|t| t.id == h)?.view,
            None => self.ids.borrow().as_ref()?.view,
        };
        let v = tree.get_mut_quiet::<LogView>(view)?;
        v.commits
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.parents.clone())
    }

    /// Each list's selection asked for again (S24: View Options changed).
    pub fn reannounce(&self, tree: &mut WidgetTree) {
        let mut views: Vec<WidgetId> = self.histories.borrow().iter().map(|h| h.view).collect();
        views.extend(self.ids.borrow().map(|i| i.view));
        for v in views {
            if let Some(v) = tree.get_mut_quiet::<LogView>(v) {
                v.announce();
            }
        }
    }

    /// A merge's files (S24), in the log (`history` `None`) or a tab, if
    /// it's still the commit selected there: its resolutions, or (with
    /// `to_parents`) its changes to each parent, each under a folder of
    /// its own.
    pub fn set_merge_details(
        &self,
        tree: &mut WidgetTree,
        history: Option<u32>,
        id: &str,
        files: oxide_vcs::MergeFiles,
        to_parents: bool,
    ) {
        let Some(top) = *self.ids.borrow() else {
            return;
        };
        let hs = self.histories.borrow();
        let tab = match history {
            Some(h) => match hs.iter().find(|t| t.id == h) {
                Some(t) => Some(t),
                None => return,
            },
            None => None,
        };
        let (view, details, changes) = match tab {
            Some(h) => (h.view, h.details, h.changes.clone()),
            None => (top.view, top.details(), self.changes.clone()),
        };
        let Some((commit, subjects)) = tree.get_mut_quiet::<LogView>(view).and_then(|v| {
            if !v.marked.is_empty() {
                return None;
            }
            let c = v.commits.get(v.selected?).filter(|c| c.id == id)?.clone();
            let subjects: HashMap<String, String> = c
                .parents
                .iter()
                .filter_map(|p| {
                    let pc = v.commits.iter().find(|x| x.id == *p)?;
                    Some((p.clone(), pc.summary.clone()))
                })
                .collect();
            Some((c, subjects))
        }) else {
            return;
        };
        let keep = |p: &PathBuf| match tab {
            Some(h) if h.file => *p == h.path || h.paths.values().any(|x| x == p),
            Some(h) => p.starts_with(&h.path),
            None => true,
        };
        let root = changes.borrow().root.clone();
        let mut list: Vec<FileStatus> = Vec::new();
        let mut by_shown = HashMap::new();
        if to_parents {
            for (parent, fs) in &files.parents {
                let short = &parent[..parent.len().min(8)];
                let subject = subjects.get(parent).map_or("", String::as_str);
                let folder = format!("Changes to {short} {}", subject.replace('/', " "))
                    .trim()
                    .to_string();
                for FileStatus { path: real, kind } in fs.iter().filter(|f| keep(&f.path)) {
                    let rel = real.strip_prefix(&root).unwrap_or(real);
                    let shown = root.join(&folder).join(rel);
                    by_shown.insert(
                        shown.clone(),
                        (real.clone(), id.to_string(), Some(parent.clone())),
                    );
                    list.push(FileStatus {
                        path: shown,
                        kind: *kind,
                    });
                }
            }
        } else {
            list = files.merged.into_iter().filter(|f| keep(&f.path)).collect();
        }
        let parents = commit.parents.clone();
        show_details(tree, &details, &changes, Some(commit), &list);
        {
            let mut c = changes.borrow_mut();
            if to_parents {
                c.by_shown = by_shown;
            } else {
                c.merge = Some((id.to_string(), parents));
            }
        }
        let note = if to_parents {
            "Merge commit: its changes to each parent"
        } else if list.is_empty() {
            "Merge commit: no files changed against every parent (nothing resolved by hand)"
        } else {
            "Merge commit: the files changed against every parent (its resolutions)"
        };
        if let Some(w) = tree.get_mut::<Details>(details.message) {
            w.note = Some(note.into());
            w.message = None;
        }
        tree.set_needs_layout();
    }

    /// The log's changes tree (tests).
    #[cfg(test)]
    pub fn changes_tree_for_tests(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|i| i.changes_tree)
    }

    /// The log's changes shown (tests): the paths given the tree.
    #[cfg(test)]
    pub fn log_files_for_tests(&self) -> Vec<PathBuf> {
        let mut f: Vec<PathBuf> = self.changes.borrow().files.values().cloned().collect();
        f.sort();
        f
    }

    /// What opening `path` (as given the tree) in the log's changes asks
    /// (tests).
    #[cfg(test)]
    pub fn log_open_for_tests(&self, path: &std::path::Path) -> Option<Request> {
        let c = self.changes.borrow();
        let shown = c.files.iter().find(|(_, p)| *p == path)?.0.clone();
        c.diff(&shown)
    }

    /// The signed commits found (S24), added to what the lists show.
    pub fn add_signatures(&self, tree: &mut WidgetTree, found: HashMap<String, char>) {
        if found.is_empty() {
            return;
        }
        self.signed.borrow_mut().extend(found);
        let mut views: Vec<WidgetId> = self.histories.borrow().iter().map(|h| h.view).collect();
        views.extend(self.ids.borrow().map(|i| i.view));
        for v in views {
            let f = tree.frame(v);
            tree.invalidate(f);
        }
    }

    /// Commit `id`'s signature (S24), in whichever details show it.
    pub fn set_signature(
        &self,
        tree: &mut WidgetTree,
        id: &str,
        sig: Option<oxide_git::signing::Signature>,
    ) {
        let Some(sig) = sig else {
            return;
        };
        let text = sig.describe();
        let mut panes: Vec<WidgetId> = self
            .histories
            .borrow()
            .iter()
            .map(|h| h.details.message)
            .collect();
        panes.extend(self.ids.borrow().map(|i| i.message));
        for p in panes {
            if let Some(d) = tree.get_mut::<Details>(p)
                && d.many.is_empty()
                && d.commit.as_ref().is_some_and(|c| c.id == id)
            {
                d.signature = Some(text.clone());
                d.message = None;
            }
        }
        tree.set_needs_layout();
    }

    /// The signed commits known (tests).
    #[cfg(test)]
    pub fn signed_for_tests(&self) -> HashMap<String, char> {
        self.signed.borrow().clone()
    }

    /// The details' text shown for the main log's commit (tests): its
    /// author's line, with the signature.
    #[cfg(test)]
    pub fn signature_for_tests(&self, tree: &mut WidgetTree) -> Option<String> {
        let ids = (*self.ids.borrow())?;
        tree.get_mut_quiet::<Details>(ids.message)
            .and_then(|d| d.signature.clone())
    }

    /// Open a History or Compare tab and show it.
    fn open_tab(
        &self,
        tree: &mut WidgetTree,
        path: PathBuf,
        file: bool,
        title: String,
        compare: Option<(String, String)>,
    ) -> Option<u32> {
        let ids = (*self.ids.borrow())?;
        let id = self.next_history.get();
        self.next_history.set(id + 1);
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
        let page = tree.add_child(
            ids.deck,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                ..fill(1.0)
            }),
        );
        let requests: Requests = Rc::default();
        let github = self.github.clone();
        let center = tree.add(Panel::new(fill(1.0)));
        // A Compare tab's banner: what shows, Swap Branches, Show Diff.
        let compare = compare.map(|(branch, current)| {
            let row = tree.add_child(
                center,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    flex_shrink: 0.0,
                    align_items: AlignItems::CENTER,
                    gap: oxide_ui::kit::taffy::Size {
                        width: LengthPercentage::length(12.0),
                        height: LengthPercentage::length(0.0),
                    },
                    padding: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentage::length(10.0),
                        right: LengthPercentage::length(10.0),
                        top: LengthPercentage::length(6.0),
                        bottom: LengthPercentage::length(6.0),
                    },
                    ..Default::default()
                }),
            );
            let label = tree.add_child(
                row,
                oxide_ui::kit::widgets::Label::new(compare_text(&branch, &current)),
            );
            let rq = requests.clone();
            tree.add_child(
                row,
                oxide_ui::kit::widgets::Link::new("Swap Branches")
                    .on_click(move |_| rq.borrow_mut().push(Request::SwapCompare(id))),
            );
            let rq = requests.clone();
            tree.add_child(
                row,
                oxide_ui::kit::widgets::Link::new("Show Diff")
                    .on_click(move |_| rq.borrow_mut().push(Request::CompareAll(id))),
            );
            (branch, current, label)
        });
        let (scroll, doc) = scroll_view(tree, center, Style::default());
        if let Some(s) = tree.get_mut_quiet::<ScrollView>(scroll) {
            s.set_top_hairline(true);
        }
        let view = tree.add_child(
            doc,
            LogView::new(
                requests.clone(),
                [
                    github.clone(),
                    self.shared_only.clone(),
                    self.patches.clone(),
                ],
                self.signed.clone(),
                self.look.clone(),
            ),
        );
        let root = self.root.borrow().clone();
        let icon_for = self
            .icon_for
            .borrow()
            .clone()
            .unwrap_or_else(|| Rc::new(|_: &str| oxide_ui::icons::folder().clone()));
        let changes = Rc::new(RefCell::new(Changes {
            commit: None,
            files: HashMap::new(),
            combined: HashMap::new(),
            by_shown: HashMap::new(),
            merge: None,
            root: root.clone(),
            icon_for: None,
        }));
        let details = details_pane(tree, &root, &icon_for, &changes, &requests, &self.linker);
        oxide_ui::kit::widgets::split(
            tree,
            page,
            center,
            details.right,
            oxide_ui::kit::widgets::SplitOptions {
                min: 160.0,
                ..oxide_ui::kit::widgets::SplitOptions::new(
                    oxide_ui::kit::widgets::Axis::Horizontal,
                    oxide_ui::kit::widgets::Side::Trailing,
                    320.0,
                )
            },
        );
        self.histories.borrow_mut().push(HistoryTab {
            id,
            title,
            path,
            file,
            paths: HashMap::new(),
            page,
            view,
            details,
            changes,
            requests,
            compare,
        });
        {
            let mut t = self.tabs.borrow_mut();
            t.0.push(Page::History(id));
            t.1 = Page::History(id);
        }
        self.tabs_dirty.set(true);
        self.sync_tabs(tree, &ids);
        Some(id)
    }

    /// A History tab's commits (D-659), each with the file's name there
    /// (absolute), or why there are none.
    pub fn set_history(&self, tree: &mut WidgetTree, id: u32, commits: Vec<(Commit, PathBuf)>) {
        let mut h = self.histories.borrow_mut();
        let Some(h) = h.iter_mut().find(|h| h.id == id) else {
            return;
        };
        h.paths = commits
            .iter()
            .map(|(c, p)| (c.id.clone(), p.clone()))
            .collect();
        let view = h.view;
        let first = commits.first().map(|(c, _)| c.id.clone());
        let requests = h.requests.clone();
        if let Some(v) = tree.get_mut::<LogView>(view) {
            v.set(
                commits.into_iter().map(|(c, _)| c).collect(),
                Vec::new(),
                None,
            );
        }
        tree.set_needs_layout();
        // The newest selected, as IntelliJ opens it.
        if let Some(c) = first {
            select_in(tree, view, &requests, &c);
        }
    }

    /// A History tab's commit's files (D-659): only the file (by its name
    /// there), or what's under the folder.
    pub fn set_history_details(
        &self,
        tree: &mut WidgetTree,
        id: u32,
        commit: &str,
        files: Vec<FileStatus>,
    ) {
        let h = self.histories.borrow();
        let Some(h) = h.iter().find(|h| h.id == id) else {
            return;
        };
        let c = tree.get_mut_quiet::<LogView>(h.view).and_then(|v| {
            let sel = v.selected?;
            v.commits.get(sel).filter(|c| c.id == commit).cloned()
        });
        if c.is_none() {
            return;
        }
        let files: Vec<FileStatus> = files
            .into_iter()
            .filter(|f| {
                if h.file {
                    *h.paths.get(commit).unwrap_or(&h.path) == f.path
                } else {
                    f.path.starts_with(&h.path)
                }
            })
            .collect();
        show_details(tree, &h.details, &h.changes, c, &files);
    }

    /// A History tab's file or folder (S16: its root answers for it).
    pub fn history_path(&self, id: u32) -> Option<PathBuf> {
        self.histories
            .borrow()
            .iter()
            .find(|h| h.id == id)
            .map(|h| h.path.clone())
    }

    /// Whether the repository has a GitHub remote (S15): the commits'
    /// Open on GitHub.
    pub fn set_github(&self, on: bool) {
        self.github.set(on);
    }

    /// What the system can do: only Git has the Console, Worktrees and some
    /// of the menus' rows, and only one that records them has Operations.
    pub fn set_offers(&self, can: crate::branches::model::Offers) {
        let git = can.git;
        self.shared_only.set(!git);
        self.patches.set(can.patches);
        self.pane.borrow_mut().can = can;
        let some_have = [
            (Page::Console, git),
            (Page::Worktrees, git),
            (Page::Operations, can.operations),
        ];
        let mut t = self.tabs.borrow_mut();
        t.0.retain(|p| some_have.iter().all(|(some, _)| p != some));
        t.0.extend(some_have.iter().filter(|(_, on)| *on).map(|(p, _)| *p));
        t.0.sort_by_key(|p| p.order());
        if !t.0.contains(&t.1) {
            t.1 = Page::Log;
        }
        self.operations_asked.set(false);
        self.tabs_dirty.set(true);
    }

    /// Select rows of a History or Compare tab (tests), as clicks would.
    #[cfg(test)]
    pub fn select_rows_for_tests(&self, tree: &mut WidgetTree, id: u32, rows: &[usize]) {
        let h = self.histories.borrow();
        let Some(h) = h.iter().find(|h| h.id == id) else {
            return;
        };
        if let Some(v) = tree.get_mut::<LogView>(h.view) {
            v.selected = rows.first().copied();
            v.marked = rows[1..].iter().map(|i| v.commits[*i].id.clone()).collect();
            v.announce();
        }
    }

    /// A tab's title (tests).
    #[cfg(test)]
    pub fn history_title_for_tests(&self, id: u32) -> String {
        let h = self.histories.borrow();
        h.iter()
            .find(|h| h.id == id)
            .map(|h| h.title.clone())
            .unwrap_or_default()
    }

    /// What opening `path` in a tab's changes asks (tests).
    #[cfg(test)]
    pub fn history_open_for_tests(&self, id: u32, path: &std::path::Path) -> Option<Request> {
        let h = self.histories.borrow();
        let c = h.iter().find(|h| h.id == id)?.changes.borrow();
        let shown = c.files.iter().find(|(_, p)| *p == path)?.0.clone();
        c.diff(&shown)
    }

    /// The History tabs' ids (tests).
    #[cfg(test)]
    pub fn history_ids_for_tests(&self) -> Vec<u32> {
        self.histories.borrow().iter().map(|h| h.id).collect()
    }

    /// A History tab's commits shown (tests).
    #[cfg(test)]
    pub fn history_commits_for_tests(&self, tree: &mut WidgetTree, id: u32) -> Vec<String> {
        let h = self.histories.borrow();
        let Some(h) = h.iter().find(|h| h.id == id) else {
            return Vec::new();
        };
        tree.get_mut_quiet::<LogView>(h.view)
            .map(|v| v.commits.iter().map(|c| c.summary.clone()).collect())
            .unwrap_or_default()
    }

    /// A History tab's files shown for its selected commit (tests).
    #[cfg(test)]
    pub fn history_files_for_tests(&self, id: u32) -> Vec<PathBuf> {
        let h = self.histories.borrow();
        h.iter()
            .find(|h| h.id == id)
            .map(|h| {
                let mut f: Vec<PathBuf> = h.changes.borrow().files.values().cloned().collect();
                f.sort();
                f
            })
            .unwrap_or_default()
    }

    /// Show `branch`'s history (the Branches popup's Show History,
    /// D-319): the Branch filter set to it, the rest cleared.
    pub fn show_branch(&self, tree: &mut WidgetTree, branch: &str) {
        {
            let mut f = self.filter.borrow_mut();
            *f = Filter {
                branches: vec![branch.to_string()],
                ..Default::default()
            };
        }
        self.filter_dirty.set(true);
        self.sync_filter_titles(tree);
    }

    /// The filter buttons' titles: what each is set to (D-436).
    fn sync_filter_titles(&self, tree: &mut WidgetTree) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let filter = self.filter.borrow().clone();
        for (kind, id) in crate::log_filters::Kind::ALL.into_iter().zip(ids.filters) {
            let title = crate::log_filters::title(kind, &filter);
            let now = tree
                .get_mut_quiet::<PopUpButton>(id)
                .is_some_and(|p| p.selected_title() == oxide_ui::i18n::tr(&title));
            if !now && let Some(p) = tree.get_mut::<PopUpButton>(id) {
                p.set_options(vec![title]);
                let f = tree.frame(id);
                tree.invalidate(f);
            }
        }
    }

    /// A filter's menu choice, or its Select… dialog's answer (D-436).
    fn sync_filter_menus(&self, tree: &mut WidgetTree) {
        use crate::log_filters::{self as lf, Kind};
        let chosen = self
            .menu_open
            .borrow()
            .as_ref()
            .and_then(|m| m.chosen.get());
        if let Some(id) = chosen
            && let Some(m) = self.menu_open.borrow_mut().take()
        {
            tree.close_overlay(m.overlay);
            let choices = self.choices.borrow().clone();
            let changed = lf::apply(
                m.kind,
                id,
                &m.names,
                &choices,
                &mut self.filter.borrow_mut(),
            );
            if changed {
                self.filter_dirty.set(true);
            } else if id == lf::SELECT || (m.kind == Kind::Paths && id == lf::SECOND) {
                let filter = self.filter.borrow().clone();
                let d = match (m.kind, id) {
                    (Kind::Date, _) => lf::select_period(tree, &filter),
                    (Kind::Paths, lf::SECOND) => {
                        lf::select_in_tree(tree, &self.root.borrow(), &filter)
                    }
                    (kind, _) => {
                        let known: Vec<String> = match kind {
                            Kind::Branch => std::iter::once("HEAD".to_string())
                                .chain(choices.locals.iter().cloned())
                                .chain(choices.remotes.iter().cloned())
                                .collect(),
                            Kind::User => std::iter::once("me".to_string())
                                .chain(choices.users.iter().cloned())
                                .collect(),
                            _ => choices.folders.clone(),
                        };
                        lf::select_values(tree, kind, &filter, known)
                    }
                };
                if let Some(old) = self.dialog.replace(Some(d)) {
                    tree.close_overlay(old.overlay);
                }
            }
        }
        if let Some(d) = self.dialog.borrow_mut().as_mut() {
            d.sync_suggestions(tree);
        }
        let answer = self.dialog.borrow().as_ref().and_then(|d| d.choice.get());
        if let Some(button) = answer
            && let Some(d) = self.dialog.borrow_mut().take()
        {
            if button == 1 {
                let root = self.root.borrow().clone();
                lf::read(&d, tree, &root, &mut self.filter.borrow_mut());
                self.filter_dirty.set(true);
            }
            tree.close_overlay(d.overlay);
        }
    }

    /// What git found for `q` (D-312): shown if it's still the filter.
    pub fn set_found(&self, tree: &mut WidgetTree, q: &oxide_vcs::LogQuery, commits: Vec<Commit>) {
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
        b: &oxide_vcs::Branches,
        memory: &crate::branches::model::Memory,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        self.pane.borrow_mut().set(b, memory);
        self.sync_branch_view(tree, &ids);
        // The Branch filter's starred ones (D-436): local, then remote.
        let mut favorites: Vec<String> = b
            .refs
            .iter()
            .filter(|r| !r.remote && memory.is_favorite(&r.name, false))
            .chain(
                b.refs
                    .iter()
                    .filter(|r| r.remote && memory.is_favorite(&r.name, true)),
            )
            .map(|r| r.name.clone())
            .collect();
        favorites.dedup();
        self.choices.borrow_mut().favorites = favorites;
    }

    pub(crate) fn operation_list(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|ids| ids.operations)
    }

    /// Whether the Operations tab has been looked at.
    pub(crate) fn lists_operations(&self) -> bool {
        self.operations_asked.get()
    }

    /// The Worktrees tab's list (S19).
    pub fn worktree_list(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|ids| ids.worktrees)
    }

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

    /// The open tabs (tests).
    #[cfg(test)]
    pub fn open_pages_for_tests(&self) -> Vec<Page> {
        self.tabs.borrow().0.clone()
    }

    /// Local Changes as a tab (S24): its page to hold the Commit window's
    /// changes, while it's on.
    pub fn set_local_changes(&self, on: bool) -> Option<WidgetId> {
        {
            let mut t = self.tabs.borrow_mut();
            let has = t.0.contains(&Page::LocalChanges);
            if on && !has {
                t.0.insert(0, Page::LocalChanges);
            } else if !on && has {
                t.0.retain(|p| *p != Page::LocalChanges);
                if t.1 == Page::LocalChanges {
                    t.1 = Page::Log;
                }
            }
        }
        self.tabs_dirty.set(true);
        self.ids
            .borrow()
            .as_ref()
            .map(|i| i.pages[Page::LocalChanges.index()])
    }

    /// Show a page, its tab opened again if it was closed (Show Git
    /// Console, Show Worktrees).
    pub fn show_page(&self, page: Page) {
        let mut t = self.tabs.borrow_mut();
        if !t.0.contains(&page) {
            t.0.push(page);
            t.0.sort_by_key(|p| p.order());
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
                        // A History tab goes for good.
                        if let Page::History(id) = p {
                            let mut h = self.histories.borrow_mut();
                            if let Some(k) = h.iter().position(|h| h.id == id) {
                                let gone = h.remove(k);
                                tree.remove(gone.page);
                            }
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
                    title: match p {
                        Page::History(id) => self
                            .histories
                            .borrow()
                            .iter()
                            .find(|h| h.id == *id)
                            .map_or_else(|| p.title().to_string(), |h| h.title.clone()),
                        _ => p.title().into(),
                    },
                    fixed: *p == Page::Log || *p == Page::LocalChanges,
                    ..Default::default()
                })
                .collect();
            b.set_tabs(items, open.iter().position(|p| *p == shown));
        }
        let histories: Vec<(Page, WidgetId)> = self
            .histories
            .borrow()
            .iter()
            .map(|h| (Page::History(h.id), h.page))
            .collect();
        let fixed = [
            Page::Log,
            Page::Console,
            Page::Worktrees,
            Page::LocalChanges,
            Page::Operations,
        ]
        .map(|p| (p, ids.pages[p.index()]));
        for (p, page) in fixed.into_iter().chain(histories) {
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
        if shown == Page::Operations && !self.operations_asked.replace(true) {
            let ask = crate::operations::Request::Refresh;
            self.requests.borrow_mut().push(Request::Operation(ask));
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

    /// The hairlines over the changes (D-433) and under "Branch or tag"
    /// (D-434) while their trees are scrolled.
    fn sync_scroll_lines(&self, tree: &mut WidgetTree, ids: &Ids) {
        sync_scroll_line(
            tree,
            ids.changes_tree,
            ids.changes_line,
            &self.changes_scrolled,
        );
        sync_scroll_line(
            tree,
            ids.branch_tree,
            ids.branch_line,
            &self.branches_scrolled,
        );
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
    /// it was there), and its toolbar's clicks run.
    fn sync_console(&self, tree: &mut WidgetTree, ids: &Ids) {
        if tree.is_hidden(ids.pages[Page::Console.index()]) {
            return;
        }
        let offset = i64::from(oxide_ui::local_utc_offset());
        let opened = self
            .console
            .sync(tree, ids.console, ids.console_bar, offset);
        self.requests.borrow_mut().extend(
            opened
                .into_iter()
                .map(|(path, at)| Request::Open { path, at }),
        );
    }

    /// The Branch filter back to All.
    fn show_branch_all(&self, tree: &mut WidgetTree) {
        self.filter.borrow_mut().branches.clear();
        self.filter_dirty.set(true);
        self.sync_filter_titles(tree);
    }

    /// Each frame: the tabs, the branches pane and the console; a changed
    /// filter applied to the log (D-309).
    pub fn sync(&self, tree: &mut WidgetTree) {
        if let Some(ids) = *self.ids.borrow() {
            sync_commit_menu(tree, ids.view, &self.requests);
            let views: Vec<(WidgetId, Requests)> = self
                .histories
                .borrow()
                .iter()
                .map(|h| (h.view, h.requests.clone()))
                .collect();
            for (view, requests) in views {
                sync_commit_menu(tree, view, &requests);
            }
            self.sync_tabs(tree, &ids);
            self.sync_pane(tree, &ids);
            self.sync_console(tree, &ids);
            self.sync_scroll_lines(tree, &ids);
        }
        self.sync_filter_menus(tree);
        if !self.filter_dirty.replace(false) {
            return;
        }
        self.sync_filter_titles(tree);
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

    /// The selected commits' ids, newest first (tests).
    #[cfg(test)]
    pub fn selection_for_tests(&self, tree: &mut WidgetTree) -> Vec<String> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        tree.get_mut_quiet::<LogView>(ids.view)
            .map(|v| {
                v.selection()
                    .into_iter()
                    .map(|i| v.commits[i].id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The commit list's widget (tests).
    #[cfg(test)]
    pub fn view_for_tests(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|i| i.view)
    }

    /// Whether each row of the open commit menu can be chosen (tests).
    #[cfg(test)]
    pub fn menu_enabled_for_tests(&self, tree: &mut WidgetTree) -> Vec<bool> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        tree.get_mut_quiet::<LogView>(ids.view)
            .and_then(|v| v.menu.as_ref())
            .map(|(_, _, c)| c.iter().map(|c| *c != MenuChoice::Disabled).collect())
            .unwrap_or_default()
    }

    /// Choose row `row` of the open commit menu (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, tree: &mut WidgetTree, title_row: usize) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(v) = tree.get_mut_quiet::<LogView>(ids.view)
            && let Some((_, chosen, _)) = &v.menu
        {
            chosen.set(Some(title_row));
        }
    }

    pub fn take(&self) -> Vec<Request> {
        let mut out: Vec<Request> = self.requests.borrow_mut().drain(..).collect();
        // The Worktrees page's (whichever page shows: they were passed on
        // only while the Console showed, S15).
        out.extend(
            self.worktree_requests
                .borrow_mut()
                .drain(..)
                .map(Request::Worktree),
        );
        let mut asked = self.operation_requests.borrow_mut();
        out.extend(asked.drain(..).map(Request::Operation));
        // The History tabs': a commit selected loads its files there.
        for h in self.histories.borrow().iter() {
            for r in h.requests.borrow_mut().drain(..) {
                out.push(match r {
                    Request::Select(commit) => Request::HistorySelect {
                        history: h.id,
                        commit,
                    },
                    Request::SelectMany(commits) => Request::HistorySelectMany {
                        history: h.id,
                        commits,
                    },
                    r => r,
                });
            }
        }
        out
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
            change: None,
        }
    }

    /// Text (message, author, or the start of a hash), a branch (what it
    /// reaches), a user, and all of them together (D-309).
    /// A commit's files as a tree (D-433): a folder holding one folder
    /// joined with it, folders before files, sorted; each file found again
    /// by the path the tree gives it.
    #[test]
    fn changes_are_a_tree_by_folder() {
        let root = PathBuf::from("/repo");
        let files = [
            (StatusKind::Modified, "crates/oxide-git/src/cli.rs"),
            (StatusKind::Added, "crates/oxide-git/src/console.rs"),
            (StatusKind::Modified, "crates/oxide-ui/src/tree.rs"),
            (StatusKind::Deleted, "README.md"),
        ]
        .map(|(kind, path)| FileStatus {
            path: root.join(path),
            kind,
        });
        let t = changes_tree(&root, &files, &|_| oxide_ui::icons::folder().clone());
        let name = |i: u32| t.tree.nodes[i as usize].name.to_string();
        let top: Vec<String> = t.tree.nodes[0].children.iter().map(|&c| name(c)).collect();
        assert_eq!(top, ["crates", "README.md"]);
        let crates = t.tree.nodes[0].children[0];
        let inner: Vec<String> = t.tree.nodes[crates as usize]
            .children
            .iter()
            .map(|&c| name(c))
            .collect();
        assert_eq!(inner, ["oxide-git/src", "oxide-ui/src"]);
        for f in &files {
            assert!(t.files.values().any(|v| *v == f.path), "{f:?}");
        }
        let shown = root.join("crates/oxide-git/src/console.rs");
        assert_eq!(t.files[&shown], shown);
        let spans = (1..t.tree.nodes.len())
            .filter(|&i| t.spans[i].is_some())
            .count();
        assert_eq!(spans, 4, "files coloured, folders not");
    }

    /// The selected change rewritten: its details asked for again. Gone
    /// (abandoned): none shown.
    #[test]
    fn details_follow_what_happens_to_the_selected_change() {
        let log = Log::new();
        let w = log.tool_window(
            PathBuf::from("/repo"),
            Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let mut tree = WidgetTree::new();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let change = |id: &str, name: &str| {
            let mut c = commit(id, &[], "Ann", "One");
            c.change = Some(oxide_vcs::LogChange {
                id: name.into(),
                ..Default::default()
            });
            c
        };
        let refs = Vec::new;
        log.set_log(&mut tree, vec![change("a1", "xy")], refs(), None);
        log.select(&mut tree, "a1");
        log.set_details(&mut tree, "a1", Vec::new());
        log.take();
        // The same again: nothing to ask.
        log.set_log(&mut tree, vec![change("a1", "xy")], refs(), None);
        assert_eq!(log.take(), []);
        log.set_log(&mut tree, vec![change("a2", "xy")], refs(), None);
        assert_eq!(log.take(), [Request::Select("a2".into())]);
        log.set_details(&mut tree, "a2", Vec::new());
        assert!(log.changes.borrow().commit.is_some());
        log.set_log(&mut tree, vec![change("b", "zz")], refs(), None);
        assert_eq!(log.take(), []);
        assert!(log.changes.borrow().commit.is_none());
    }

    /// The changes pane (D-433): the placeholder until a commit's files
    /// come, then their tree; opening a file asks for its diff in that
    /// commit; scrolled, the hairline over it shows.
    #[test]
    fn a_commits_changes_show_as_a_tree() {
        let root = PathBuf::from("/repo");
        let log = Log::new();
        let w = log.tool_window(
            root.clone(),
            Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let mut tree = WidgetTree::new();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 600.0), 1.0, &mut text);
        let ids = (*log.ids.borrow()).unwrap();
        assert!(tree.is_hidden(ids.changes_tree) && !tree.is_hidden(ids.changes));
        let c = commit("c1", &["p1"], "Ann", "One\n\nMore.");
        log.set_log(&mut tree, vec![c.clone()], Vec::new(), None);
        log.select(&mut tree, "c1");
        let files: Vec<FileStatus> = (0..40)
            .map(|i| FileStatus {
                path: root.join(format!("src/f{i:02}.rs")),
                kind: StatusKind::Modified,
            })
            .collect();
        log.set_details(&mut tree, "c1", files);
        tree.layout((1200.0, 600.0), 1.0, &mut text);
        assert!(!tree.is_hidden(ids.changes_tree) && tree.is_hidden(ids.changes));
        let v = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(ids.changes_tree)
            .unwrap();
        assert_eq!(v.row_count(), 41, "src and its files, open");
        let want = root.join("src/f00.rs");
        assert_eq!(
            log.changes.borrow().diff(&want),
            Some(Request::Diff {
                commit: "c1".into(),
                parent: Some("p1".into()),
                path: want.clone(),
                files: (0..40)
                    .map(|i| root.join(format!("src/f{i:02}.rs")))
                    .collect(),
            })
        );
        assert_eq!(log.changes.borrow().diff(&root.join("src")), None);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let line = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<Panel>(ids.changes_line)
                .unwrap()
                .background
                .is_some()
        };
        log.sync(&mut tree);
        assert!(!line(&mut tree), "not scrolled");
        let f = tree.frame(ids.changes_tree);
        tree.scroll((f.x + 20.0, f.y + 40.0), 0.0, 60.0, true);
        log.sync(&mut tree);
        assert!(line(&mut tree), "scrolled");
    }

    /// The commit list (D-658): ⌘-click and ⇧-click select several; the
    /// context menu asks for what needs one or two, greys the rest, and
    /// goes to a parent or child.
    #[test]
    fn commits_select_several_and_have_a_menu() {
        use winit::event::MouseButton;
        use winit::keyboard::ModifiersState;
        let log = Log::new();
        let w = log.tool_window(
            PathBuf::from("/repo"),
            Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let mut tree = WidgetTree::new();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        let commits = vec![
            commit("c3", &["c2"], "Ann", "Three"),
            commit("c2", &["c1"], "Ann", "Two"),
            commit("c1", &[], "Ann", "One"),
        ];
        log.set_log(&mut tree, commits, Vec::new(), None);
        tree.layout((1200.0, 600.0), 1.0, &mut text);
        let view = log.view_for_tests().unwrap();
        let f = tree.frame(view);
        let row = |i: usize| (f.x + 200.0, f.y + i as f32 * ROW + ROW / 2.0);
        let click = |tree: &mut WidgetTree, i: usize, m: ModifiersState, b: MouseButton| {
            tree.set_modifiers(m);
            tree.mouse_down(row(i), b, 1);
            tree.mouse_up(row(i), b);
            tree.set_modifiers(ModifiersState::empty());
        };
        let none = ModifiersState::empty();
        click(&mut tree, 0, none, MouseButton::Left);
        click(&mut tree, 2, ModifiersState::SUPER, MouseButton::Left);
        assert_eq!(log.selection_for_tests(&mut tree), ["c3", "c1"]);
        // Compare Versions: the older first.
        click(&mut tree, 0, none, MouseButton::Right);
        assert_eq!(log.selection_for_tests(&mut tree), ["c3", "c1"]);
        log.choose_for_tests(&mut tree, 5);
        log.take();
        log.sync(&mut tree);
        assert_eq!(
            log.take(),
            [Request::Commit(CommitOp::CompareVersions {
                old: "c1".into(),
                new: "c3".into()
            })]
        );
        // ⇧-click: the rows between.
        click(&mut tree, 0, none, MouseButton::Left);
        click(&mut tree, 2, ModifiersState::SHIFT, MouseButton::Left);
        assert_eq!(log.selection_for_tests(&mut tree), ["c3", "c2", "c1"]);
        // ⌘-click a selected one: it goes.
        click(&mut tree, 1, ModifiersState::SUPER, MouseButton::Left);
        assert_eq!(log.selection_for_tests(&mut tree), ["c3", "c1"]);
        // A right-click outside the selection selects it alone; Go to
        // Parent Commit, then Copy Revision Number.
        click(&mut tree, 1, none, MouseButton::Right);
        assert_eq!(log.selection_for_tests(&mut tree), ["c2"]);
        log.choose_for_tests(&mut tree, 18);
        log.sync(&mut tree);
        assert_eq!(log.selection_for_tests(&mut tree), ["c1"]);
        click(&mut tree, 2, none, MouseButton::Right);
        log.choose_for_tests(&mut tree, 0);
        log.take();
        log.sync(&mut tree);
        assert_eq!(
            log.take(),
            [Request::Commit(CommitOp::CopyRevision(vec!["c1".into()]))]
        );
        // On the branch (D-663): HEAD is c3. History rows for c2: Revert,
        // Reset, Edit, Fixup, Squash Into, Drop; not Cherry-Pick or Undo.
        log.set_head_commit(&mut tree, Some("c3".into()));
        click(&mut tree, 1, none, MouseButton::Right);
        // Copy, Patch, Pick, Checkout, Local, Versions, Reset, Revert, Undo, Edit,
        // Fixup, Squash Into, Drop, Squash, Branch, Tag, Child, Parent, Open
        // on GitHub (no GitHub remote here).
        assert_eq!(
            log.menu_enabled_for_tests(&mut tree),
            [
                true, true, false, true, true, false, true, true, false, true, true, true, true,
                false, true, true, true, true, true, false
            ]
        );
        // HEAD itself: Undo too; two selected: Squash Commits.
        click(&mut tree, 0, none, MouseButton::Right);
        assert!(log.menu_enabled_for_tests(&mut tree)[8]);
        click(&mut tree, 1, ModifiersState::SUPER, MouseButton::Left);
        click(&mut tree, 1, none, MouseButton::Right);
        let on = log.menu_enabled_for_tests(&mut tree);
        assert!(on[13] && !on[9], "squash two, not edit one");
        // Off the branch: only Cherry-Pick of the history rows.
        log.set_head_commit(&mut tree, None);
        click(&mut tree, 2, none, MouseButton::Left);
        click(&mut tree, 2, none, MouseButton::Right);
        let on = log.menu_enabled_for_tests(&mut tree);
        assert!(on[2] && !on[7] && !on[12]);
    }

    /// The branches pane (D-434): a hairline under "Branch or tag" only
    /// while its tree is scrolled.
    #[test]
    fn the_branch_field_gets_a_hairline_when_its_tree_scrolls() {
        let log = Log::new();
        let w = log.tool_window(
            PathBuf::from("/repo"),
            Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let mut tree = WidgetTree::new();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        let ids = (*log.ids.borrow()).unwrap();
        let names: Vec<String> = (0..60).map(|i| format!("b{i:02}")).collect();
        let branches = oxide_vcs::Branches {
            current: Some("b00".into()),
            local: names.clone(),
            refs: names
                .iter()
                .map(|n| oxide_vcs::BranchRef {
                    name: n.clone(),
                    remote: false,
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                    commit: "c".into(),
                    time: 0,
                })
                .collect(),
            head_commit: Some("c".into()),
            ..Default::default()
        };
        log.set_branches(
            &mut tree,
            &branches,
            &crate::branches::model::Memory::default(),
        );
        tree.layout((1200.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let line = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<Panel>(ids.branch_line)
                .unwrap()
                .background
                .is_some()
        };
        log.sync(&mut tree);
        assert!(!line(&mut tree), "not scrolled");
        let f = tree.frame(ids.branch_tree);
        tree.scroll((f.x + 20.0, f.y + 40.0), 0.0, 60.0, true);
        log.sync(&mut tree);
        assert!(line(&mut tree), "scrolled");
        tree.scroll((f.x + 20.0, f.y + 40.0), 0.0, -600.0, true);
        log.sync(&mut tree);
        assert!(!line(&mut tree), "back at the top");
    }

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
            filtered(&all, &refs, Some("o1bb"), &f, 0, 0)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(ids(Filter::default()).len(), 4);
        // Ranges (S19): `other..main` is what main has and other hasn't;
        // an empty side is HEAD (o1bb here).
        let range = |r: &str| Filter {
            branches: vec![r.into()],
            ..Default::default()
        };
        assert_eq!(ids(range("other..main")), ["m2aa", "m1aa"]);
        assert_eq!(ids(range("main..")), ["o1bb"]);
        assert!(ids(range("main..main")).is_empty());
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
                None,
                &Filter {
                    since: Some(s),
                    ..Default::default()
                },
                10 * 86_400,
                0,
            )
            .len()
        };
        assert_eq!(since(Since::Week), 0);
        // A period (D-436): days from their start to their end.
        let day = |d: &str| Some(d.to_string());
        assert_eq!(since(Since::Range(day("1970-01-01"), day("1970-01-01"))), 4);
        assert_eq!(since(Since::Range(day("1970-01-02"), None)), 0);
        assert_eq!(since(Since::Range(None, day("1970-01-01"))), 4);
        let branch = |b: &[&str]| Filter {
            branches: b.iter().map(|b| b.to_string()).collect(),
            ..Default::default()
        };
        assert_eq!(ids(branch(&["main"])), ["m2aa", "m1aa", "base"]);
        assert_eq!(ids(branch(&["other"])), ["o1bb", "base"]);
        // Several, or HEAD (D-436).
        assert_eq!(ids(branch(&["main", "other"])).len(), 4);
        assert_eq!(ids(branch(&["HEAD"])), ["o1bb", "base"]);
        assert_eq!(
            ids(Filter {
                branches: vec!["main".into()],
                users: vec!["Bob".into()],
                text: "add".into(),
                ..Default::default()
            }),
            ["m1aa"]
        );
        assert_eq!(
            ids(Filter {
                users: vec!["Bob".into(), "Ann".into()],
                ..Default::default()
            })
            .len(),
            4
        );
    }
}
