//! Git in the workbench (ADR 0007, D-152): the project's repository,
//! read on a worker thread, results applied on the UI thread.
//!
//! - **Status** (changed and untracked files, the branch) after file
//!   changes and when Git's own state changes (a commit or a branch switch,
//!   perhaps from the terminal; the watcher notices `.git/HEAD`, the index
//!   and refs). File names in the Project tree and tabs take their status
//!   colours.
//! - **Changes in the editor:** each open file's text is diffed against
//!   `HEAD` (on the worker, from a rope clone) whenever it changes; the
//!   hunks become gutter markers, for that version of the text only.
//! - **Operations** (commit, push, …) run `git` on threads of their own
//!   and report back; status refreshes after each.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};

use oxide_editor::{ChangeKind, ChangeMarker};
use oxide_ui::Waker;
use oxide_ui::kit::WidgetId;
use oxide_vcs::merge::Merging;
use oxide_vcs::{
    BranchOps, Branches, Changed, FileStatus, Index, LineChangeKind, LocalChanges, NO_LIMIT,
    Remote, Repository, Revision, StatusKind, System, Target,
};

/// Said when something needs a staging area and the system has none.
pub(crate) const NO_INDEX: &str = "This version control system has no staging area";

/// `path`'s text in the current revision; `None` if it isn't there or
/// isn't text.
pub(crate) fn current_text(repo: &dyn Repository, path: &Path) -> Option<String> {
    text_at(repo, path, &Revision::Current)
}

/// `path`'s text at a revision; `None` if it isn't there or isn't text.
pub(crate) fn text_at(repo: &dyn Repository, path: &Path, at: &Revision) -> Option<String> {
    repo.content(path, at, NO_LIMIT).ok()?.into_text()
}

/// Said when something needs blame, or some lines' history, and the
/// system has none.
pub(crate) const NO_ANNOTATIONS: &str =
    "This version control system can't say who changed each line";
pub(crate) const NO_LINE_HISTORY: &str =
    "This version control system has no history for part of a file";

/// Said when a branch is asked for, and the system has none.
pub(crate) const NO_BRANCHES: &str = "This version control system has no branches";

/// Said when a tag is made or deleted, and the system has none.
pub(crate) const NO_TAGS: &str = "This version control system has no tags";

/// Said when something needs a server, and the system has none.
pub(crate) const NO_REMOTE: &str = "This version control system has no remotes";
pub(crate) const NO_PATCHES: &str = "This version control system has no patches";

/// What GitHub's and GitLab's features ask of `repo`.
pub(crate) fn hosting(repo: &dyn Repository) -> Result<&dyn oxide_vcs::Hosting, String> {
    let none = || format!("{} projects can't be on GitHub or GitLab", repo.system());
    repo.hosting().ok_or_else(none)
}

/// The remotes a hosting service may have the project at, by name, with
/// their addresses: the one in use first, then `origin`.
pub(crate) fn hosted_at(repo: &dyn Repository) -> Vec<(String, String)> {
    let (Some(hosting), Some(remote)) = (repo.hosting(), repo.remote()) else {
        return Vec::new();
    };
    let all = remote.addresses().unwrap_or_default();
    in_order(all, hosting.remote_in_use().as_deref())
}

fn in_order(mut all: Vec<(String, String)>, used: Option<&str>) -> Vec<(String, String)> {
    all.sort_by_key(|(name, _)| match name.as_str() {
        name if Some(name) == used => 0,
        "origin" => 1,
        _ => 2,
    });
    all
}

/// `repo`'s server side, or why there's none.
pub(crate) fn remote(repo: &dyn Repository) -> Result<&dyn Remote, String> {
    repo.remote().ok_or_else(|| NO_REMOTE.to_string())
}

/// Said when a conflict is to be settled, and the system has none.
pub(crate) const NO_MERGING: &str = "This version control system has no merges to resolve";

/// `repo`'s conflicts, or why it can't have any.
pub(crate) fn merging(repo: &dyn Repository) -> Result<&dyn Merging, String> {
    repo.merging().ok_or_else(|| NO_MERGING.to_string())
}

/// The version control systems OxIDE knows (ADR 0027): Git, and those the
/// app hands over ([`add_version_control`]).
static SYSTEMS: RwLock<Vec<&'static dyn System>> = RwLock::new(Vec::new());

/// A version control system other than Git, for every project. Before the
/// first window opens.
pub fn add_version_control(system: &'static dyn System) {
    let mut added = SYSTEMS.write().unwrap_or_else(|e| e.into_inner());
    if added.iter().all(|s| s.name() != system.name()) {
        added.push(system);
    }
}

/// Every system, Git first.
pub(crate) fn systems() -> Vec<&'static dyn System> {
    let added = SYSTEMS.read().unwrap_or_else(|e| e.into_inner());
    let git: &'static dyn System = &oxide_git::provider::Git;
    std::iter::once(git).chain(added.iter().copied()).collect()
}

/// Whether `name` is the folder a system keeps a repository in.
pub(crate) fn is_folder(name: &str) -> bool {
    systems().iter().any(|s| s.folder() == name)
}

/// The folders the systems keep repositories in.
pub fn folders() -> Vec<&'static str> {
    systems().iter().map(|s| s.folder()).collect()
}

/// Said when Git's own work is asked for in another system's repository.
const ONLY_GIT: &str = "Only Git repositories can do this";

/// The repository `path` is in, whichever system's: the one chosen
/// (`vcs_choice`), else the nearest, and where Git and another are in one
/// folder, the other: Git may be how it keeps its files. Only for a
/// project that's trusted: reading one may run what its settings say
/// (D-750).
pub(crate) fn find(path: &Path) -> Option<Arc<dyn Repository>> {
    if let Some(repo) = crate::vcs_choice::chosen(path).and_then(|(s, root)| s.find(&root)) {
        return Some(repo);
    }
    let all = systems();
    let found = all.iter().filter_map(|s| s.find(path));
    found.max_by_key(|r| r.root().components().count())
}

/// The system's own folder `path` is in (`.git`), in the repository at
/// `root`, whichever system's.
fn system_folder(root: &Path, path: &Path) -> Option<&'static str> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let is = |f: &&'static str| rel.components().any(|c| c.as_os_str() == *f);
    folders().into_iter().find(is)
}

/// What has changed in `repo`. In a folder with more than one system, each
/// takes the others' own folders for new files: they're left out, so that
/// none is committed or deleted. Git is told to ignore them too (in
/// `info/exclude`, this clone's own), as what takes every new file, such
/// as a stash or Stage All, doesn't go by this list.
pub(crate) fn changes(
    repo: &dyn Repository,
    changed: &Changed,
) -> Result<oxide_vcs::Status, String> {
    let mut status = repo.status(changed)?;
    let mut found: Vec<&'static str> = Vec::new();
    status.files.retain(|f| {
        let of = (f.kind == StatusKind::Untracked).then(|| system_folder(repo.root(), &f.path));
        let Some(folder) = of.flatten() else {
            return true;
        };
        if !found.contains(&folder) {
            found.push(folder);
        }
        false
    });
    if is_git(repo) {
        let file = oxide_git::ignore::exclude_file(repo.root());
        for folder in found {
            // Not written: they're still left out here.
            let _ = oxide_git::ignore::add_line(&file, &format!("{folder}/"));
        }
    }
    Ok(status)
}

/// Whether `dir` is a repository's own folder, whichever system's; it
/// needn't be trusted.
pub(crate) fn is_root(dir: &Path) -> bool {
    systems().iter().any(|s| s.is_root(dir))
}

/// Whether `path` is where the repository at `root` keeps its state.
pub(crate) fn is_state(root: &Path, path: &Path) -> bool {
    systems().iter().any(|s| s.is_state(root, path))
}

/// Whether it's a Git repository: what only Git does (`oxide-git`'s named
/// functions) can be asked of its folder.
pub(crate) fn is_git(repo: &dyn Repository) -> bool {
    repo.system() == oxide_git::provider::NAME
}

/// The branches of the repository `path` is in, for a project that isn't
/// the window's.
pub(crate) fn with_branches<T>(
    path: &Path,
    op: impl FnOnce(&dyn BranchOps) -> Result<T, String>,
) -> Result<T, String> {
    let repo = find(path).ok_or("Not in a repository")?;
    op(repo.branches().ok_or(NO_BRANCHES)?)
}

/// The revision a name in the workbench means: `HEAD`, the current one.
pub(crate) fn revision(name: &str) -> Revision {
    match name {
        "HEAD" => Revision::Current,
        _ => Revision::Id(name.to_string()),
    }
}

/// Commits the log loads.
const LOG_LIMIT: usize = 2_000;

/// A repository's blame thread: a large file's takes a second, which
/// status and markers shouldn't wait for. It ends with its sender.
fn blamer(vcs: Arc<dyn Repository>, done: Sender<Done>, waker: Option<Waker>) -> Sender<PathBuf> {
    let (tx, rx) = channel::<PathBuf>();
    std::thread::Builder::new()
        .name("git-blame".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                // Each file once, however often it was asked for meanwhile.
                let mut paths = vec![first];
                for path in rx.try_iter() {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
                for path in paths {
                    let result = match vcs.annotations() {
                        Some(blame) => blame.latest(&path),
                        None => Err(NO_ANNOTATIONS.into()),
                    };
                    if done.send(Done::Blame { path, result }).is_err() {
                        return;
                    }
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            }
        })
        .expect("spawn git-blame");
    tx
}

/// A hunk against `HEAD`, with the text it replaced (for showing and
/// rolling back).
#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub marker: ChangeMarker,
    /// The lines at `HEAD` (with their `\n`s), empty for an addition; with
    /// the staging area, an unstaged change's lines in the index.
    pub old_text: String,
    /// A staged change's lines in the index (D-655), to unstage it.
    pub index_lines: Option<std::ops::Range<usize>>,
}

/// Work for the reader thread.
enum Job {
    /// The status, and what may have changed since the last.
    Status(Changed),
    /// The log: every branch's history, and the refs.
    Log,
    /// The whole history searched (D-312).
    LogQuery(oxide_vcs::LogQuery),
    /// A commit's files.
    CommitFiles(String),
    /// The repository's worktrees (the Git window's Worktrees, D-428).
    Worktrees,
    /// Who last changed each line of a file at `HEAD`.
    Blame(PathBuf),
    /// A file at two commits (`None`: not there), for a commit's diff.
    Pair {
        path: PathBuf,
        old: Option<String>,
        new: String,
    },
    /// A file's text at `HEAD` (or at a commit), for a diff.
    Text { path: PathBuf, rev: Option<String> },
    Diff {
        editor: WidgetId,
        version: u64,
        path: PathBuf,
        text: ropey::Rope,
    },
}

/// What comes back.
pub enum Done {
    /// Files dropped into the project looked over, then copied in.
    CopyInPlanned(crate::file_drops::CopyPlan),
    CopiedIn(crate::file_drops::CopiedIn),
    /// An image a file names, decoded for Quick Definition's popup (S25):
    /// the editor, its version and caret when asked.
    ImagePopup {
        editor: oxide_ui::kit::WidgetId,
        version: u64,
        caret: usize,
        path: PathBuf,
        decoded: Option<crate::editors::Decoded>,
    },
    /// A background fetch's end (S19): files changed here that incoming
    /// commits change too (absolute), when asked.
    Fetched(Result<Vec<PathBuf>, String>),
    /// Files commits changed lately (S19), absolute; for the `HEAD` and
    /// days asked with.
    Recent(Vec<PathBuf>, (Option<String>, i64)),
    /// A page's address, type and text (S19: Open Source Code from URL).
    UrlSource(Result<(String, Option<String>, String), String>),
    /// Collect Logs and Diagnostic Data's zip (S19), or why not.
    Diagnostics(Result<PathBuf, String>),
    /// The external merge tool ended (S21): the file, and whether it
    /// ended well.
    ExternalMerge(PathBuf, Result<bool, String>),
    /// It ended for a change's file, which its result settled; `false`: it
    /// wrote none.
    MergedOutside(PathBuf, Result<bool, String>),
    /// A share's link, or why it failed (S21: Share in Playground).
    Shared(Result<String, String>),
    /// Check Connection's answer (S21: HTTP Proxy).
    ProxyCheck(Result<String, String>),
    /// Capture CPU Usage Data's report (S21), or why not.
    CpuReport(Result<PathBuf, String>),
    /// A tag's or branch's commit (S19: Go to Tag or Branch).
    RefCommit(Result<String, String>),
    /// `HEAD`'s id and message (S19: the commit notification's Edit
    /// Commit Message).
    HeadMessage(Result<(String, String), String>),
    /// The commits Amend can amend (S24), newest first: id and message.
    AmendTargets(Vec<(String, String)>),
    Status(Result<Vec<FileStatus>, String>, Branches),
    /// A repository's locks, by its root, and which asking they answer:
    /// kept by `poll`.
    Locks(PathBuf, u64, Result<Vec<oxide_vcs::locks::Lock>, String>),
    /// Another root's status and branches (S16), merged by `poll` into a
    /// `Status` before the workbench sees it.
    RootStatus(PathBuf, Result<Vec<FileStatus>, String>, Branches),
    /// A repository's current change (`WorkingChange`), read with its
    /// status.
    Working(PathBuf, Result<oxide_vcs::Change, String>),
    /// Another root's ignored files (S16), merged into `Ignored`.
    RootIgnored(PathBuf, Vec<PathBuf>),
    /// The repositories found inside the project (S16).
    Roots(Vec<PathBuf>),
    /// Another root's log (S16), merged by `poll` into a `Log`.
    RootLog(
        PathBuf,
        Result<(Vec<oxide_vcs::Commit>, Vec<oxide_vcs::Ref>), String>,
    ),
    Diff {
        editor: WidgetId,
        version: u64,
        hunks: Vec<Hunk>,
    },
    /// A file's text at `HEAD` (or `rev`), for a diff; `None` if it isn't
    /// there.
    Text {
        path: PathBuf,
        rev: Option<String>,
        text: Option<String>,
    },
    Log(Result<(Vec<oxide_vcs::Commit>, Vec<oxide_vcs::Ref>), String>),
    /// What a search of the history found (D-312).
    LogQuery(oxide_vcs::LogQuery, Result<Vec<oxide_vcs::Commit>, String>),
    CommitFiles(String, Vec<FileStatus>),
    /// The ignored files and folders (Show Ignored Files, S15).
    Ignored(Vec<PathBuf>),
    /// Configure GPG Key's (S24): the repository, GnuPG's secret keys and
    /// its signing config.
    GpgKeys(
        PathBuf,
        Vec<oxide_git::signing::SecretKey>,
        oxide_git::signing::SigningConfig,
    ),
    /// Signed commits found (S24), each with its `%G?`.
    SignatureMarks(HashMap<String, char>),
    /// A commit's signature (S24), for its details.
    Signature {
        commit: String,
        result: Result<Option<oxide_git::signing::Signature>, String>,
    },
    /// The staging area's state (D-655).
    StageStatus(Result<Vec<oxide_vcs::StageEntry>, String>),
    /// Another root's staging area (S16), merged into one
    /// [`StageStatus`](Self::StageStatus) by [`Git::poll`].
    RootStageStatus(PathBuf, Result<Vec<oxide_vcs::StageEntry>, String>),
    /// A file's texts for the three-way view (D-656).
    ThreeWayTexts {
        path: PathBuf,
        head: Option<String>,
        index: Option<String>,
        refresh: bool,
        /// The last write of the three-way views' the index read follows
        /// (`staging::index_writes`).
        seq: u64,
    },
    /// A file's text at a revision for Get from Revision (D-660): `None`,
    /// it isn't there.
    GotRevision {
        path: PathBuf,
        rev: String,
        text: Option<String>,
    },
    /// A file's text at a revision for Annotate Revision (D-662), and the
    /// line to show.
    RevisionText {
        path: PathBuf,
        rev: String,
        line: usize,
        text: Option<String>,
    },
    /// An annotated editor's blame (D-662): at a revision, ignoring some.
    BlameView {
        editor: WidgetId,
        result: Result<oxide_vcs::Blame, String>,
    },
    /// Interactively Rebase from Here's commits (D-664): the base and the
    /// commits, oldest first.
    RebaseCommits(Result<(Option<String>, Vec<oxide_vcs::Commit>), String>),
    /// A patch made (D-667): its text, the file name suggested, and
    /// whether it goes on the clipboard instead.
    PatchText {
        result: Result<String, String>,
        name: String,
        clipboard: bool,
    },
    /// A shelved file's diff (D-668): its text at `HEAD`, as shelved.
    ShelfDiff {
        path: PathBuf,
        head: String,
        shelved: String,
    },
    /// The stashes (D-666), for Unstash Changes.
    StashList(Result<Vec<oxide_git::stash::Stash>, String>),
    /// The files in conflict and what stopped (the Conflicts dialog,
    /// S15): for the dialog to open with (`open`), or after a change it
    /// asked for, with what to say (`note`).
    Conflicts {
        result: Result<(String, Vec<crate::conflicts_dialog::Conflicted>), String>,
        open: bool,
        note: Option<String>,
    },
    /// The Pull Requests window's list (S15) and your login, or why not.
    Prs(Result<(Vec<crate::github::Pr>, String), String>),
    /// A pull request's operation done (S15): what to say, or why not.
    PrOp(Result<String, String>),
    /// A pull request's page (D-1148), or why not.
    PrPage(Result<Box<crate::github_pr::PrPage>, String>),
    /// A page's changed files (D-1150), or why not.
    PrFiles(u64, Result<Vec<crate::pr_files::ChangedFile>, String>),
    /// A file's versions (base, head) for a page, or why not.
    PrFileText(u64, String, Result<(String, String), String>),
    /// Done quietly (a file marked viewed): only a failure is said.
    PrQuiet(Result<String, String>),
    /// A page's review submitted (its comments kept went with it), or why
    /// not.
    PageReviewed(u64, Result<String, String>),
    /// What a pull request's labels, assignees or reviewers (the field)
    /// may be (each name with its colour, a label's), what they are, and
    /// where its menu goes (D-1150).
    PrPick(
        crate::github::Pr,
        &'static str,
        Vec<String>,
        (f32, f32),
        Result<Vec<(String, Option<String>)>, String>,
    ),
    /// The repository's milestones for a pull request's menu under a
    /// point, with its own (D-1148).
    PrMilestones(
        crate::github::Pr,
        Option<u64>,
        (f32, f32),
        Result<Vec<crate::github_pr::Milestone>, String>,
    ),
    /// A pull request's commit (its hash and page), and whether it's in
    /// the repository here.
    PrCommit(String, String, bool),
    /// A review's files and threads (S15).
    PrReview(
        crate::github::Pr,
        Result<(Vec<crate::github::PrFile>, Vec<crate::github::Thread>), String>,
    ),
    /// A review's operation done (S15): it's read again after.
    ReviewOp(crate::github::Pr, Result<String, String>),
    /// A reviewed file's texts (S15): the review's number, the file, old
    /// and new.
    ReviewDiff(u64, String, Result<(String, String), String>),
    /// Create Pull Request's start (S15): the branch, the bases (the
    /// default first), a title and description from its commits.
    PrCreate(Result<(String, Vec<String>, String, String), String>),
    /// The repository's GitHub remote (S15), if it has one.
    GitHubRepo(Option<crate::github::Repo>),
    /// A web page to open (Open on GitHub, S15), or why there's none.
    OpenUrl(Result<String, String>),
    /// Copy Path's GitHub Repository URL (S19): the URL, to copy.
    CopyUrl(Result<String, String>),
    /// A GitHub login checked and its token kept (S15), or why not.
    GitHubLogin(Result<crate::github::Account, String>),
    /// Grant GitHub Access (D-1149): the GitHub CLI's one-time code (and
    /// its refresh, to wait on), or why it can't.
    GhCode(
        Result<
            (
                std::sync::Arc<oxide_git::forge::GhRefresh>,
                oxide_git::forge::DeviceCode,
            ),
            String,
        >,
    ),
    /// The code approved and the CLI's new token kept for the account,
    /// or why not.
    GhGranted(Result<crate::github::Account, String>),
    /// How many files `.worktreeinclude` names (New Worktree, S15).
    WorktreeIncludes(usize),
    /// Update Project's result (S15).
    Updated(Result<oxide_vcs::Updated, String>),
    /// The remotes (Manage Remotes, S15): for the dialog to open with
    /// (`open`), or after a change it asked for (the change's error, if
    /// it failed).
    Remotes {
        result: Result<Vec<oxide_vcs::RemoteAddress>, String>,
        open: bool,
    },
    /// A stash's files (D-666).
    StashFiles {
        name: String,
        result: Result<Vec<(char, PathBuf)>, String>,
    },
    /// A History tab's commits (D-659), each with the file's name there.
    History {
        id: u32,
        result: Result<Vec<(oxide_vcs::Commit, PathBuf)>, String>,
    },
    /// Several commits' changes combined (S24), for the log (`history`
    /// `None`) or a History or Compare tab; `ids` newest first.
    Combined {
        history: Option<u32>,
        ids: Vec<String>,
        result: Result<Vec<oxide_vcs::CombinedFile>, String>,
    },
    /// A History tab's commit's files (D-659).
    HistoryFiles {
        id: u32,
        commit: String,
        result: Result<Vec<FileStatus>, String>,
    },
    /// The ticked changes as a diff, for an agent to write a commit
    /// message for (D-1077).
    MessageDiff {
        diff: String,
        files: Vec<PathBuf>,
    },
    /// A file's texts for a staging diff (D-655): `HEAD`'s and the index's.
    StageTexts {
        path: PathBuf,
        staged: bool,
        head: Option<String>,
        index: Option<String>,
        /// The last index write the read follows (`staging::index_writes`).
        seq: u64,
        /// Read again for an open diff (the index changed): not brought
        /// forward.
        refresh: bool,
    },
    /// What a push would send, and its commits' files (D-650); `true`:
    /// asked for by Commit and Push.
    PushInfo(Result<crate::push_dialog::Loaded, String>, bool),
    /// The commit message's template, the history's authors, and whether
    /// there are commit hooks (D-651).
    CommitSetup(crate::commit_box::Setup),
    /// A profile's commit check, by its place, done (D-652).
    CommitCheck(u64, usize, Result<(), crate::profile::CheckFailure>),
    /// What Check TODO found (D-652).
    TodoChecked(u64, crate::commit_checks::TodoFound),
    /// A push's result (D-650), and what it was.
    Pushed(Result<String, oxide_vcs::PushError>, oxide_vcs::PushRequest),
    /// What the operation of this title did, to take back, and what to say
    /// of it; before its `Op`.
    Did(String, String, crate::operations::Did),
    /// The operations, newest first, for the nth ask.
    Operations(u64, Result<Vec<oxide_vcs::Logged>, String>),
    /// The repository's worktrees (D-428).
    Worktrees(Result<Vec<oxide_git::worktree::Listed>, String>),
    /// `HEAD` moved (a commit, a checkout, a pull): what was worked out
    /// at the old one (blame) is out of date (D-488).
    HeadMoved,
    /// A file's blame at `HEAD`: each `HEAD` line's commit.
    Blame {
        path: PathBuf,
        result: Result<oxide_vcs::LineCommits, String>,
    },
    Pair {
        path: PathBuf,
        new_rev: String,
        /// The old side's revision (S24), if there's one.
        old_rev: Option<String>,
        old: String,
        new: String,
    },
    /// GitLab (S24): a login checked; the project's GitLab remote.
    GitLabLogin(Result<crate::github::Account, String>),
    GitLabProject(Option<crate::gitlab::Project>),
    /// Create Gist (S24): its page, and what to do with it.
    Gist(Result<String, String>, crate::github_gist::After),
    /// Share Project on GitHub (S24): done, the repository's page; or
    /// made, with the files for its first commit.
    GitHubShared(Result<String, String>),
    ShareFiles(crate::github_share::Made, Vec<String>),
    /// When listed commits were committed (S24, Show Commit Timestamp).
    CommitTimes(HashMap<String, i64>),
    /// The user's email (S24, Highlight ▸ My Commits).
    LogUser(String),
    /// A merge's files (S24), for the log (`history` `None`) or a tab.
    MergeFiles {
        history: Option<u32>,
        id: String,
        result: Result<oxide_vcs::MergeFiles, String>,
    },
    /// A merge's resolved file at its first parent, the merge and its
    /// second parent (S24).
    MergeTexts {
        path: PathBuf,
        commit: String,
        parents: Vec<String>,
        texts: [String; 3],
    },
    /// A diff's sides' commits described (S24), for its titles.
    DiffTips {
        container: WidgetId,
        left: Option<String>,
        right: Option<String>,
    },
    /// An operation finished: its title and git's answer.
    Op(String, Result<String, String>),
    /// A checkout from the Branches popup (D-319), and how it went.
    Checkout {
        req: CheckoutReq,
        result: Result<oxide_vcs::Checkout, String>,
    },
    /// A list for the commits popup (D-320): what it's for, its rows.
    List {
        kind: ListKind,
        result: Result<Vec<crate::branches::commits::Item>, String>,
    },
    /// A local branch deleted (D-319): whether forced, and its tip.
    Deleted {
        name: String,
        result: Result<oxide_vcs::DeletedBranch, String>,
    },
    /// A conflicted file's versions, for a merge (D-308), or why there are
    /// no lines to merge (D-310).
    Merge {
        path: PathBuf,
        /// The change it's in, if not the files on disk.
        of: Option<crate::conflicts::Kept>,
        /// Its sides' names ([`Merging::names`]).
        names: Option<[String; 2]>,
        conflict: Result<oxide_vcs::merge::Conflict, String>,
    },
}

/// What a commits popup lists (D-320).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// The current branch against its upstream.
    Sync { upstream: String },
    /// The files that differ between a ref (its commit) and the working
    /// tree.
    WorkingTree {
        rev: String,
        commit: String,
        /// Only under this folder (relative; D-660).
        scope: Option<String>,
    },
    /// A file's or folder's revisions to compare with (D-660: Compare with
    /// Revision…).
    Revisions { path: PathBuf, file: bool },
    /// The files that differ between two commits (D-658: Compare
    /// Versions).
    Versions { old: String, new: String },
}

/// A checkout asked for (D-319): the branch, tag or revision; how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutReq {
    pub name: String,
    pub remote: bool,
    pub detach: bool,
    /// What becomes of local changes in the way.
    pub changes: LocalChanges,
    /// The branch it left, for the recent list.
    pub from: Option<String>,
}

impl CheckoutReq {
    pub fn target(&self) -> Target<'_> {
        if self.detach {
            Target::Detached(&self.name)
        } else if self.remote {
            Target::Remote(&self.name)
        } else {
            Target::Local(&self.name)
        }
    }
}

/// IntelliJ's file status colours (Darcula's `FileStatus` ones).
pub fn status_color(kind: StatusKind) -> oxide_ui::theme::Token {
    match kind {
        StatusKind::Modified | StatusKind::Renamed => oxide_ui::theme::VCS_MODIFIED,
        StatusKind::Added => oxide_ui::theme::VCS_ADDED,
        StatusKind::Deleted => oxide_ui::theme::VCS_DELETED,
        StatusKind::Untracked => oxide_ui::theme::VCS_UNTRACKED,
        StatusKind::Conflicted => oxide_ui::theme::VCS_CONFLICTED,
        StatusKind::Ignored => oxide_ui::theme::VCS_IGNORED,
    }
}

/// The hunks of `text` against `head`.
/// With the staging area (D-655), as IntelliJ's `GitStageLineStatusTracker`:
/// what isn't staged (the text against the index), and what is (the
/// index against `HEAD`, where the text still has it as staged), the
/// staged ones marked so and drawn hollow.
fn stage_hunks(head: &str, index: &str, text: &str) -> Vec<Hunk> {
    let mut out = hunks(index, text);
    let unstaged = oxide_vcs::line_changes(index, text);
    // An index line's place in the text, if the text hasn't changed it.
    let place = |il: usize| -> Option<usize> {
        let mut delta: isize = 0;
        for c in &unstaged {
            if il < c.old.start {
                break;
            }
            if il < c.old.end {
                return None;
            }
            delta += c.new.len() as isize - c.old.len() as isize;
        }
        Some((il as isize + delta).max(0) as usize)
    };
    let head_lines: Vec<&str> = head.split_inclusive('\n').collect();
    for c in oxide_vcs::line_changes(head, index) {
        let lines = if c.new.is_empty() {
            match place(c.new.start) {
                Some(at) => at..at,
                None => continue,
            }
        } else {
            match (place(c.new.start), place(c.new.end - 1)) {
                (Some(a), Some(b)) => a..b + 1,
                _ => continue,
            }
        };
        out.push(Hunk {
            old_text: head_lines
                .get(c.old.clone())
                .map(|l| l.concat())
                .unwrap_or_default(),
            marker: ChangeMarker {
                lines,
                kind: match c.kind {
                    LineChangeKind::Added => ChangeKind::Added,
                    LineChangeKind::Modified => ChangeKind::Modified,
                    LineChangeKind::Deleted => ChangeKind::Deleted,
                },
                staged: true,
                whitespace: false,
            },
            index_lines: Some(c.new),
        });
    }
    out.sort_by_key(|h| (h.marker.lines.start, h.marker.lines.end));
    out
}

pub(crate) fn hunks(head: &str, text: &str) -> Vec<Hunk> {
    let old_lines: Vec<&str> = head.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = text.split_inclusive('\n').collect();
    let squeeze = |ls: &[&str]| -> String { ls.concat().split_whitespace().collect() };
    oxide_vcs::line_changes(head, text)
        .into_iter()
        .map(|c| {
            let old = old_lines.get(c.old.clone()).unwrap_or(&[]);
            // Only whitespace changed (S19): the same text without it.
            let whitespace = c.kind == LineChangeKind::Modified
                && squeeze(old) == squeeze(new_lines.get(c.new.clone()).unwrap_or(&[]));
            Hunk {
                index_lines: None,
                old_text: old.concat(),
                marker: ChangeMarker {
                    lines: c.new,
                    kind: match c.kind {
                        LineChangeKind::Added => ChangeKind::Added,
                        LineChangeKind::Modified => ChangeKind::Modified,
                        LineChangeKind::Deleted => ChangeKind::Deleted,
                    },
                    staged: false,
                    whitespace,
                },
            }
        })
        .collect()
}

pub struct Git {
    /// The project's repository, whichever system it's in (ADR 0027).
    vcs: Option<Arc<dyn Repository>>,
    jobs: Option<Sender<Job>>,
    done_tx: Sender<Done>,
    done: Receiver<Done>,
    waker: Option<Waker>,
    /// Changed files, by absolute path.
    pub status: HashMap<PathBuf, StatusKind>,
    /// Bumped whenever `status` is read again (scopes of changed files,
    /// D-735).
    pub status_generation: u64,
    pub branches: Branches,
    /// The text version each editor's markers were asked for.
    asked: HashMap<WidgetId, u64>,
    /// Each editor's hunks, as last applied.
    pub hunks: HashMap<WidgetId, Vec<Hunk>>,
    /// The text version each editor's hunks are for (D-1152).
    pub hunks_version: HashMap<WidgetId, u64>,
    /// Operations running: their titles.
    pub running: Vec<String>,
    /// The project folder: where to look for a repository again (one may
    /// be created later, D-158), and where `git init` runs.
    project: PathBuf,
    /// The staging area is on (D-655): markers show what's staged, and
    /// each status read brings the staged and unstaged state too.
    pub staging: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The ignored files and folders (S15), read with each status: the
    /// Project view and tabs show them in the ignored colour, and the
    /// Commit window lists them with Show Ignored Files.
    pub ignored: Vec<PathBuf>,
    /// Safe Mode (D-750): version control is off, as IntelliJ's: no
    /// repository is read (its config may name programs git runs).
    held: bool,
    /// Several Git roots (S16, IntelliJ's Directory Mappings): the
    /// project's other repositories and their readers; each root's files,
    /// ignored files and branches as last read (merged into `status` and
    /// `ignored`); those found inside the project; and the mapping set
    /// (`None`: every one found).
    pub others: Vec<Arc<dyn Repository>>,
    other_jobs: Vec<(PathBuf, Sender<Job>)>,
    root_files: HashMap<PathBuf, Vec<FileStatus>>,
    root_ignored: HashMap<PathBuf, Vec<PathBuf>>,
    root_stage: HashMap<PathBuf, Vec<oxide_vcs::StageEntry>>,
    root_branches: HashMap<PathBuf, Branches>,
    /// How many times the operations were asked for.
    operations_asks: u64,
    detected: Vec<PathBuf>,
    mapping: Option<Vec<PathBuf>>,
    /// Each root's log as last read, and which root each commit is in
    /// (S16: the merged log's commits act in their own repository).
    root_logs: HashMap<PathBuf, (Vec<oxide_vcs::Commit>, Vec<oxide_vcs::Ref>)>,
    commit_roots: HashMap<String, PathBuf>,
    /// A repository in use has another system beside it to choose.
    pub(crate) choosable: bool,
    /// Another system was used until just now: what's still running in it
    /// ends here.
    leaving: Option<Receiver<Done>>,
    /// The files locked on the systems' servers.
    pub(crate) locks: crate::vcs_locks::Known,
    /// Each repository's current change, or why it couldn't be read, by its
    /// root; those of systems that have none aren't in it.
    pub(crate) working: HashMap<PathBuf, Result<oxide_vcs::Change, String>>,
}

impl Git {
    /// The repository `root` is in, if any.
    pub fn new(root: &Path) -> Self {
        let (done_tx, done) = channel();
        Self {
            vcs: find(root),
            jobs: None,
            done_tx,
            done,
            waker: None,
            status: HashMap::new(),
            status_generation: 0,
            branches: Branches::default(),
            asked: HashMap::new(),
            hunks: HashMap::new(),
            hunks_version: HashMap::new(),
            running: Vec::new(),
            project: root.to_path_buf(),
            staging: Default::default(),
            ignored: Vec::new(),
            held: false,
            others: Vec::new(),
            other_jobs: Vec::new(),
            root_files: HashMap::new(),
            root_ignored: HashMap::new(),
            root_stage: HashMap::new(),
            root_branches: HashMap::new(),
            operations_asks: 0,
            detected: Vec::new(),
            mapping: None,
            root_logs: HashMap::new(),
            commit_roots: HashMap::new(),
            choosable: false,
            leaving: None,
            locks: Default::default(),
            working: Default::default(),
        }
    }

    /// Turn version control off (Safe Mode, D-750) or on again: on, the
    /// repository is found and read as on opening.
    pub fn hold(&mut self, on: bool) {
        self.held = on;
        if on {
            self.vcs = None;
            self.others.clear();
            self.other_jobs.clear();
            self.locks.clear();
            self.working.clear();
            return;
        }
        self.refresh();
    }

    /// The systems chosen have changed: if a repository in use isn't in
    /// its one any more, everything's forgotten, and found and read again
    /// as on opening. Whether it was.
    pub(crate) fn follow_choice(&mut self) -> bool {
        let moved = |repo: &Arc<dyn Repository>, at: &Path| {
            find(at).is_some_and(|now| now.system() != repo.system() || now.root() != repo.root())
        };
        let primary = self.vcs.as_ref().is_some_and(|r| moved(r, &self.project));
        if self.held || !(primary || self.others.iter().any(|r| moved(r, r.root()))) {
            return false;
        }
        // The old readers' answers go nowhere.
        let (done_tx, done) = channel();
        self.done_tx = done_tx;
        self.leaving = Some(std::mem::replace(&mut self.done, done));
        let started = self.jobs.take().is_some();
        self.vcs = find(&self.project);
        self.others.clear();
        self.other_jobs.clear();
        self.status.clear();
        self.status_generation += 1;
        self.branches = Branches::default();
        self.ignored.clear();
        self.asked.clear();
        self.root_files.clear();
        self.root_ignored.clear();
        self.root_stage.clear();
        self.root_branches.clear();
        self.root_logs.clear();
        self.commit_roots.clear();
        self.locks.clear();
        self.working.clear();
        if started {
            self.start_readers();
        }
        true
    }

    /// Markers asked for again for every editor (D-655: what's staged
    /// changed).
    pub fn forget_markers(&mut self) {
        self.asked.clear();
    }

    /// Create a repository in the project folder (`git init`; D-158). It's
    /// found on the next refresh.
    pub fn init(&mut self) {
        let project = self.project.clone();
        self.run_in(project, "Create Git Repository", |root| {
            oxide_git::cli::init(root)
        });
    }

    /// Start the reader thread (on the first frame, with the waker), and
    /// look for the project's other repositories (S16 multi-root).
    fn start(&mut self, waker: &Waker) {
        self.waker = Some(waker.clone());
        if self.jobs.is_some() {
            return;
        }
        self.start_readers();
    }

    /// The primary's reader, then the search for other roots.
    fn start_readers(&mut self) {
        let Some(vcs) = self.vcs.clone() else {
            return;
        };
        self.jobs = Some(self.reader(vcs, None, self.waker.clone()));
        self.detect_roots();
        self.refresh();
    }

    /// Tests: the readers started without a window to wake.
    #[cfg(test)]
    pub fn start_for_tests(&mut self) {
        if self.jobs.is_none() {
            self.start_readers();
        }
    }

    /// A repository's reader thread: status, markers, texts, log; blame
    /// goes on to a thread of its own.
    /// `other`: another root's (its status and ignored files said as its
    /// own; the staging area and log are the primary's).
    fn reader(
        &self,
        vcs: Arc<dyn Repository>,
        other: Option<PathBuf>,
        waker: Option<Waker>,
    ) -> Sender<Job> {
        let (tx, rx) = channel::<Job>();
        let done = self.done_tx.clone();
        let w = waker;
        let staging = self.staging.clone();
        let blames = blamer(vcs.clone(), done.clone(), w.clone());
        std::thread::Builder::new()
            .name("git-reader".into())
            .spawn(move || {
                let mut heads: HashMap<PathBuf, Option<String>> = HashMap::new();
                let mut indexes: HashMap<PathBuf, Option<String>> = HashMap::new();
                // The current revision, once a status has said it.
                let mut current: Option<Option<String>> = None;
                let text_at = |path: &Path, at: Revision| text_at(&*vcs, path, &at);
                while let Ok(first) = rx.recv() {
                    // Take everything queued: status once, the latest
                    // diff per editor.
                    let mut status: Option<Changed> = None;
                    let mut diffs: Vec<Job> = Vec::new();
                    let mut texts: Vec<(PathBuf, Option<String>)> = Vec::new();
                    let mut log = false;
                    // Only the latest search: typing asks for one a key.
                    let mut query: Option<oxide_vcs::LogQuery> = None;
                    let mut files: Option<String> = None;
                    let mut worktrees = false;
                    let mut pairs: Vec<(PathBuf, Option<String>, String)> = Vec::new();
                    for job in std::iter::once(first).chain(rx.try_iter()) {
                        match job {
                            Job::Status(changed) => {
                                status = Some(match status.take() {
                                    Some(before) => before.and(changed),
                                    None => changed,
                                });
                            }
                            Job::Log => log = true,
                            Job::LogQuery(q) => query = Some(q),
                            Job::CommitFiles(id) => files = Some(id),
                            Job::Worktrees => worktrees = true,
                            Job::Blame(p) => {
                                let _ = blames.send(p);
                            }
                            Job::Pair { path, old, new } => pairs.push((path, old, new)),
                            Job::Text { path, rev } => texts.push((path, rev)),
                            Job::Diff { editor, .. } => {
                                diffs.retain(
                                    |d| !matches!(d, Job::Diff { editor: e, .. } if *e == editor),
                                );
                                diffs.push(job);
                            }
                        }
                    }
                    if let Some(changed) = status {
                        let st = changes(&*vcs, &changed).map(|st| {
                            let moved = current.as_ref().is_some_and(|c| *c != st.current);
                            current = Some(st.current);
                            (st.files, moved)
                        });
                        if matches!(st, Ok((_, true))) {
                            heads.clear();
                            if done.send(Done::HeadMoved).is_err() {
                                return;
                            }
                        }
                        let st = st.map(|(files, _)| files);
                        let br = vcs
                            .branches()
                            .and_then(|b| b.list().ok())
                            .unwrap_or_default();
                        // First, so that the files are listed as its.
                        if let Some(working) = vcs.working_change() {
                            let said = Done::Working(vcs.root().to_path_buf(), working.current());
                            if done.send(said).is_err() {
                                return;
                            }
                        }
                        let said = match &other {
                            None => Done::Status(st, br),
                            Some(r) => Done::RootStatus(r.clone(), st, br),
                        };
                        if done.send(said).is_err() {
                            return;
                        }
                        // The staging area's state (D-655); the index may
                        // have changed: its texts read again.
                        indexes.clear();
                        if staging.load(std::sync::atomic::Ordering::Relaxed)
                            && let Some(index) = vcs.index()
                        {
                            let st = index.status();
                            let said = match &other {
                                None => Done::StageStatus(st),
                                Some(r) => Done::RootStageStatus(r.clone(), st),
                            };
                            if done.send(said).is_err() {
                                return;
                            }
                        }
                        // The ignored files (S15): about 40 ms with
                        // OxIDE's own `target`, git listing an ignored
                        // folder once, without looking inside.
                        let ignored = vcs.ignored().unwrap_or_default();
                        let said = match &other {
                            None => Done::Ignored(ignored),
                            Some(r) => Done::RootIgnored(r.clone(), ignored),
                        };
                        if done.send(said).is_err() {
                            return;
                        }
                    }
                    if log {
                        let l = vcs.log(LOG_LIMIT).and_then(|c| Ok((c, vcs.refs()?)));
                        let said = match &other {
                            None => Done::Log(l),
                            Some(r) => Done::RootLog(r.clone(), l),
                        };
                        if done.send(said).is_err() {
                            return;
                        }
                    }
                    if let Some(q) = query {
                        let found = vcs.search(&q, LOG_LIMIT);
                        if done.send(Done::LogQuery(q, found)).is_err() {
                            return;
                        }
                    }
                    if let Some(id) = files {
                        let f = vcs.commit_files(&id).unwrap_or_default();
                        if done.send(Done::CommitFiles(id, f)).is_err() {
                            return;
                        }
                    }
                    if worktrees && is_git(&*vcs) {
                        let l = oxide_git::worktree::list(vcs.root());
                        if done.send(Done::Worktrees(l)).is_err() {
                            return;
                        }
                    }
                    for (path, old, new) in pairs {
                        let old_text = old
                            .clone()
                            .and_then(|r| text_at(&path, Revision::Id(r)))
                            .unwrap_or_default();
                        let new_text =
                            text_at(&path, Revision::Id(new.clone())).unwrap_or_default();
                        if done
                            .send(Done::Pair {
                                path,
                                new_rev: new,
                                old_rev: old,
                                old: old_text,
                                new: new_text,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    for (path, rev) in texts {
                        let at = rev.clone().map_or(Revision::Current, Revision::Id);
                        let text = text_at(&path, at);
                        if done.send(Done::Text { path, rev, text }).is_err() {
                            return;
                        }
                    }
                    for job in diffs {
                        let Job::Diff {
                            editor,
                            version,
                            path,
                            text,
                        } = job
                        else {
                            continue;
                        };
                        let head = heads
                            .entry(path.clone())
                            .or_insert_with(|| text_at(&path, Revision::Current))
                            .clone();
                        let staged = staging.load(std::sync::atomic::Ordering::Relaxed);
                        let index = if let (true, Some(index)) = (staged, vcs.index()) {
                            indexes
                                .entry(path.clone())
                                .or_insert_with(|| index.text(&path))
                                .clone()
                        } else {
                            None
                        };
                        let hunks = match (&head, &index) {
                            (Some(h), Some(i)) => stage_hunks(h, i, &text.to_string()),
                            (Some(h), None) => hunks(h, &text.to_string()),
                            (None, Some(i)) => hunks(i, &text.to_string()),
                            (None, None) => Vec::new(),
                        };
                        if done
                            .send(Done::Diff {
                                editor,
                                version,
                                hunks,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    if let Some(w) = &w {
                        w.wake();
                    }
                }
            })
            .expect("spawn git-reader");
        tx
    }

    /// Look for the project's other repositories off the UI thread
    /// (S16): they come back as [`Done::Roots`].
    fn detect_roots(&mut self) {
        let (project, done, waker) = (
            self.project.clone(),
            self.done_tx.clone(),
            self.waker.clone(),
        );
        std::thread::Builder::new()
            .name("git-roots".into())
            .spawn(move || {
                let all = systems();
                let found = all.iter().flat_map(|s| s.inside(&project));
                let mut found: Vec<PathBuf> = found.collect();
                found.sort();
                found.dedup();
                let _ = done.send(Done::Roots(found));
                if let Some(w) = waker {
                    w.wake();
                }
            })
            .expect("spawn git-roots");
    }

    /// Directory Mappings (S16): the roots to use besides the primary
    /// (`None`: every repository found inside the project). Readers start
    /// for new ones; gone ones are forgotten.
    pub fn set_mapping(&mut self, mapping: Option<Vec<PathBuf>>) {
        if self.mapping == mapping {
            return;
        }
        self.mapping = mapping;
        self.apply_roots();
    }

    /// The other roots as the mapping (or what was found) says.
    fn apply_roots(&mut self) {
        let primary = self.primary_root();
        let wanted: Vec<PathBuf> = self
            .mapping
            .clone()
            .unwrap_or_else(|| self.detected.clone())
            .into_iter()
            .map(|p| p.canonicalize().unwrap_or(p))
            .filter(|p| Some(p) != primary.as_ref())
            .collect();
        let before = self.others.len();
        self.others.retain(|r| wanted.iter().any(|w| w == r.root()));
        self.other_jobs.retain(|(root, _)| wanted.contains(root));
        self.root_files
            .retain(|r, _| Some(r) == primary.as_ref() || wanted.contains(r));
        self.root_ignored
            .retain(|r, _| Some(r) == primary.as_ref() || wanted.contains(r));
        self.root_stage
            .retain(|r, _| Some(r) == primary.as_ref() || wanted.contains(r));
        self.root_branches.retain(|r, _| wanted.contains(r));
        let mut added = self.others.len() != before;
        for w in wanted {
            if self.others.iter().any(|r| r.root() == w) {
                continue;
            }
            let Some(repo) = find(&w).filter(|r| r.root() == w) else {
                continue;
            };
            if self.jobs.is_some() {
                let tx = self.reader(repo.clone(), Some(w.clone()), self.waker.clone());
                self.other_jobs.push((w.clone(), tx));
            }
            self.others.push(repo);
            added = true;
        }
        if added {
            self.refresh();
        }
    }

    /// Every root: the primary first, then the others.
    pub fn roots(&self) -> Vec<PathBuf> {
        let others = self.others.iter().map(|r| r.root().to_path_buf());
        self.primary_root().into_iter().chain(others).collect()
    }

    /// The repository `path` is in: the deepest that holds it.
    pub fn repository(&self, path: &Path) -> Option<Arc<dyn Repository>> {
        let root = self.root_of(path)?;
        if self.primary_root().as_ref() == Some(&root) {
            return self.vcs.clone();
        }
        self.others.iter().find(|r| r.root() == root).cloned()
    }

    /// The project's own repository.
    pub(crate) fn vcs(&self) -> Option<&Arc<dyn Repository>> {
        self.vcs.as_ref()
    }

    /// The project's version control system's name; Git's without a
    /// repository, as that's what's offered then.
    pub(crate) fn system(&self) -> &'static str {
        match &self.vcs {
            Some(repo) => repo.system(),
            None => oxide_git::provider::NAME,
        }
    }

    /// Whether the project is in another system's repository, so only what
    /// every system shares is offered.
    pub(crate) fn only_shared(&self) -> bool {
        self.vcs.as_ref().is_some_and(|r| !is_git(&**r))
    }

    /// The one way the project's system updates, if it has only one
    /// ([`oxide_vcs::Remote::only_method`]).
    pub(crate) fn only_method(&self) -> Option<oxide_vcs::UpdateMethod> {
        self.vcs.as_ref()?.remote()?.only_method()
    }

    /// What can be done with the branches in the project's own repository.
    /// Without one, as Git.
    pub(crate) fn branches_offer(&self) -> crate::branches::model::Offers {
        use crate::branches::model::Offers;
        self.vcs.as_ref().map_or(Offers::ALL, |repo| Offers {
            git: is_git(&**repo),
            renames: repo.branches().is_some_and(|b| b.renames()),
            tags: repo.tags().is_some(),
            patches: repo.patches().is_some(),
            operations: repo.operations().is_some(),
        })
    }

    /// Read the project's own repository's operations.
    pub(crate) fn list_operations(&mut self, limit: usize) {
        self.operations_asks += 1;
        let n = self.operations_asks;
        self.spawn_primary(move |repo| {
            let list = repo.operations().map(|o| o.list(limit));
            Done::Operations(n, list.unwrap_or_else(|| Ok(Vec::new())))
        });
    }

    /// Whether the `n`th ask is the last: a later one's answer is newer.
    pub(crate) fn operations_asked(&self, n: u64) -> bool {
        self.operations_asks == n
    }

    /// Whether the project can be on GitHub or GitLab. Without a
    /// repository, as Git.
    pub(crate) fn hosts(&self) -> bool {
        self.vcs.as_ref().is_none_or(|r| r.hosting().is_some())
    }

    /// Whether a push can replace the server's commits. Without a
    /// repository, as Git.
    pub(crate) fn forces(&self) -> bool {
        let repo = self.vcs.as_ref();
        repo.is_none_or(|r| r.remote().is_some_and(|r| r.forces()))
    }

    /// The project's repository, as if it had been found.
    #[cfg(test)]
    pub(crate) fn set_for_tests(&mut self, repo: Option<Arc<dyn Repository>>) {
        self.vcs = repo;
    }

    /// The project's own repository's root, when it's Git's.
    pub(crate) fn git_root(&self) -> Option<PathBuf> {
        let repo = self.vcs.as_ref().filter(|r| is_git(&***r))?;
        Some(repo.root().to_path_buf())
    }

    /// The project's own repository's root.
    pub(crate) fn primary_root(&self) -> Option<PathBuf> {
        self.vcs.as_ref().map(|r| r.root().to_path_buf())
    }

    /// The repositories found inside the project (S16), mapped or not.
    pub fn detected(&self) -> &[PathBuf] {
        &self.detected
    }

    /// The root `path` is in: the deepest that holds it.
    pub fn root_of(&self, path: &Path) -> Option<PathBuf> {
        self.roots()
            .into_iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
    }

    /// The reader for `path`'s root.
    fn sender_for(&self, path: &Path) -> Option<&Sender<Job>> {
        let root = self.root_of(path)?;
        if self.primary_root().as_ref() == Some(&root) {
            return self.jobs.as_ref();
        }
        self.other_jobs
            .iter()
            .find(|(r, _)| *r == root)
            .map(|(_, tx)| tx)
    }

    /// Each root's branches (S16): the primary's, then the others'.
    pub fn branches_of(&self, root: &Path) -> Option<&Branches> {
        if self.primary_root().as_deref() == Some(root) {
            return Some(&self.branches);
        }
        self.root_branches.get(root)
    }

    /// Every root's status, merged: the primary's files first.
    fn combined_status(&self) -> Vec<FileStatus> {
        let mut out = Vec::new();
        for r in self.roots() {
            if let Some(f) = self.root_files.get(&r) {
                out.extend(f.iter().cloned());
            }
        }
        out
    }

    /// Every root's staging area, merged: the primary's first.
    fn combined_stage(&self) -> Vec<oxide_vcs::StageEntry> {
        let mut out = Vec::new();
        for r in self.roots() {
            if let Some(e) = self.root_stage.get(&r) {
                out.extend(e.iter().cloned());
            }
        }
        out
    }

    /// Every root's ignored files; a root (or a folder holding one) that
    /// another repository ignores isn't (its own files are shown).
    fn combined_ignored(&self) -> Vec<PathBuf> {
        let roots = self.roots();
        let mut out = Vec::new();
        for r in &roots {
            if let Some(f) = self.root_ignored.get(r) {
                out.extend(
                    f.iter()
                        .filter(|p| !roots.iter().any(|o| o != r && o.starts_with(p)))
                        .cloned(),
                );
            }
        }
        out
    }

    /// Ask for status again (and re-diff every editor: `HEAD` may have
    /// moved).
    pub fn refresh(&mut self) {
        self.refresh_changed(Changed::Everything);
    }

    /// [`refresh`](Self::refresh), knowing what may have changed: each
    /// root is told of its own files.
    pub fn refresh_changed(&mut self, changed: Changed) {
        if self.held {
            return;
        }
        // No repository yet: perhaps one was created since (`git init` in
        // the terminal or from the Commit window, D-158).
        if self.vcs.is_none() {
            self.vcs = find(&self.project);
            if self.vcs.is_some()
                && let Some(w) = self.waker.clone()
            {
                self.start(&w);
                return;
            }
        }
        let roots = self.roots();
        // As `root_of`: the deepest root holding a file.
        let inner = |root: &Path, p: &Path| {
            !roots
                .iter()
                .any(|r| r != root && r.starts_with(root) && p.starts_with(r))
        };
        let within = |root: &Path| match &changed {
            Changed::Everything => Changed::Everything,
            Changed::Paths(paths) => Changed::Paths(
                paths
                    .iter()
                    .filter(|p| p.starts_with(root) && inner(root, p))
                    .cloned()
                    .collect(),
            ),
        };
        if let (Some(tx), Some(root)) = (&self.jobs, self.primary_root()) {
            let _ = tx.send(Job::Status(within(&root)));
        }
        for (root, tx) in &self.other_jobs {
            let _ = tx.send(Job::Status(within(root)));
        }
        if self.jobs.is_some() {
            self.asked.clear();
        }
    }

    /// Ask for `editor`'s markers if its text changed since last asked.
    pub fn diff(&mut self, editor: WidgetId, path: &Path, version: u64, text: &ropey::Rope) {
        if self.asked.get(&editor) == Some(&version) {
            return;
        }
        if let Some(tx) = self.sender_for(path).cloned() {
            self.asked.insert(editor, version);
            let _ = tx.send(Job::Diff {
                editor,
                version,
                path: path.to_path_buf(),
                text: text.clone(),
            });
        }
    }

    /// Ask for `path`'s text at `HEAD` (or `rev`); it comes back as
    /// [`Done::Text`].
    pub fn text(&mut self, path: &Path, rev: Option<String>) {
        if let Some(tx) = self.sender_for(path) {
            let _ = tx.send(Job::Text {
                path: path.to_path_buf(),
                rev,
            });
        }
    }

    /// Ask for the log (every branch, up to [`LOG_LIMIT`] commits), every
    /// root's (S16).
    pub fn log(&mut self) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(Job::Log);
        }
        for (_, tx) in &self.other_jobs {
            let _ = tx.send(Job::Log);
        }
    }

    /// The repository a commit of the log is in (S16).
    pub fn commit_root(&self, id: &str) -> Option<PathBuf> {
        self.commit_roots
            .get(id)
            .cloned()
            .or_else(|| self.primary_root())
    }

    /// Every root's log merged (S16): newest first; another root's
    /// commits marked with its folder's name (`[lib] …`), its refs too.
    fn combined_log(&mut self) -> Option<(Vec<oxide_vcs::Commit>, Vec<oxide_vcs::Ref>)> {
        let roots = self.roots();
        let primary = roots.first()?.clone();
        let (mut commits, mut refs) = self.root_logs.get(&primary)?.clone();
        self.commit_roots.clear();
        for c in &commits {
            self.commit_roots.insert(c.id.clone(), primary.clone());
        }
        for root in roots.iter().skip(1) {
            let Some((cs, rs)) = self.root_logs.get(root) else {
                continue;
            };
            let name = root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            for c in cs {
                self.commit_roots.insert(c.id.clone(), root.clone());
                let mut c = c.clone();
                c.summary = format!("[{name}] {}", c.summary);
                commits.push(c);
            }
            for r in rs {
                let mut r = r.clone();
                r.name = format!("{name}: {}", r.name);
                refs.push(r);
            }
        }
        if roots.len() > 1 {
            commits.sort_by_key(|c| std::cmp::Reverse(c.time));
        }
        Some((commits, refs))
    }

    /// Search the whole history (D-312), off the UI thread.
    pub fn log_query(&mut self, q: oxide_vcs::LogQuery) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(Job::LogQuery(q));
        }
    }

    /// Ask for a commit's files.
    pub fn commit_files(&mut self, id: &str) {
        let tx = match self.commit_root(id) {
            Some(r) if self.primary_root().as_ref() != Some(&r) => self
                .other_jobs
                .iter()
                .find(|(x, _)| *x == r)
                .map(|(_, t)| t),
            _ => self.jobs.as_ref(),
        };
        if let Some(tx) = tx {
            let _ = tx.send(Job::CommitFiles(id.to_string()));
        }
    }

    /// Ask for the repository's worktrees (D-428).
    pub fn worktrees(&mut self) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(Job::Worktrees);
        }
    }

    /// Ask for `path`'s blame at `HEAD`.
    /// Ask for `path`'s blame. False if it couldn't be asked yet (the
    /// reader not started: the repository still opening, D-488).
    pub fn blame(&mut self, path: &Path) -> bool {
        match self.sender_for(path) {
            Some(tx) => tx.send(Job::Blame(path.to_path_buf())).is_ok(),
            None => false,
        }
    }

    /// Ask for `path` at `old` and `new` (commit ids).
    pub fn pair(&mut self, path: &Path, old: Option<String>, new: &str) {
        if let Some(tx) = self.sender_for(path) {
            let _ = tx.send(Job::Pair {
                path: path.to_path_buf(),
                old,
                new: new.to_string(),
            });
        }
    }

    /// Forget editors that closed.
    pub fn retain(&mut self, open: &[WidgetId]) {
        self.asked.retain(|e, _| open.contains(e));
        self.hunks.retain(|e, _| open.contains(e));
        self.hunks_version.retain(|e, _| open.contains(e));
    }

    /// Run `op`, something only Git does, off the UI thread; `title` for
    /// the background tasks indicator and the status bar.
    pub fn run(
        &mut self,
        title: &str,
        op: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
    ) {
        if let Some(root) = self.primary_root() {
            self.run_at(&root, title, op);
        }
    }

    /// Run `op` in `root` off the UI thread.
    fn run_in(
        &mut self,
        root: PathBuf,
        title: &str,
        op: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
    ) {
        let done = self.done_tx.clone();
        let waker = self.waker.clone();
        let t = title.to_string();
        self.running.push(t.clone());
        std::thread::Builder::new()
            .name("git-op".into())
            .spawn(move || {
                let result = op(&root);
                let _ = done.send(Done::Op(t, result));
                if let Some(w) = waker {
                    w.wake();
                }
            })
            .expect("spawn git-op");
    }

    /// [`run`](Self::run) in `path`'s root (S16: a file in another
    /// repository is that repository's business): Git's own work, which
    /// fails in another system's.
    pub fn run_at(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
    ) {
        self.run_repo(path, title, move |repo| match is_git(repo) {
            true => op(repo.root()),
            false => Err(ONLY_GIT.into()),
        });
    }

    /// [`run_at`](Self::run_at), on the repository `path` is in, whichever
    /// system's it is (ADR 0027).
    pub fn run_repo(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&dyn Repository) -> Result<String, String> + Send + 'static,
    ) {
        let Some(repo) = self.repository(path) else {
            return;
        };
        let root = repo.root().to_path_buf();
        self.run_in(root, title, move |_| op(&*repo));
    }

    /// [`run_repo`](Self::run_repo) on its staging area.
    pub fn run_index(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&dyn Repository, &dyn Index) -> Result<(), String> + Send + 'static,
    ) {
        self.run_repo(path, title, move |repo| {
            let index = repo.index().ok_or(NO_INDEX)?;
            op(repo, index).map(|()| String::new())
        });
    }

    /// [`run_repo`](Self::run_repo) on its branches.
    pub fn run_branches(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&dyn BranchOps) -> Result<String, String> + Send + 'static,
    ) {
        self.run_repo(path, title, move |repo| {
            op(repo.branches().ok_or(NO_BRANCHES)?)
        });
    }

    /// [`run_repo`](Self::run_repo) on its conflicts and what stopped on
    /// them.
    pub fn run_merging(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&dyn Merging) -> Result<String, String> + Send + 'static,
    ) {
        self.run_repo(path, title, move |repo| op(merging(repo)?));
    }

    /// The operation stopped part way in the project's own repository.
    pub fn stopped(&self) -> Option<oxide_vcs::Operation> {
        self.vcs.as_ref()?.merging()?.stopped()
    }

    /// [`run_repo`](Self::run_repo) on its server side.
    pub fn run_remote(
        &mut self,
        path: &Path,
        title: &str,
        op: impl FnOnce(&dyn Remote) -> Result<String, String> + Send + 'static,
    ) {
        self.run_repo(path, title, move |repo| op(remote(repo)?));
    }

    /// Every repository: the primary first, then the others.
    pub fn repositories(&self) -> Vec<Arc<dyn Repository>> {
        self.vcs.iter().chain(&self.others).cloned().collect()
    }

    /// [`spawn_repo`](Self::spawn_repo) on the project's own repository.
    pub fn spawn_primary(&mut self, f: impl FnOnce(&dyn Repository) -> Done + Send + 'static) {
        if let Some(root) = self.primary_root() {
            self.spawn_repo(&root, f);
        }
    }

    /// Run `f` off the UI thread on the repository `path` is in; what it
    /// returns comes back from `poll`.
    pub fn spawn_repo(
        &mut self,
        path: &Path,
        f: impl FnOnce(&dyn Repository) -> Done + Send + 'static,
    ) {
        let Some(repo) = self.repository(path) else {
            return;
        };
        self.spawn_free(move || f(&*repo));
    }

    /// [`spawn`](Self::spawn) in `path`'s root (S16).
    pub fn spawn_at(&mut self, path: &Path, f: impl FnOnce(&Path) -> Done + Send + 'static) {
        if self.repository(path).is_some_and(|r| is_git(&*r)) {
            self.spawn_repo(path, move |repo| f(repo.root()));
        }
    }

    /// Run `f`, something only Git does, in the project's own repository
    /// off the UI thread; what it returns comes back from `poll` (D-319).
    /// Nothing, in another system's.
    pub fn spawn(&mut self, f: impl FnOnce(&Path) -> Done + Send + 'static) {
        if let Some(root) = self.git_root() {
            self.spawn_at(&root, f);
        }
    }

    /// `f` off the UI thread, repository or not (GitHub's accounts, S15).
    pub fn spawn_free(&mut self, f: impl FnOnce() -> Done + Send + 'static) {
        let answer = self.answer();
        std::thread::Builder::new()
            .name("git-free-op".into())
            .spawn(move || {
                answer(f());
            })
            .expect("spawn git-free-op");
    }

    /// Sends what a thread has done to `poll`.
    pub(crate) fn answer(&self) -> impl Fn(Done) + Send + Sync + use<> {
        let (done, waker) = (self.done_tx.clone(), self.waker.clone());
        move |d| {
            let _ = done.send(d);
            if let Some(w) = &waker {
                w.wake();
            }
        }
    }

    /// The branch the repository at `root` is on, as last read.
    pub(crate) fn branch_of(&self, root: &Path) -> Option<String> {
        if self.primary_root().as_deref() == Some(root) {
            return self.branches.current.clone();
        }
        self.root_branches.get(root)?.current.clone()
    }

    /// Ask for a conflicted file's three versions (D-308), on disk or in
    /// the change `of`, off the UI thread.
    pub fn merge_sides(&mut self, path: &Path, of: Option<crate::conflicts::Kept>) {
        let file = path.to_path_buf();
        let at = of.as_ref().map_or(path, |of| &of.root).to_path_buf();
        self.spawn_repo(&at, move |repo| {
            let kept = of.as_ref().map(|of| of.id.as_str());
            let mut names = None;
            let conflict = crate::conflicts::with(repo, kept, |m| {
                names = m.names(&file);
                m.conflict(&file)
            });
            Done::Merge {
                path: file,
                of,
                names,
                conflict,
            }
        });
    }

    /// Each frame: start (once there's a waker), and take what's done.
    pub fn poll(&mut self, waker: Option<&Waker>) -> Vec<Done> {
        if let Some(w) = waker {
            self.start(w);
        }
        let mut raw: Vec<Done> = self.done.try_iter().collect();
        if let Some(leaving) = &self.leaving {
            let ends = |d: &Done| matches!(d, Done::Op(..) | Done::Pushed(..));
            raw.extend(leaving.try_iter().filter(ends));
            if self.running.is_empty() {
                self.leaving = None;
            }
        }
        // Each root's status and ignored files kept, and said merged
        // (S16): the workbench sees one status, one list of ignored files.
        let mut done: Vec<Done> = Vec::with_capacity(raw.len());
        for d in raw {
            let primary = self.primary_root();
            match d {
                Done::Status(Ok(files), branches) => {
                    if let Some(p) = primary {
                        self.root_files.insert(p, files);
                    }
                    done.push(Done::Status(Ok(self.combined_status()), branches));
                }
                Done::RootStatus(root, Ok(files), branches) => {
                    if self.others.iter().any(|r| r.root() == root) {
                        self.root_files.insert(root.clone(), files);
                        self.root_branches.insert(root, branches);
                        done.push(Done::Status(
                            Ok(self.combined_status()),
                            self.branches.clone(),
                        ));
                    }
                }
                Done::RootStatus(_, Err(_), _) => {}
                Done::StageStatus(Ok(entries)) => {
                    if let Some(p) = primary {
                        self.root_stage.insert(p, entries);
                    }
                    done.push(Done::StageStatus(Ok(self.combined_stage())));
                }
                Done::RootStageStatus(root, Ok(entries)) => {
                    if self.others.iter().any(|r| r.root() == root) {
                        self.root_stage.insert(root, entries);
                        done.push(Done::StageStatus(Ok(self.combined_stage())));
                    }
                }
                Done::RootStageStatus(_, Err(_)) => {}
                Done::Ignored(paths) => {
                    if let Some(p) = primary {
                        self.root_ignored.insert(p, paths);
                    }
                    done.push(Done::Ignored(self.combined_ignored()));
                }
                Done::RootIgnored(root, paths) => {
                    if self.others.iter().any(|r| r.root() == root) {
                        self.root_ignored.insert(root, paths);
                        done.push(Done::Ignored(self.combined_ignored()));
                    }
                }
                Done::Log(Ok(log)) => {
                    if let Some(p) = primary {
                        self.root_logs.insert(p, log);
                    }
                    if let Some(all) = self.combined_log() {
                        done.push(Done::Log(Ok(all)));
                    }
                }
                Done::RootLog(root, Ok(log)) => {
                    if self.others.iter().any(|r| r.root() == root) {
                        self.root_logs.insert(root, log);
                        if let Some(all) = self.combined_log() {
                            done.push(Done::Log(Ok(all)));
                        }
                    }
                }
                Done::RootLog(_, Err(_)) => {}
                Done::Working(root, change) => {
                    self.working.insert(root, change);
                }
                Done::Locks(root, asked, list) => self.locks.answered(&root, asked, list),
                Done::Roots(found) => {
                    self.detected = found.clone();
                    self.apply_roots();
                    done.push(Done::Roots(found));
                }
                d => done.push(d),
            }
        }
        for d in &done {
            match d {
                Done::Status(Ok(files), branches) => {
                    self.status = files.iter().map(|f| (f.path.clone(), f.kind)).collect();
                    self.status_generation += 1;
                    self.branches = branches.clone();
                }
                Done::Ignored(paths) => self.ignored = paths.clone(),
                Done::Op(title, _) => {
                    if let Some(i) = self.running.iter().position(|t| t == title) {
                        self.running.remove(i);
                    }
                }
                _ => {}
            }
        }
        if done.iter().any(|d| matches!(d, Done::Status(Ok(_), _))) {
            self.follow_locks();
        }
        if done
            .iter()
            .any(|d| matches!(d, Done::Op(..) | Done::Pushed(..)))
        {
            self.refresh();
        }
        done
    }

    /// The Project tree's ignored files and folders, by path relative to
    /// `root`: each in the ignored colour, with all it holds (S15).
    pub fn ignored_colors(&self, root: &Path) -> HashMap<String, oxide_ui::theme::Paint> {
        self.ignored
            .iter()
            .filter_map(|p| {
                let rel = p.strip_prefix(root).ok()?;
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                Some((rel, oxide_ui::theme::VCS_IGNORED.into()))
            })
            .collect()
    }

    /// Name colours for the Project tree: by path relative to `root`;
    /// folders holding changes too (S19), and files committed lately
    /// (`recent`, S19) under them.
    pub fn tree_colors(
        &self,
        root: &Path,
        folders: bool,
        recent: &[PathBuf],
    ) -> HashMap<String, oxide_ui::theme::Paint> {
        let rel_of = |p: &Path| -> Option<String> {
            let rel = p.strip_prefix(root).ok()?;
            Some(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        };
        let mut out: HashMap<String, oxide_ui::theme::Paint> = recent
            .iter()
            .filter_map(|p| Some((rel_of(p)?, oxide_ui::theme::VCS_RECENT.into())))
            .collect();
        for (p, k) in &self.status {
            let Some(rel) = rel_of(p) else { continue };
            if folders && *k != StatusKind::Ignored {
                let mut at = rel.as_str();
                while let Some(i) = at.rfind('/') {
                    at = &at[..i];
                    out.entry(at.to_string())
                        .or_insert(oxide_ui::theme::VCS_MODIFIED.into());
                }
            }
            if *k != StatusKind::Deleted {
                out.insert(rel, status_color(*k).into());
            }
        }
        out
    }
}

/// Current line `line`'s `HEAD` line, through the hunks (`None` if it
/// was added or changed since `HEAD`): [`head_lines`]' for one line,
/// without the rest (D-1152).
pub fn head_line(hunks: &[Hunk], line: usize) -> Option<usize> {
    // How many more lines there are now than at `HEAD`, before `line`.
    let mut shift: isize = 0;
    for h in hunks {
        let n = &h.marker.lines;
        if line < n.start {
            break;
        }
        if n.contains(&line) {
            return None;
        }
        let replaced = h.old_text.split_inclusive('\n').count();
        shift += n.len() as isize - replaced as isize;
    }
    usize::try_from(line as isize - shift).ok()
}

/// Each current line's `HEAD` line, through the hunks (`None` for lines
/// added or changed since `HEAD`): for blame on the text as it is now.
pub fn head_lines(hunks: &[Hunk], line_count: usize) -> Vec<Option<usize>> {
    let mut out = Vec::with_capacity(line_count);
    let (mut old, mut new) = (0usize, 0usize);
    for h in hunks {
        let n = &h.marker.lines;
        while new < n.start && new < line_count {
            out.push(Some(old));
            old += 1;
            new += 1;
        }
        // The hunk's old lines: as many as it replaced.
        let replaced = h.old_text.split_inclusive('\n').count();
        for _ in n.clone() {
            if new < line_count {
                out.push(None);
                new += 1;
            }
        }
        old += replaced;
    }
    while new < line_count {
        out.push(Some(old));
        old += 1;
        new += 1;
    }
    out
}

/// What a change marker's popup was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HunkAction {
    Rollback,
    ShowDiff,
    /// Commit this change alone (D-654, IntelliJ's commit from the
    /// gutter), with this message, amending the last commit or not.
    Commit {
        message: String,
        amend: bool,
    },
    /// The staging area (D-655): this change into the index, or out.
    Stage,
    Unstage,
}

/// A change marker's popup (IntelliJ's): Rollback and Show Diff, the
/// lines as they were at `HEAD`, and a field to commit this change.
#[derive(Default)]
pub struct HunkPopup {
    open: Option<OpenHunk>,
    /// Its commit message field (D-654).
    field: Option<WidgetId>,
    /// The selected lines it acts on, when they're only part of the
    /// change (D-656: Rollback, Stage and Unstage Lines).
    lines: Option<std::ops::Range<usize>>,
}

type OpenHunk = (
    WidgetId,
    WidgetId,
    Hunk,
    std::rc::Rc<std::cell::RefCell<Option<HunkAction>>>,
);

/// The popup's commit row (D-654): Enter in its field (or ⌘⏎) commits,
/// once there's a message.
struct CommitRow {
    field: std::rc::Rc<std::cell::Cell<Option<WidgetId>>>,
    amend: std::rc::Rc<std::cell::Cell<Option<WidgetId>>>,
    chosen: std::rc::Rc<std::cell::RefCell<Option<HunkAction>>>,
}

/// The commit row's message and Amend, as a commit asks for them.
fn commit_action(
    cx: &mut oxide_ui::kit::EventCx,
    field: Option<WidgetId>,
    amend: Option<WidgetId>,
) -> Option<HunkAction> {
    use oxide_ui::kit::widgets::{TextField, Toggle};
    let message = cx
        .widget_mut::<TextField>(field?)?
        .text()
        .trim()
        .to_string();
    if message.is_empty() {
        return None;
    }
    let amend = amend
        .and_then(|a| cx.widget_mut::<Toggle>(a).map(|t| t.is_on()))
        .unwrap_or(false);
    Some(HunkAction::Commit { message, amend })
}

impl oxide_ui::kit::Widget for CommitRow {
    fn style(&self) -> oxide_ui::kit::taffy::Style {
        use oxide_ui::kit::taffy::{AlignItems, FlexDirection, LengthPercentage, Style};
        Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                right: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                top: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
                bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn perform(&mut self, cx: &mut oxide_ui::kit::EventCx, action: &oxide_ui::kit::Action) -> bool {
        use oxide_ui::kit::actions::INSERT_NEWLINE;
        if *action != INSERT_NEWLINE {
            return false;
        }
        let (field, amend) = (self.field.get(), self.amend.get());
        let picked = commit_action(cx, field, amend);
        if let Some(a) = picked {
            *self.chosen.borrow_mut() = Some(a);
            cx.set_needs_display();
        }
        true
    }

    fn draw(&mut self, _cx: &mut oxide_ui::kit::DrawCx) {}

    fn validate(&self, action: &oxide_ui::kit::Action) -> bool {
        *action == oxide_ui::kit::actions::INSERT_NEWLINE
    }

    fn accessibility(&mut self, cx: &mut oxide_ui::kit::AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Commit this change");
    }

    oxide_ui::impl_as_any!();
}

/// Lines of `HEAD` text shown at most.
const SHOWN_LINES: usize = 15;

impl HunkPopup {
    /// Show it for `hunk`; with the staging area (D-655), a staged
    /// change offers Unstage and Show Diff, an unstaged one Rollback, Show
    /// Diff and Stage, and neither commits from here (IntelliJ's).
    pub fn show(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: WidgetId,
        hunk: Hunk,
        anchor: oxide_render::Rect,
        staging: bool,
        lines: Option<std::ops::Range<usize>>,
    ) {
        use oxide_ui::kit::taffy::{FlexDirection, LengthPercentage, Style};
        use oxide_ui::kit::widgets::{Button, Label, Panel, Popup};
        use oxide_ui::kit::{OverlayOptions, Placement};
        self.close(tree);
        let popup = tree.show_overlay(
            Popup { padding: 6.0 },
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                ..Default::default()
            },
        );
        let chosen: std::rc::Rc<std::cell::RefCell<Option<HunkAction>>> = Default::default();
        let gap = LengthPercentage::length(6.0);
        let row = tree.add_child(
            popup,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: oxide_ui::kit::taffy::Size {
                    width: gap,
                    height: gap,
                },
                ..Default::default()
            }),
        );
        self.lines = lines.clone();
        // Part of the change selected: its lines only (IntelliJ's
        // "Rollback Lines").
        let part = lines.is_some();
        let (rollback, stage, unstage) = if part {
            ("Rollback Lines", "Stage Lines", "Unstage Lines")
        } else {
            ("Rollback", "Stage", "Unstage")
        };
        let buttons: Vec<(&str, HunkAction)> = match (staging, hunk.marker.staged) {
            (true, true) => vec![
                (unstage, HunkAction::Unstage),
                ("Show Diff", HunkAction::ShowDiff),
            ],
            (true, false) => vec![
                (rollback, HunkAction::Rollback),
                ("Show Diff", HunkAction::ShowDiff),
                (stage, HunkAction::Stage),
            ],
            _ => vec![
                (rollback, HunkAction::Rollback),
                ("Show Diff", HunkAction::ShowDiff),
            ],
        };
        for (title, action) in buttons {
            let c = chosen.clone();
            tree.add_child(
                row,
                Button::new(title).on_click(move |_| *c.borrow_mut() = Some(action.clone())),
            );
        }
        // Commit this change (D-654), not with the staging area (as
        // IntelliJ's).
        self.field = None;
        if !staging {
            // Commit this change (D-654): its message, Amend, and Commit.
            let field_id: std::rc::Rc<std::cell::Cell<Option<WidgetId>>> = Default::default();
            let amend_id: std::rc::Rc<std::cell::Cell<Option<WidgetId>>> = Default::default();
            let commit_row = tree.add_child(
                popup,
                CommitRow {
                    field: field_id.clone(),
                    amend: amend_id.clone(),
                    chosen: chosen.clone(),
                },
            );
            let field = tree.add_child(
                commit_row,
                oxide_ui::kit::widgets::TextField::new("Commit this change").width(260.0),
            );
            field_id.set(Some(field));
            self.field = Some(field);
            let amend = tree.add_child(
                commit_row,
                oxide_ui::kit::widgets::Toggle::new("Amend", false),
            );
            amend_id.set(Some(amend));
            let (c, f, a) = (chosen.clone(), field_id.clone(), amend_id.clone());
            tree.add_child(
                commit_row,
                Button::new("Commit").on_click(move |cx| {
                    if let Some(act) = commit_action(cx, f.get(), a.get()) {
                        *c.borrow_mut() = Some(act);
                    }
                }),
            );
        }
        if !hunk.old_text.is_empty() {
            let pad = LengthPercentage::length(6.0);
            let old = tree.add_child(
                popup,
                Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    padding: oxide_ui::kit::taffy::Rect {
                        left: pad,
                        right: pad,
                        top: pad,
                        bottom: pad,
                    },
                    margin: oxide_ui::kit::taffy::Rect {
                        left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        right: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        top: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
                        bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                })
                .background(oxide_ui::theme::VCS_ERROR_BANNER),
            );
            let lines: Vec<&str> = hunk.old_text.lines().collect();
            for l in lines.iter().take(SHOWN_LINES) {
                let mut label = Label::new(l.replace('\t', "    ")).color(oxide_ui::theme::TEXT);
                label.text_style.family = oxide_ui::theme::MONO_FONT.into();
                tree.add_child(old, label);
            }
            if lines.len() > SHOWN_LINES {
                tree.add_child(
                    old,
                    Label::new(format!("… {} more lines", lines.len() - SHOWN_LINES))
                        .color(oxide_ui::theme::TEXT_MUTED),
                );
            }
        }
        self.open = Some((popup, editor, hunk, chosen));
    }

    /// The action chosen, once (the popup closes), with its editor and
    /// hunk.
    pub fn take(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
    ) -> Option<(WidgetId, Hunk, HunkAction)> {
        let (popup, editor, hunk, chosen) = self.open.as_ref()?;
        let taken = chosen.borrow_mut().take();
        if let Some(a) = taken {
            let out = (*editor, hunk.clone(), a);
            let popup = *popup;
            self.open = None;
            tree.close_overlay(popup);
            return Some(out);
        }
        if !tree.is_overlay(*popup) {
            self.open = None;
        }
        None
    }

    /// The selected lines the action is for (part of the change).
    pub fn lines(&self) -> Option<std::ops::Range<usize>> {
        self.lines.clone()
    }

    /// The commit message field (tests).
    #[cfg(test)]
    pub fn field_for_tests(&self) -> Option<WidgetId> {
        self.open.as_ref().and(self.field)
    }

    pub fn close(&mut self, tree: &mut oxide_ui::kit::WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A version control system that isn't Git: one that has to be told
    /// what changed, and keeps what it was told.
    pub(crate) struct Told {
        root: PathBuf,
        told: std::sync::Mutex<Vec<Changed>>,
        current: std::sync::Mutex<&'static str>,
        committed: std::sync::Mutex<Vec<(Vec<PathBuf>, String)>>,
        /// The files locked; `None` for a system without locks.
        pub(crate) locked: std::sync::Mutex<Option<Vec<oxide_vcs::locks::Lock>>>,
        /// Who's to hear of locks changing.
        pub(crate) watching: std::sync::Mutex<Option<Box<dyn Fn() + Send>>>,
        /// The current change; `None` for a system without one.
        pub(crate) change: std::sync::Mutex<Option<oxide_vcs::Change>>,
        /// Its files; none said: `a.txt`, modified.
        pub(crate) files: std::sync::Mutex<Vec<(&'static str, StatusKind)>>,
        /// What was done with the change.
        pub(crate) steps: std::sync::Mutex<Vec<String>>,
        /// The files change `r2` has in conflict; `None` for a system that
        /// has none.
        pub(crate) kept: std::sync::Mutex<Option<Vec<&'static str>>>,
        /// What was done, newest first; `None` for a system that doesn't
        /// record it.
        pub(crate) recorded: std::sync::Mutex<Option<Vec<oxide_vcs::Logged>>>,
        /// It can be on GitHub, at `origin` and `mine`, which is in use.
        pub(crate) hosted: std::sync::atomic::AtomicBool,
    }

    /// A [`Told`] repository at `root`, at its revision `r1`.
    pub(crate) fn told(root: &Path) -> Arc<Told> {
        Arc::new(Told {
            root: root.to_path_buf(),
            told: Default::default(),
            current: std::sync::Mutex::new("r1"),
            committed: Default::default(),
            locked: Default::default(),
            watching: Default::default(),
            change: Default::default(),
            files: Default::default(),
            steps: Default::default(),
            kept: Default::default(),
            recorded: Default::default(),
            hosted: Default::default(),
        })
    }

    impl Told {
        /// How many times its status was read.
        pub(crate) fn told_so_far(&self) -> usize {
            self.told.lock().unwrap().len()
        }

        pub(crate) fn committed_so_far(&self) -> Vec<(Vec<PathBuf>, String)> {
            self.committed.lock().unwrap().clone()
        }
    }

    impl Repository for Told {
        fn system(&self) -> &'static str {
            "Told"
        }

        fn root(&self) -> &Path {
            &self.root
        }

        fn status(&self, changed: &Changed) -> Result<oxide_vcs::Status, String> {
            self.told.lock().unwrap().push(changed.clone());
            let mut files = self.files.lock().unwrap().clone();
            if files.is_empty() && self.change.lock().unwrap().is_none() {
                files.push(("a.txt", StatusKind::Modified));
            }
            let file = |(name, kind)| FileStatus {
                path: self.root.join(name),
                kind,
            };
            Ok(oxide_vcs::Status {
                current: Some(self.current.lock().unwrap().to_string()),
                files: files.into_iter().map(file).collect(),
            })
        }

        fn content(
            &self,
            path: &Path,
            at: &Revision,
            _limit: u64,
        ) -> Result<oxide_vcs::Content, String> {
            if !path.ends_with("a.txt") {
                return Ok(oxide_vcs::Content::Binary);
            }
            let rev = match at {
                Revision::Current => self.current.lock().unwrap().to_string(),
                Revision::Id(id) => id.clone(),
            };
            Ok(oxide_vcs::Content::Text(format!("{rev}\nsame\n")))
        }

        fn commit(
            &self,
            files: &[PathBuf],
            message: &str,
            _options: &oxide_vcs::CommitOptions,
        ) -> Result<oxide_vcs::Committed, String> {
            let mut committed = self.committed.lock().unwrap();
            committed.push((files.to_vec(), message.to_string()));
            Ok(oxide_vcs::Committed {
                said: "done".into(),
                before: Some(self.current.lock().unwrap().to_string()),
            })
        }

        fn revert(&self, _files: &[FileStatus]) -> Result<(), String> {
            Err("can't".into())
        }

        /// `r1`, then `r2` on it. With a current change, that's `r4`, on
        /// `r3`, and `r1` can't be rewritten.
        fn log(&self, limit: usize) -> Result<Vec<oxide_vcs::Commit>, String> {
            let changes = self.change.lock().unwrap().is_some();
            let commit = |id: &str, parents: &[&str]| oxide_vcs::Commit {
                id: id.into(),
                parents: parents.iter().map(|p| p.to_string()).collect(),
                summary: if changes {
                    format!("About {id}")
                } else {
                    String::new()
                },
                message: if changes {
                    format!("About {id}")
                } else {
                    String::new()
                },
                change: changes.then(|| oxide_vcs::LogChange {
                    id: format!("change-{id}"),
                    current: id == "r4",
                    fixed: id == "r1",
                    ..Default::default()
                }),
                ..Default::default()
            };
            let mut log = vec![commit("r2", &["r1"]), commit("r1", &[])];
            if changes {
                log.splice(0..0, [commit("r4", &["r3"]), commit("r3", &["r2"])]);
            }
            log.truncate(limit);
            Ok(log)
        }

        fn search(
            &self,
            query: &oxide_vcs::LogQuery,
            limit: usize,
        ) -> Result<Vec<oxide_vcs::Commit>, String> {
            if query.regex {
                return Err("no regular expressions".into());
            }
            let mut found = self.log(limit)?;
            found.retain(|c| c.id.starts_with(&query.text));
            Ok(found)
        }

        fn refs(&self) -> Result<Vec<oxide_vcs::Ref>, String> {
            Ok(vec![oxide_vcs::Ref {
                name: "main".into(),
                commit: "r2".into(),
                kind: oxide_vcs::RefKind::Local,
            }])
        }

        fn commit_files(&self, _id: &str) -> Result<Vec<FileStatus>, String> {
            Ok(vec![FileStatus {
                path: self.root.join("a.txt"),
                kind: StatusKind::Added,
            }])
        }

        fn files_between(&self, _old: &str, new: &str) -> Result<Vec<FileStatus>, String> {
            self.commit_files(new)
        }

        fn file_history(&self, path: &Path) -> Result<Vec<(oxide_vcs::Commit, PathBuf)>, String> {
            let log = self.log(usize::MAX)?;
            Ok(log.into_iter().map(|c| (c, path.to_path_buf())).collect())
        }

        fn log_of(
            &self,
            to: &Revision,
            without: Option<&Revision>,
            limit: usize,
        ) -> Result<Vec<oxide_vcs::Commit>, String> {
            let mut log = self.log(usize::MAX)?;
            if let Revision::Id(to) = to {
                let at = log.iter().position(|c| c.id == *to);
                log.drain(..at.unwrap_or(0));
            }
            log.truncate(limit);
            log.retain(|c| without != Some(&Revision::Id(c.id.clone())));
            Ok(log)
        }

        fn resolve(&self, name: &str) -> Result<String, String> {
            Ok(name.to_string())
        }

        fn changed_since(
            &self,
            _at: &Revision,
            _scope: Option<&Path>,
        ) -> Result<Vec<FileStatus>, String> {
            self.commit_files("")
        }

        fn branches(&self) -> Option<&dyn BranchOps> {
            Some(self)
        }

        fn annotations(&self) -> Option<&dyn oxide_vcs::Annotations> {
            Some(self)
        }

        fn merging(&self) -> Option<&dyn Merging> {
            let has = self.kept.lock().unwrap().is_some();
            has.then_some(self as _)
        }

        fn locks(&self) -> Option<&dyn oxide_vcs::locks::Locks> {
            let has = self.locked.lock().unwrap().is_some();
            has.then_some(self as _)
        }

        fn working_change(&self) -> Option<&dyn oxide_vcs::WorkingChange> {
            let has = self.change.lock().unwrap().is_some();
            has.then_some(self as _)
        }

        fn partial(&self) -> Option<&dyn oxide_vcs::PartialCommits> {
            Some(self)
        }

        fn remotes(&self) -> Option<&dyn oxide_vcs::Remotes> {
            let has = self.hosted.load(std::sync::atomic::Ordering::Relaxed);
            has.then_some(self as _)
        }

        fn patches(&self) -> Option<&dyn oxide_vcs::Patches> {
            let has = self.hosted.load(std::sync::atomic::Ordering::Relaxed);
            has.then_some(self as _)
        }

        fn hosting(&self) -> Option<&dyn oxide_vcs::Hosting> {
            let has = self.hosted.load(std::sync::atomic::Ordering::Relaxed);
            has.then_some(self as _)
        }

        fn operations(&self) -> Option<&dyn oxide_vcs::Operations> {
            let has = self.recorded.lock().unwrap().is_some();
            has.then_some(self as _)
        }

        fn rewriting(&self) -> Option<&dyn oxide_vcs::Rewriting> {
            let has = self.change.lock().unwrap().is_some();
            has.then_some(self as _)
        }
    }

    impl Told {
        fn step(&self, step: String) -> Result<String, String> {
            self.record(&step, false);
            self.steps.lock().unwrap().push(step);
            Ok(String::new())
        }

        /// An operation made: `o1`, `o2` and so on.
        pub(crate) fn record(&self, what: &str, undo: bool) {
            if let Some(all) = &mut *self.recorded.lock().unwrap() {
                let made = oxide_vcs::Logged {
                    id: format!("o{}", all.len() + 1),
                    what: what.into(),
                    command: format!("told {what}"),
                    undo,
                    first: all.is_empty(),
                    ..Default::default()
                };
                all.insert(0, made);
            }
        }
    }

    /// Only told, and one commit proposed.
    impl oxide_vcs::Hosting for Told {
        fn remote_in_use(&self) -> Option<String> {
            Some("mine".into())
        }

        fn newest_pushed(&self) -> Option<String> {
            Some("r1".into())
        }

        fn branches_at(&self, _remote: &str) -> Vec<String> {
            vec!["main".into()]
        }

        fn proposed(
            &self,
            _remote: &str,
            _base: &str,
            _branch: &str,
        ) -> Result<Vec<oxide_vcs::Commit>, String> {
            self.log(1)
        }

        fn ensure_pushed(&self, remote: &str, branch: &str) -> Result<(), String> {
            self.step(format!("push {branch} to {remote}")).map(drop)
        }

        fn compared(
            &self,
            _remote: &str,
            _pr: &oxide_vcs::PullRequest,
            file: &str,
        ) -> Result<(String, String), String> {
            Ok((String::new(), file.into()))
        }

        fn check_out(
            &self,
            remote: &str,
            pr: &oxide_vcs::PullRequest,
            beside: bool,
        ) -> Result<(String, Option<PathBuf>), String> {
            self.step(format!("check out {} of {remote} {beside}", pr.number))?;
            Ok((pr.branch.clone(), None))
        }

        fn deleted_there(&self, remote: &str, branch: &str, current: bool) {
            let _ = self.step(format!("{branch} gone at {remote}: {current}"));
        }

        fn sync_fork(&self, url: &str, branch: &str) -> Result<String, String> {
            self.step(format!("sync {branch} of {url}"))
        }

        fn uncommitted(&self) -> Option<Vec<String>> {
            None
        }

        fn first_commit(&self, files: &[String], message: &str) -> Result<(), String> {
            self.step(format!("commit {files:?} {message}")).map(drop)
        }

        fn share(&self, name: &str, url: &str) -> Result<(), String> {
            self.step(format!("share {name} {url}")).map(drop)
        }
    }

    /// They say what they're of.
    impl oxide_vcs::Patches for Told {
        fn of_commits(&self, ids: &[String]) -> Result<String, String> {
            Ok(format!("diff --git of {}", ids.join(" ")))
        }

        fn of_changes(&self, files: &[PathBuf]) -> Result<String, String> {
            Ok(format!("diff --git of {} files", files.len()))
        }

        fn apply(&self, patch: &str) -> Result<String, String> {
            self.step(format!("apply {patch}"))
        }
    }

    /// One, `mine`; what's asked is only told.
    impl oxide_vcs::Remotes for Told {
        fn list(&self) -> Result<Vec<oxide_vcs::RemoteAddress>, String> {
            Ok(vec![oxide_vcs::RemoteAddress {
                name: "mine".into(),
                url: "https://told.example/mine".into(),
                push_url: None,
            }])
        }

        fn add(&self, name: &str, url: &str) -> Result<(), String> {
            self.step(format!("add remote {name} {url}")).map(drop)
        }

        fn edit(
            &self,
            old: &oxide_vcs::RemoteAddress,
            name: &str,
            url: &str,
        ) -> Result<(), String> {
            let old = &old.name;
            self.step(format!("edit remote {old} {name} {url}"))
                .map(drop)
        }

        fn remove(&self, name: &str) -> Result<(), String> {
            self.step(format!("remove remote {name}")).map(drop)
        }
    }

    impl oxide_vcs::Operations for Told {
        fn list(&self, limit: usize) -> Result<Vec<oxide_vcs::Logged>, String> {
            let mut all = self.recorded.lock().unwrap().clone().unwrap();
            all.truncate(limit);
            Ok(all)
        }

        fn last(&self) -> Result<Option<oxide_vcs::Logged>, String> {
            Ok(oxide_vcs::Operations::list(self, 1)?
                .pop()
                .filter(|o| !o.first))
        }

        fn undo(&self, id: &str, later: bool) -> Result<(), String> {
            self.steps
                .lock()
                .unwrap()
                .push(format!("undo {id} {later}"));
            self.record(&format!("Undo: {id}"), true);
            Ok(())
        }
    }

    /// Only told.
    /// None on disk, and `r2`'s: `words.txt`, which merges word by word,
    /// `bin`, and any other, which doesn't.
    impl Merging for Told {
        fn stopped(&self) -> Option<oxide_vcs::Operation> {
            None
        }

        fn stops(&self) -> bool {
            false
        }

        fn kept(&self, id: &str) -> Option<Box<dyn Merging + '_>> {
            Some(Box::new(ToldKept(self, id.to_string())))
        }

        fn heading(&self) -> String {
            String::new()
        }

        fn says_conflicts(&self, _said: &str) -> bool {
            false
        }

        fn conflicted(&self) -> Result<Vec<oxide_vcs::merge::Conflicted>, String> {
            Ok(Vec::new())
        }

        fn conflict(&self, _path: &Path) -> Result<oxide_vcs::merge::Conflict, String> {
            Err("not in conflict".into())
        }

        fn settle(&self, _path: &Path, _how: oxide_vcs::merge::Resolution) -> Result<(), String> {
            Err("not in conflict".into())
        }

        fn mark_resolved(&self, _path: &Path) -> Result<(), String> {
            Err("not in conflict".into())
        }

        fn resume(&self, _operation: oxide_vcs::Operation) -> Result<String, String> {
            Err("nothing stopped".into())
        }

        fn abort(&self, _operation: oxide_vcs::Operation) -> Result<String, String> {
            Err("nothing stopped".into())
        }
    }

    struct ToldKept<'a>(&'a Told, String);

    impl ToldKept<'_> {
        fn settled(&self, path: &Path, how: &str) -> Result<(), String> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let mut kept = self.0.kept.lock().unwrap();
            let files = kept.as_mut().unwrap();
            let at = files.iter().position(|f| **f == name);
            files.remove(at.ok_or("not in conflict")?);
            self.0.step(format!("settle {name} of {}: {how}", self.1))?;
            Ok(())
        }
    }

    impl Merging for ToldKept<'_> {
        fn stopped(&self) -> Option<oxide_vcs::Operation> {
            None
        }

        fn stops(&self) -> bool {
            false
        }

        fn heading(&self) -> String {
            format!("Conflicts in {}", self.1)
        }

        fn says_conflicts(&self, _said: &str) -> bool {
            false
        }

        fn conflicted(&self) -> Result<Vec<oxide_vcs::merge::Conflicted>, String> {
            let files = self.0.kept.lock().unwrap().clone().unwrap();
            let files = files.into_iter().filter(|_| self.1 == "r2");
            let each = files.map(|name| oxide_vcs::merge::Conflicted {
                path: self.0.root.join(name),
                ours: StatusKind::Modified,
                theirs: StatusKind::Modified,
                names: self.names(Path::new(name)),
            });
            Ok(each.collect())
        }

        fn names(&self, _path: &Path) -> Option<[String; 2]> {
            Some(["\u{201c}One\u{201d}", "\u{201c}Two\u{201d}"].map(str::to_string))
        }

        fn conflict(&self, path: &Path) -> Result<oxide_vcs::merge::Conflict, String> {
            use oxide_vcs::merge::{Conflict, Sides};
            if path.ends_with("bin") {
                return Ok(Conflict::Binary);
            }
            let [base, ours, theirs] = match path.ends_with("words.txt") {
                true => ["f(a, b)\n", "g(a, b)\n", "f(a, B)\n"],
                false => ["b\n", "one\n", "two\n"],
            }
            .map(str::to_string);
            Ok(Conflict::Text(Sides { base, ours, theirs }))
        }

        fn settle(&self, path: &Path, how: oxide_vcs::merge::Resolution) -> Result<(), String> {
            self.settled(path, &format!("{how:?}"))
        }

        fn settle_with(&self, path: &Path, text: &str) -> Result<(), String> {
            self.settled(path, &format!("{text:?}"))
        }

        fn mark_resolved(&self, _path: &Path) -> Result<(), String> {
            Err("not on disk".into())
        }

        fn resume(&self, _operation: oxide_vcs::Operation) -> Result<String, String> {
            Err("nothing stopped".into())
        }

        fn abort(&self, _operation: oxide_vcs::Operation) -> Result<String, String> {
            Err("nothing stopped".into())
        }
    }

    impl oxide_vcs::Rewriting for Told {
        fn reword(&self, id: &str, description: &str) -> Result<String, String> {
            self.step(format!("reword {id} {description:?}"))
        }

        fn edit(&self, id: &str) -> Result<String, String> {
            self.step(format!("edit {id}"))
        }

        fn start_on(&self, ids: &[String]) -> Result<String, String> {
            self.step(format!("new on {}", ids.join(" ")))
        }

        fn squash_into(
            &self,
            ids: &[String],
            into: &str,
            description: &str,
        ) -> Result<String, String> {
            let ids = ids.join(" ");
            self.step(format!("squash {ids} into {into} {description:?}"))
        }

        fn rebase(
            &self,
            ids: &[String],
            moved: oxide_vcs::Moved,
            to: &oxide_vcs::Place,
        ) -> Result<String, String> {
            self.step(format!("rebase {} {moved:?} {to:?}", ids.join(" ")))
        }

        fn duplicate(&self, ids: &[String], to: &oxide_vcs::Place) -> Result<String, String> {
            self.step(format!("duplicate {} {to:?}", ids.join(" ")))
        }

        fn reverse(&self, ids: &[String]) -> Result<String, String> {
            self.step(format!("reverse {}", ids.join(" ")))
        }

        fn drop(&self, ids: &[String]) -> Result<String, String> {
            self.step(format!("drop {}", ids.join(" ")))
        }

        fn drop_files(&self, id: &str, files: &[PathBuf]) -> Result<String, String> {
            self.step(format!("drop {} files of {id}", files.len()))
        }

        fn extract_files(
            &self,
            id: &str,
            files: &[PathBuf],
            description: &str,
        ) -> Result<String, String> {
            let n = files.len();
            self.step(format!("extract {n} files of {id} {description:?}"))
        }

        fn move_files(&self, id: &str, files: &[PathBuf], into: &str) -> Result<String, String> {
            self.step(format!("move {} files of {id} into {into}", files.len()))
        }
    }

    impl oxide_vcs::PartialCommits for Told {
        fn commit_parts(
            &self,
            whole: &[PathBuf],
            parts: &[(PathBuf, Vec<u8>)],
            message: &str,
            options: &oxide_vcs::CommitOptions,
        ) -> Result<oxide_vcs::Committed, String> {
            let text = |(_, t): &(PathBuf, Vec<u8>)| String::from_utf8_lossy(t).into_owned();
            let texts: Vec<String> = parts.iter().map(text).collect();
            self.steps.lock().unwrap().push(format!("parts {texts:?}"));
            self.commit(whole, message, options)
        }
    }

    /// Each new change is `c2`, `c3`…, on the one before.
    impl oxide_vcs::WorkingChange for Told {
        fn current(&self) -> Result<oxide_vcs::Change, String> {
            let change = self.change.lock().unwrap().clone().unwrap();
            match change.id.is_empty() {
                true => Err("no change".into()),
                false => Ok(change),
            }
        }

        fn describe(&self, description: &str) -> Result<(), String> {
            if description == "refused" {
                return Err("refused".into());
            }
            self.steps
                .lock()
                .unwrap()
                .push(format!("describe {description:?}"));
            self.change.lock().unwrap().as_mut().unwrap().description = description.into();
            Ok(())
        }

        fn start_new(&self, description: &str) -> Result<(), String> {
            self.describe(description)?;
            let mut steps = self.steps.lock().unwrap();
            steps.push("new".into());
            let mut change = self.change.lock().unwrap();
            let before = change.take().unwrap();
            *change = Some(oxide_vcs::Change {
                id: format!("{}+", before.id),
                description: String::new(),
                parents: vec![oxide_vcs::Parent {
                    id: before.id,
                    description: before.description,
                    fixed: false,
                }],
            });
            self.files.lock().unwrap().clear();
            Ok(())
        }

        fn squash(&self, part: Option<&oxide_vcs::Part>, description: &str) -> Result<(), String> {
            let what = part.map(|p| {
                let names = p.whole.iter().map(|f| f.file_name().unwrap());
                let names: Vec<_> = names.map(|n| n.to_string_lossy()).collect();
                format!("{} and {} partly", names.join(" "), p.texts.len())
            });
            let mut steps = self.steps.lock().unwrap();
            steps.push(format!("squash {what:?} {description:?}"));
            let mut change = self.change.lock().unwrap();
            let change = change.as_mut().unwrap();
            change.parents[0].description = description.into();
            if part.is_none() {
                change.description.clear();
                self.files.lock().unwrap().clear();
            }
            Ok(())
        }
    }

    impl oxide_vcs::locks::Locks for Told {
        fn list(&self) -> Result<Vec<oxide_vcs::locks::Lock>, String> {
            Ok(self.locked.lock().unwrap().clone().unwrap())
        }

        fn lock(&self, files: &[PathBuf]) -> Result<(), String> {
            let mut locked = self.locked.lock().unwrap();
            let new = files.iter().map(|f| oxide_vcs::locks::Lock {
                path: f.clone(),
                owner: oxide_vcs::locks::Owner::Me,
                since: None,
            });
            locked.as_mut().unwrap().extend(new);
            Ok(())
        }

        fn unlock(&self, files: &[PathBuf]) -> Result<(), String> {
            let mut locked = self.locked.lock().unwrap();
            locked
                .as_mut()
                .unwrap()
                .retain(|l| !files.contains(&l.path));
            Ok(())
        }

        fn watch(&self, changed: Box<dyn Fn() + Send>) -> Box<dyn Send> {
            *self.watching.lock().unwrap() = Some(changed);
            Box::new(())
        }
    }

    /// What a system that says nothing more gets: a commit as text, the
    /// files changed lately and commits' times, from its history.
    #[test]
    fn the_remote_in_use_is_looked_at_first() {
        let all = ["fork", "origin", "mine"].map(|n| (n.to_string(), format!("url of {n}")));
        let order = |used| {
            let all = in_order(all.to_vec(), used).into_iter();
            all.map(|(name, _)| name).collect::<Vec<_>>()
        };
        assert_eq!(order(None), ["origin", "fork", "mine"]);
        assert_eq!(order(Some("mine")), ["mine", "origin", "fork"]);
    }

    #[test]
    fn answers_a_system_neednt_give() {
        let told = Told {
            kept: Default::default(),
            recorded: Default::default(),
            hosted: Default::default(),
            root: "/p".into(),
            told: Default::default(),
            current: std::sync::Mutex::new("r2"),
            committed: Default::default(),
            locked: Default::default(),
            watching: Default::default(),
            change: Default::default(),
            files: Default::default(),
            steps: Default::default(),
        };
        let text = told.commit_text("r2").unwrap();
        assert!(text.starts_with("commit r2\nAuthor: "), "{text}");
        assert!(text.contains("Date:   1 Jan 1970 00:00:00"), "{text}");
        assert!(text.contains("\n-r1\n+r2\n same\n"), "{text}");
        assert_eq!(told.changed_lately(60), Ok(Vec::new()));
        let all = told.changed_lately(i64::MAX / 2).unwrap();
        assert_eq!(all, [PathBuf::from("/p/a.txt")]);
        let times = [("r2".to_string(), 0), ("r1".to_string(), 0)];
        assert_eq!(told.commit_times(5).unwrap(), times);
        assert_eq!(told.user_email(), None);
    }

    /// One branch, `main`; none can be made.
    impl BranchOps for Told {
        fn list(&self) -> Result<Branches, String> {
            Ok(Branches {
                current: Some("main".into()),
                local: vec!["main".into()],
                ..Default::default()
            })
        }

        fn checkout(
            &self,
            target: Target,
            changes: LocalChanges,
        ) -> Result<oxide_vcs::Checkout, String> {
            Ok(match (target, changes) {
                (Target::Local("main"), LocalChanges::Refuse) => {
                    oxide_vcs::Checkout::WouldOverwrite(vec!["a.txt".into()])
                }
                (Target::Local("main"), _) => oxide_vcs::Checkout::Done,
                _ => return Err("no such branch".into()),
            })
        }

        fn checkout_dropping_local(&self, _: &str) -> Result<oxide_vcs::Checkout, String> {
            Err("can't".into())
        }

        fn create(&self, _: &oxide_vcs::NewBranch) -> Result<String, String> {
            Err("can't".into())
        }

        fn rename(&self, _: &str, _: &str, _: bool) -> Result<(), String> {
            Err("can't".into())
        }

        fn delete(&self, _: &str) -> Result<oxide_vcs::DeletedBranch, String> {
            Err("can't".into())
        }

        fn restore(&self, _: &oxide_vcs::DeletedBranch) -> Result<(), String> {
            Err("can't".into())
        }
    }

    impl oxide_vcs::Annotations for Told {
        /// `r2` changed the first line of two.
        fn annotate(
            &self,
            _path: &Path,
            _at: &Revision,
            _options: &oxide_vcs::BlameOptions,
        ) -> Result<oxide_vcs::Blame, String> {
            let line = |commit, orig_line| oxide_vcs::BlameLine { commit, orig_line };
            Ok(oxide_vcs::Blame {
                lines: vec![line(0, 0), line(1, 1)],
                commits: self.log(2)?,
                previous: vec![None, None],
                committed: vec![0, 0],
            })
        }
    }

    /// Status, markers and texts work for a system that isn't Git (ADR
    /// 0027), it's told what changed in its own root, and markers follow
    /// when its revision moves.
    #[test]
    fn a_system_that_isnt_git() {
        let root = PathBuf::from("/told");
        let told = told(&root);
        // A folder of its own: none that a repository holds.
        let empty = std::env::temp_dir().join(format!("oxide-told-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        let mut git = Git::new(&empty);
        assert!(git.vcs.is_none());
        git.vcs = Some(told.clone());
        git.start_for_tests();
        fn wait(git: &mut Git, what: &str, is: impl Fn(&Done) -> bool) -> Vec<Done> {
            let start = std::time::Instant::now();
            let mut all = Vec::new();
            while !all.iter().any(&is) {
                assert!(start.elapsed().as_secs() < 10, "waiting for {what}");
                all.extend(git.poll(None));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            all
        }
        let is_status = |d: &Done| matches!(d, Done::Status(Ok(_), _));
        let all = wait(&mut git, "the first status", is_status);
        assert!(!all.iter().any(|d| matches!(d, Done::HeadMoved)));
        let a = root.join("a.txt");
        assert_eq!(git.status.get(&a), Some(&StatusKind::Modified));
        assert_eq!(git.roots(), std::slice::from_ref(&root));

        // Markers against its current revision.
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let editor = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let text = ropey::Rope::from_str("mine\nsame\n");
        let markers = |git: &mut Git, version: u64| {
            git.diff(editor, &a, version, &text);
            wait(git, "markers", |d| matches!(d, Done::Diff { .. }))
                .into_iter()
                .find_map(|d| match d {
                    Done::Diff { hunks, .. } => Some(hunks),
                    _ => None,
                })
                .unwrap()
        };
        let h = markers(&mut git, 1);
        assert_eq!((h.len(), h[0].old_text.as_str()), (1, "r1\n"));

        // Its revision moves: said, and its text read again. Only its own
        // files are told.
        *told.current.lock().unwrap() = "r2";
        told.told.lock().unwrap().clear();
        git.refresh_changed(Changed::Paths(vec![a.clone(), "/elsewhere/b".into()]));
        let all = wait(&mut git, "the next status", is_status);
        assert!(all.iter().any(|d| matches!(d, Done::HeadMoved)));
        assert_eq!(
            *told.told.lock().unwrap(),
            [Changed::Paths(vec![a.clone()])]
        );
        let h = markers(&mut git, 2);
        assert_eq!(h[0].old_text, "r2\n");

        // Two revisions, and a file that isn't text.
        git.pair(&a, Some("r1".into()), "r2");
        let all = wait(&mut git, "a pair", |d| matches!(d, Done::Pair { .. }));
        assert!(all.iter().any(|d| matches!(d,
            Done::Pair { old, new, .. } if old == "r1\nsame\n" && new == "r2\nsame\n")));
        git.text(&root.join("b.bin"), None);
        let all = wait(&mut git, "a text", |d| matches!(d, Done::Text { .. }));
        assert!(
            all.iter()
                .any(|d| matches!(d, Done::Text { text: None, .. }))
        );

        // Its history: the log, a search and why one can't be made, a
        // commit's files, and who changed each line.
        git.log();
        let all = wait(&mut git, "the log", |d| matches!(d, Done::Log(_)));
        assert!(all.iter().any(|d| matches!(d,
            Done::Log(Ok((commits, refs))) if commits.len() == 2 && refs[0].name == "main")));
        let mut search = |text: &str, regex| {
            git.log_query(oxide_vcs::LogQuery {
                text: text.into(),
                regex,
                ..Default::default()
            });
            let all = wait(&mut git, "a search", |d| matches!(d, Done::LogQuery(..)));
            let found = all.into_iter().find_map(|d| match d {
                Done::LogQuery(_, found) => Some(found),
                _ => None,
            });
            found.unwrap()
        };
        assert_eq!(search("r1", false).unwrap()[0].id, "r1");
        assert!(search("r1", true).is_err());
        git.commit_files("r2");
        let all = wait(&mut git, "files", |d| matches!(d, Done::CommitFiles(..)));
        assert!(all.iter().any(|d| matches!(d,
            Done::CommitFiles(id, files) if id == "r2" && files[0].path == a)));
        assert!(git.blame(&a));
        let all = wait(&mut git, "blame", |d| matches!(d, Done::Blame { .. }));
        assert!(all.iter().any(|d| matches!(d,
            Done::Blame { result: Ok(b), .. }
                if b.commit(0).unwrap().id == "r2" && b.commit(1).unwrap().id == "r1")));

        // What only Git does never runs in its folder.
        assert!(git.git_root().is_none());
        git.spawn(|_| panic!("run for Git"));
        git.spawn_at(&a, |_| panic!("run for Git"));
        git.run("Stash", |_| panic!("run for Git"));
        let all = wait(&mut git, "a refusal", |d| matches!(d, Done::Op(..)));
        let said = all.into_iter().find_map(|d| match d {
            Done::Op(_, result) => Some(result),
            _ => None,
        });
        assert_eq!(said, Some(Err(ONLY_GIT.to_string())));

        // It commits; what it can't do is said, not done some other way.
        let result = |git: &mut Git| {
            let all = wait(git, "an operation", |d| matches!(d, Done::Op(..)));
            all.into_iter()
                .find_map(|d| match d {
                    Done::Op(_, result) => Some(result),
                    _ => None,
                })
                .unwrap()
        };
        let file = a.clone();
        git.run_repo(&a, "Commit", move |repo| {
            let made = repo.commit(&[file], "Told", &Default::default())?;
            Ok(made.said)
        });
        assert_eq!(result(&mut git), Ok("done".to_string()));
        assert_eq!(
            *told.committed.lock().unwrap(),
            [(vec![a.clone()], "Told".to_string())]
        );
        git.run_index(&a, "Stage", |_, index| index.stage_all(false));
        assert_eq!(result(&mut git), Err(NO_INDEX.to_string()));

        // Its branches: shown, and switched between.
        assert_eq!(git.branches.current.as_deref(), Some("main"));
        let checkout = |git: &mut Git, changes| {
            git.run_branches(&a, "Checkout", move |b| {
                let done = b.checkout(Target::Local("main"), changes)?.done();
                done.map(|()| String::new())
            });
            result(git)
        };
        let refused = checkout(&mut git, LocalChanges::Refuse).unwrap_err();
        assert!(refused.ends_with("a.txt"), "{refused}");
        assert!(checkout(&mut git, LocalChanges::Carry).is_ok());

        // It has no merges, and no server: said.
        assert_eq!(git.stopped(), None);
        git.run_merging(&a, "Resolve", |m| m.resume(oxide_vcs::Operation::Merge));
        assert_eq!(result(&mut git), Err(NO_MERGING.to_string()));
        git.run_remote(&a, "Fetch", |remote| remote.fetch());
        assert_eq!(result(&mut git), Err(NO_REMOTE.to_string()));
        let _ = std::fs::remove_dir(&empty);
    }

    /// Whitespace-only changes (S19): marked so; a real change isn't.
    #[test]
    fn whitespace_only_changes_are_marked() {
        let h = hunks("a\nb c\nd\n", "a\nb  c \nD\n");
        let ws: Vec<bool> = h.iter().map(|h| h.marker.whitespace).collect();
        assert_eq!(ws, [false], "one block with a real change in it");
        let h = hunks("a\nb c\nd\n", "a\n\tb c\nd\n");
        assert!(h[0].marker.whitespace);
    }

    #[test]
    fn current_lines_map_to_head_lines() {
        // HEAD a b c d; now a B c x d (b changed, x added).
        let h = hunks("a\nb\nc\nd\n", "a\nB\nc\nx\nd\n");
        assert_eq!(
            head_lines(&h, 6),
            [Some(0), None, Some(2), None, Some(3), Some(4)]
        );
        // One line at a time, the same.
        for (i, want) in head_lines(&h, 6).into_iter().enumerate() {
            assert_eq!(head_line(&h, i), want, "line {i}");
        }
        // A deletion shifts what follows.
        let h = hunks("a\nb\nc\n", "a\nc\n");
        for (i, want) in head_lines(&h, 3).into_iter().enumerate() {
            assert_eq!(head_line(&h, i), want, "line {i}, after a deletion");
        }
        assert_eq!(head_lines(&h, 3), [Some(0), Some(2), Some(3)]);
    }

    /// With the staging area (D-655): what's staged is marked so (drawn
    /// hollow), at its lines now; what isn't, against the index.
    #[test]
    fn staged_and_unstaged_markers() {
        // HEAD a b c; index A b c (a staged); now A b c d (d unstaged).
        let h = stage_hunks("a\nb\nc\n", "A\nb\nc\n", "A\nb\nc\nd\n");
        let summary: Vec<(std::ops::Range<usize>, bool, Option<std::ops::Range<usize>>)> = h
            .iter()
            .map(|h| {
                (
                    h.marker.lines.clone(),
                    h.marker.staged,
                    h.index_lines.clone(),
                )
            })
            .collect();
        assert_eq!(summary, [(0..1, true, Some(0..1)), (3..4, false, None)]);
        assert_eq!(h[0].old_text, "a\n");
        // A staged line changed again: only the unstaged change shows.
        let h = stage_hunks("a\nb\n", "A\nb\n", "AA\nb\n");
        assert_eq!(h.len(), 1);
        assert!(!h[0].marker.staged);
        assert_eq!(h[0].old_text, "A\n");
    }

    #[test]
    fn hunks_carry_the_text_they_replaced() {
        let h = hunks("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].marker.lines, 1..2);
        assert_eq!(h[0].marker.kind, ChangeKind::Modified);
        assert_eq!(h[0].old_text, "b\n");
        assert_eq!(h[1].marker.kind, ChangeKind::Added);
        assert_eq!(h[1].old_text, "");
        let gone = hunks("a\nb\n", "a\n");
        assert_eq!(gone[0].marker.kind, ChangeKind::Deleted);
        assert_eq!(gone[0].old_text, "b\n");
    }
}
