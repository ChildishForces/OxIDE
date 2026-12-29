//! Version control's tools for agents: whatever the Commit window, the
//! log, the branch widget and the version control menu do, in whichever
//! system the project's repository is (ADR 0027). They go through
//! `oxide-vcs`'s interface; what only Git does is offered only there, and
//! `get_repositories` says which of the tools each repository has.
//!
//! Those that read answer at once. Those that change something are worked
//! out first, off the UI thread (an [`Act`], in a [`GitPlan`]), and asked
//! about unless brave mode is on (D-700, D-1146); what's then done is what
//! was shown. All wait for the project's trust in Safe Mode, as they run
//! the system's program, and with it the repository's hooks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_git::rewrite::ResetMode;
use oxide_ui::kit::WidgetTree;
use oxide_vcs::locks::Owner;
use oxide_vcs::merge::{Conflict, Resolution};
use oxide_vcs::{
    BlameOptions, BranchOps, Changed, Commit, CommitOptions, Content, FileStatus, LocalChanges,
    LogQuery, Moved, NewBranch, Operation, Part, Place as To, Repository, Revision, Rewriting,
    StatusKind, Target, UpdateMethod, UpdateOptions, When,
};
use serde_json::{Value, json};

use crate::Workbench;
use crate::agent_tools::{ToolCall, text};
use crate::change_view;
use crate::git;
use crate::ide_tools_git::GitPlan;

/// The most text one answer has, in bytes.
const MAX_ANSWER: usize = 200_000;
/// The largest file compared or shown.
const MAX_FILE: u64 = 4 << 20;

const NO_OPERATIONS: &str = "It doesn't record its operations.";

/// The tools that only read (and `vcs_fetch`, which changes no file and no
/// branch of the user's): not asked about.
const READS: &[&str] = &[
    "vcs_log",
    "vcs_show_commit",
    "vcs_diff",
    "vcs_file_at_revision",
    "vcs_annotate",
    "vcs_branches",
    "vcs_conflicts",
    "vcs_locks",
    "vcs_operations",
    "vcs_stashes",
    "vcs_worktrees",
    "vcs_fetch",
];

/// Whether a call of `name` may have changed what the IDE shows.
pub(crate) fn changes(name: &str) -> bool {
    name == "vcs_fetch" || (name.starts_with("vcs_") && !READS.contains(&name))
}

/// The tools' descriptions, for `tools/list`.
pub fn tools() -> Vec<Value> {
    let tool = |name: &str, what: &str, props: Value, required: &[&str]| {
        let mut props = props;
        props["repository"] = json!({ "type": "string", "description": "The repository's folder, when the project has several (default: the files' own, else the project's)." });
        let mut t = json!({
            "name": name,
            "description": what,
            "inputSchema": { "type": "object", "properties": props, "required": required },
        });
        if READS.contains(&name) && name != "vcs_fetch" {
            t["annotations"] = json!({ "readOnlyHint": true });
        }
        t
    };
    let s = |what: &str| json!({ "type": "string", "description": what });
    let b = |what: &str| json!({ "type": "boolean", "description": what });
    let n = |what: &str| json!({ "type": "integer", "description": what });
    let list =
        |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
    let one_of =
        |of: &[&str], what: &str| json!({ "type": "string", "enum": of, "description": what });
    let files = || list("The files: absolute, or relative to the project.");
    let commits =
        || list("The commits: ids (or the start of one), or other names the system has for them.");
    vec![
        // Reading.
        tool(
            "vcs_log",
            "The commits of the current branch, newest first, or those that match: a file's or folder's history (followed through renames), a branch's, those one branch has that another hasn't, by message, author or date.",
            json!({
                "path": s("Only commits that changed this file or folder."),
                "branch": s("The branch or revision to list (default: the current one)."),
                "without": s("Leave out the commits this branch or revision has."),
                "allBranches": b("Every branch's commits (default false)."),
                "text": s("In the message, in any case."),
                "author": s("The author's name."),
                "since": s("From this date: 2026-11-30, or 2026-11-30 14:00:00."),
                "until": s("Up to this date, as `since`."),
                "limit": n("At most this many (default 30, at most 500)."),
            }),
            &[],
        ),
        tool(
            "vcs_show_commit",
            "One commit: who made it and when, its message, and what it changed as a patch.",
            json!({
                "commit": s("Its id, or another name for it (default: the current revision)."),
                "filesOnly": b("The files it changed, without the patch (default false)."),
            }),
            &[],
        ),
        tool(
            "vcs_diff",
            "The differences as a patch: the project's files on disk against the current revision, against another one, or two revisions against each other. Files not under version control aren't in it (see git_status).",
            json!({
                "path": s("Only this file or folder."),
                "from": s("The older revision: a branch, tag or commit (default: the current revision)."),
                "to": s("The newer revision (default: the files on disk)."),
                "filesOnly": b("The files that differ, without the patch (default false)."),
            }),
            &[],
        ),
        tool(
            "vcs_file_at_revision",
            "A file's text at a revision.",
            json!({
                "file": s("The file: absolute, or relative to the project."),
                "revision": s("A branch, tag or commit (default: the current revision)."),
            }),
            &["file"],
        ),
        tool(
            "vcs_annotate",
            "Who last changed each line of a file, in which commit and when (blame), beside the line.",
            json!({
                "file": s("The file: absolute, or relative to the project."),
                "revision": s("The file as it is in this branch, tag or commit (default: the current revision)."),
                "startLine": n("The first line (1-based; default 1)."),
                "endLine": n("The last line (default: the file's last)."),
            }),
            &["file"],
        ),
        tool(
            "vcs_branches",
            "The branches, here and on the server: the current one, what each tracks and how many commits it's ahead and behind (as last fetched), the tags, and an operation (a merge, a rebase) stopped part way.",
            json!({}),
            &[],
        ),
        tool(
            "vcs_conflicts",
            "The files in conflict in a stopped merge (or rebase, cherry-pick, revert) and what each side did; with `file`, that file's versions: the common ancestor's, ours and theirs. A system that keeps conflicts in changes (vcs_log says which have any) has none stopped: with `change`, that change's.",
            json!({
                "file": s("One file in conflict, for its versions."),
                "change": s("A change with conflicts, in a system that keeps them in changes (default: the files on disk)."),
            }),
            &[],
        ),
        tool(
            "vcs_locks",
            "The files locked on the current branch, by whom and since when, in a system that has locks.",
            json!({}),
            &[],
        ),
        tool(
            "vcs_operations",
            "What was done to the repository, newest first, by anyone and any tool, in a system that records its operations: each one's id for vcs_undo, what it did, the command and when. Edits to files aren't listed.",
            json!({ "limit": { "type": "integer", "description": "How many (default 30)." } }),
            &[],
        ),
        tool(
            "vcs_stashes",
            "The changes put aside: Git's stashes and OxIDE's shelves, newest first, with their names for vcs_stash.",
            json!({}),
            &[],
        ),
        tool(
            "vcs_worktrees",
            "The repository's worktrees: each one's folder, branch and commit.",
            json!({}),
            &[],
        ),
        tool(
            "vcs_fetch",
            "Ask the server for new commits and branches. No file and no local branch changes.",
            json!({ "unshallow": b("Fetch the history a shallow Git clone left out (default false).") }),
            &[],
        ),
        // Changing. The user's asked first.
        tool(
            "vcs_commit",
            "Commit files as they are on disk (new and deleted ones too) and nothing else, or what's staged. The repository's hooks run. The user is asked first.",
            json!({
                "message": s("The commit message."),
                "files": files(),
                "staged": b("Commit what's staged instead of `files` (default false)."),
                "amend": b("Replace the last commit instead of adding one; without files, only its message changes (default false)."),
                "signoff": b("Add a Signed-off-by line (default false)."),
                "author": s("Another author: `Name <email>`."),
            }),
            &["message"],
        ),
        tool(
            "vcs_change",
            "In a system whose files are always part of a current change (get_repositories gives it as `change`; there, vcs_commit splits files off it): describe it, start a new one, squash it into the one before, or go back to another. The user is asked first.",
            json!({
                "action": one_of(&["describe", "new", "squash", "edit"], "Give the current change a description; describe it and start a new, empty one (or, with `on`, leave it as it is and start one there); move its files into the change before it; or go back to `change`, whose files the project's become."),
                "on": list("new: the changes to start it on, several for a merge (default: the current one)."),
                "change": s("edit: the change's id."),
                "description": s("describe: required. new: the finished change's (default: the one it has). squash: the change before's, after (default: its own, and the current one's when all of it goes)."),
                "files": list("squash: only these files (default: all)."),
            }),
            &["action"],
        ),
        tool(
            "vcs_stage",
            "Stage files as they are on disk, or unstage them, in a system with a staging area. vcs_commit with `files` doesn't need it. The user is asked first.",
            json!({
                "files": files(),
                "unstage": b("Take them out of the staging area instead (default false)."),
            }),
            &["files"],
        ),
        tool(
            "vcs_rollback",
            "Put changed files back as they are in the current revision: their local changes are lost (Local History keeps them). The user is asked first.",
            json!({ "files": files() }),
            &["files"],
        ),
        tool(
            "vcs_update",
            "Bring the server's new commits into the current branch, as Update Project does, local changes kept; or move another branch on to its server's. The user is asked first.",
            json!({
                "method": one_of(&["merge", "rebase"], "Where both sides have commits (default merge)."),
                "branch": s("Another local branch to move on, which must have no commits of its own."),
            }),
            &[],
        ),
        tool(
            "vcs_checkout",
            "Switch the project's files to a branch (one of the server's gets its local branch, made if there's none), or to a tag or commit on no branch. The user is asked first.",
            json!({
                "target": s("The branch (`main`, `origin/main`), tag or commit."),
                "localChanges": one_of(&["refuse", "carry", "discard"], "What to do if local changes would be overwritten: nothing and say so (the default), set them aside and put them back, or lose them."),
            }),
            &["target"],
        ),
        tool(
            "vcs_branch",
            "Create, rename or delete a branch. The user is asked first.",
            json!({
                "action": one_of(&["create", "rename", "delete", "delete_on_server"], "What to do."),
                "name": s("The branch; for delete_on_server with its server's name first (`origin/feature`)."),
                "from": s("create: the branch, tag or commit to start at (default: the current revision)."),
                "checkout": b("create: switch to it (default true)."),
                "newName": s("rename: its new name."),
            }),
            &["action", "name"],
        ),
        tool(
            "vcs_merge",
            "Merge a branch, tag or commit into the current branch (Git). If it stops on conflicts: vcs_conflicts, vcs_resolve_conflict, then vcs_operation. The user is asked first.",
            json!({
                "from": s("What to merge."),
                "message": s("The merge commit's message (default: the system's)."),
                "noFastForward": b("Make a merge commit even when the branch could just move on (default false)."),
            }),
            &["from"],
        ),
        tool(
            "vcs_rebase",
            "Put the current branch's own commits on top of another branch or commit. If it stops on conflicts: vcs_conflicts, vcs_resolve_conflict, then vcs_operation. In a system with a current change it can move any changes, and never stops: conflicts stay in them. The user is asked first.",
            json!({
                "onto": s("The branch, tag or commit to put them on."),
                "commits": list("Only with a current change: the changes to move (default: all of the current one's line that `onto` hasn't)."),
                "withLater": b("With `commits`: those after them too (default false: those are put on what was before them)."),
                "place": one_of(&["on", "after", "before"], "Only with a current change: on `onto`, beside what's there (default); between it and what's after it; or between it and what's before it."),
            }),
            &["onto"],
        ),
        tool(
            "vcs_apply_commits",
            "Cherry-pick commits onto the current branch, or revert them with new commits. In a system with a current change, the new ones go right before it. The user is asked first.",
            json!({
                "action": one_of(&["cherry_pick", "revert"], "What to do."),
                "commits": commits(),
            }),
            &["action", "commits"],
        ),
        tool(
            "vcs_rewrite_commits",
            "Change commits already on the current branch (any changes, in a system with a current change): one's message, several squashed into the oldest, or some dropped. Those after them get new ids. The user is asked first.",
            json!({
                "action": one_of(&["reword", "squash", "drop"], "What to do."),
                "commits": commits(),
                "message": s("reword and squash: the new message."),
            }),
            &["action", "commits"],
        ),
        tool(
            "vcs_reset",
            "Move the current branch to another commit (Git). The user is asked first.",
            json!({
                "commit": s("The commit, branch or tag."),
                "mode": one_of(&["soft", "mixed", "hard", "keep"], "What becomes of the changes since: staged, left unstaged (the default), lost with all local changes, or lost with local changes kept."),
            }),
            &["commit"],
        ),
        tool(
            "vcs_resolve_conflict",
            "Settle files' conflicts: with a whole side, without the file, with a text of your own, or as they are on disk once you've edited them (no conflict markers left). With `change`, in that change, and the changes after it get the result; the files on disk don't have to be that change's. The user is asked first.",
            json!({
                "files": files(),
                "resolution": one_of(&["ours", "theirs", "delete", "as_on_disk", "text"], "How (default `text` if there's one)."),
                "text": s("The whole file, settled: for one file."),
                "change": s("The change they're in conflict in, as vcs_conflicts takes it (default: the files on disk)."),
            }),
            &["files"],
        ),
        tool(
            "vcs_operation",
            "Go on with a stopped merge, rebase, cherry-pick or revert once its conflicts are resolved, give it up (everything as before it), or skip a rebase's commit (Git). The user is asked first.",
            json!({ "action": one_of(&["continue", "abort", "skip"], "What to do.") }),
            &["action"],
        ),
        tool(
            "vcs_undo",
            "Take back an operation, in a system that records them: the repository and its files are as before it, except files edited since, which keep the edits. It's an operation itself, so it can be taken back too. What was pushed stays on the server. The user is asked first.",
            json!({
                "operation": s("Which, as vcs_operations names it (default: the newest not taken back yet)."),
                "later": b("Take back those after it too; without this, it has to be the newest (default false)."),
            }),
            &[],
        ),
        tool(
            "vcs_lock",
            "Lock committed files on the server, or unlock them, in a system that has locks: others see you're working on them. The user is asked first.",
            json!({
                "files": files(),
                "unlock": b("Unlock them instead (default false)."),
            }),
            &["files"],
        ),
        tool(
            "vcs_tag",
            "Create, delete or push a tag. The user is asked first.",
            json!({
                "action": one_of(&["create", "delete", "push"], "What to do."),
                "name": s("The tag."),
                "commit": s("create: the commit it's on (default: the current revision)."),
                "remote": s("push: the remote (default `origin`)."),
            }),
            &["action", "name"],
        ),
        tool(
            "vcs_stash",
            "Put local changes aside and take them back: Git's stash, or OxIDE's shelf, which takes chosen files. The user is asked first.",
            json!({
                "action": one_of(&["save", "apply", "pop", "drop"], "Put aside; take back and keep; take back and remove; or remove."),
                "shelf": b("Use OxIDE's shelf instead of Git's stash (default false)."),
                "name": s("apply, pop and drop: which, as vcs_stashes names it (default: the newest)."),
                "message": s("save: what they are."),
                "files": list("save, with `shelf`: only these files (default: all that changed)."),
                "untracked": b("save, without `shelf`: files not under version control too (default false)."),
            }),
            &["action"],
        ),
        tool(
            "vcs_worktree",
            "Add a worktree (another folder with a branch of the same repository checked out) or remove one without changes (Git). The user is asked first.",
            json!({
                "action": one_of(&["add", "remove"], "What to do."),
                "folder": s("Its folder: absolute, or relative to the project. add: one that isn't there yet."),
                "branch": s("add: the branch to check out there; made if there's none."),
                "from": s("add: where a new branch starts (default: the current revision)."),
            }),
            &["action", "folder"],
        ),
        tool(
            "vcs_remote",
            "Add or remove a remote. The user is asked first.",
            json!({
                "action": one_of(&["add", "remove"], "What to do."),
                "name": s("The remote's name."),
                "url": s("add: its address."),
            }),
            &["action", "name"],
        ),
        tool(
            "vcs_init",
            "Make the project's folder a Git repository, if it isn't under version control. The user is asked first.",
            json!({}),
            &[],
        ),
    ]
}

/// Whether `repo`'s system can do what the tool `name` does.
fn offers(repo: &dyn Repository, name: &str) -> bool {
    match name {
        "vcs_branches" | "vcs_checkout" | "vcs_branch" => repo.branches().is_some(),
        "vcs_fetch" | "vcs_update" | "push_branch" => repo.remote().is_some(),
        "vcs_conflicts" | "vcs_resolve_conflict" => repo.merging().is_some(),
        "vcs_operation" => repo.merging().is_some_and(|m| m.stops()),
        "vcs_annotate" => repo.annotations().is_some(),
        "vcs_stage" => repo.index().is_some(),
        "vcs_locks" | "vcs_lock" => repo.locks().is_some(),
        "vcs_operations" | "vcs_undo" => repo.operations().is_some(),
        "vcs_change" => repo.working_change().is_some(),
        "vcs_rebase" | "vcs_apply_commits" | "vcs_rewrite_commits" => {
            git::is_git(repo) || repo.rewriting().is_some()
        }
        "vcs_tag" => repo.tags().is_some(),
        "vcs_merge" | "vcs_reset" | "vcs_stash" | "vcs_stashes" | "vcs_worktree"
        | "vcs_worktrees" => git::is_git(repo),
        "vcs_remote" => repo.remotes().is_some(),
        "create_pull_request" | "list_pull_requests" => repo.hosting().is_some(),
        // For a folder that has none.
        "vcs_init" => false,
        _ => true,
    }
}

/// The version control tools that work in `repo`.
fn offered(repo: &dyn Repository) -> Vec<String> {
    let mut all = vec!["git_status".to_string()];
    let more = tools().into_iter().chain(crate::ide_tools_git::tools());
    all.extend(more.filter_map(|t| Some(t["name"].as_str()?.to_string())));
    all.retain(|name| offers(repo, name));
    all
}

/// `get_repositories`' answer: each repository, its system and which tools
/// work there; the project's own first. `alsoIn`: other systems with a
/// repository in the same folder, which the user chose not to use.
pub(crate) fn repositories(all: &[Arc<dyn Repository>]) -> Value {
    let each = |(i, repo): (usize, &Arc<dyn Repository>)| {
        let branches = repo.branches().and_then(|b| b.list().ok());
        let stopped = repo.merging().and_then(|m| m.stopped());
        let remotes = repo.remote().and_then(|r| r.addresses().ok());
        let remotes = remotes.unwrap_or_default().into_iter();
        let change = repo.working_change().and_then(|w| w.current().ok());
        let change = change.map(|c| {
            let on = c.parents.iter().map(|p| &p.id).collect::<Vec<_>>();
            json!({ "id": c.id, "description": c.description, "on": on })
        });
        json!({
            "root": repo.root().display().to_string(),
            "vcs": repo.system(),
            "active": i == 0,
            "alsoIn": crate::vcs_choice::also_in(repo.root(), repo.system()),
            "branch": branches.map(|b| b.current.unwrap_or_else(|| "none (detached)".into())),
            "change": change,
            "stoppedOperation": stopped.map(Operation::word),
            "remotes": remotes.map(|(name, url)| format!("{name} {url}")).collect::<Vec<_>>(),
            "tools": offered(&**repo),
        })
    };
    let list: Vec<Value> = all.iter().enumerate().map(each).collect();
    pretty(&Value::Array(list))
}

/// `git_status`' answer, read now: what the IDE shows may not have caught
/// up with the change an agent has just made. Paths are the project's.
pub(crate) fn status(all: &[Arc<dyn Repository>], project: &Path) -> Value {
    let project = &project.canonicalize().unwrap_or(project.to_path_buf());
    let mut out = String::new();
    for repo in all {
        if all.len() > 1 {
            let gap = if out.is_empty() { "" } else { "\n" };
            out += &format!("{gap}Repository: {}\n", repo.root().display());
        }
        if let Err(e) = status_of(&**repo, project, &mut out) {
            return text(e, true);
        }
    }
    cut(out)
}

fn status_of(repo: &dyn Repository, project: &Path, out: &mut String) -> Result<(), String> {
    let rel = |p: &Path| p.strip_prefix(project).unwrap_or(p).display().to_string();
    let mut files = git::changes(repo, &Changed::Everything)?.files;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    *out += &format!("Version control: {}\n", repo.system());
    if let Some(branches) = repo.branches() {
        let on = branches.list()?.current;
        let on = on.as_deref().unwrap_or("none (detached)");
        *out += &format!("On branch {on}\n");
    }
    if let Some(op) = repo.merging().and_then(|m| m.stopped()) {
        *out += &format!("Stopped part way: {} (see vcs_conflicts)\n", op.word());
    }
    if let Some(working) = repo.working_change() {
        let change = working.current()?;
        let described = change.description.lines().next();
        let described = described.unwrap_or("(no description)");
        *out += &format!("Current change {}: {described}\n", change.id);
    }
    if files.is_empty() {
        *out += "Nothing changed: the working tree is clean.\n";
    }
    for f in &files {
        *out += &format!("{}: {}\n", kind(f.kind), rel(&f.path));
    }
    if let Some(index) = repo.index() {
        for e in index.status()? {
            if let Some(k) = e.staged {
                *out += &format!("staged ({}): {}\n", kind(k), rel(&e.path));
            }
        }
    }
    Ok(())
}

fn pretty(v: &Value) -> Value {
    text(serde_json::to_string_pretty(v).unwrap_or_default(), false)
}

/// Text cut to what one answer has, said so.
fn cut(mut s: String) -> Value {
    if s.len() > MAX_ANSWER {
        let mut at = MAX_ANSWER;
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        s.truncate(at);
        s.push_str("\n… (cut here: ask for one file, or fewer lines)");
    }
    text(s, false)
}

fn kind(k: StatusKind) -> &'static str {
    match k {
        StatusKind::Modified => "modified",
        StatusKind::Added => "added",
        StatusKind::Deleted => "deleted",
        StatusKind::Renamed => "renamed",
        StatusKind::Untracked => "untracked",
        StatusKind::Conflicted => "conflicted",
        StatusKind::Ignored => "ignored",
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// What a confirmed call does.
#[derive(Clone, Debug)]
pub(crate) enum Act {
    Init,
    Commit {
        files: Vec<PathBuf>,
        staged: bool,
        message: String,
        options: CommitOptions,
    },
    Stage(Vec<PathBuf>, bool),
    Rewrite(Rewrite),
    /// The current change: described, finished, or some of it (`None`: all)
    /// moved into the one before, which gets the text.
    Describe(String),
    NewChange(String),
    SquashChange(Option<Part>, String),
    Rollback(Vec<FileStatus>),
    Update(UpdateMethod),
    UpdateBranch(String),
    Checkout(Place, LocalChanges),
    Create(NewBranch),
    Rename(String, String),
    Delete(String),
    DeleteOnServer(String),
    Merge {
        from: String,
        message: Option<String>,
        flags: Vec<String>,
    },
    Rebase(String),
    CherryPick(Vec<String>),
    Revert(Vec<String>),
    Reword(String, String),
    Squash(Vec<String>, String),
    Drop(Vec<String>),
    Reset(String, ResetMode),
    /// These files' conflicts, in the change given, or on disk.
    Resolve(Vec<PathBuf>, Settled, Option<String>),
    Continue(Operation),
    Abort(Operation),
    Skip,
    Lock(Vec<PathBuf>, bool),
    /// This operation, the nth newest, and those after it.
    Undo(String, usize),
    Tag(String, String),
    DeleteTag(String),
    PushTag(String, String),
    Stash(String, bool),
    Unstash(String, Taken),
    Shelve(PathBuf, String, Vec<String>),
    Unshelve(Box<oxide_git::shelf::Shelf>, Taken),
    AddWorktree {
        folder: PathBuf,
        branch: String,
        from: Option<String>,
    },
    RemoveWorktree(PathBuf),
    AddRemote(String, String),
    RemoveRemote(String),
}

/// How a file's conflict is settled.
#[derive(Clone, Debug)]
pub(crate) enum Settled {
    Side(Resolution),
    Text(String),
    OnDisk,
}

/// What a confirmed call does with changes ([`Rewriting`]).
#[derive(Clone, Debug)]
pub(crate) enum Rewrite {
    Edit(String),
    StartOn(Vec<String>),
    Rebase(Vec<String>, Moved, To),
    Duplicate(Vec<String>, To),
    Reverse(Vec<String>),
    Reword(String, String),
    /// These into that one, with the text.
    Squash(Vec<String>, String, String),
    Drop(Vec<String>),
}

impl Rewrite {
    fn button(&self) -> &'static str {
        match self {
            Rewrite::Edit(_) => "Edit",
            Rewrite::StartOn(_) => "New Change",
            Rewrite::Rebase(..) => "Rebase",
            Rewrite::Duplicate(..) => "Cherry-Pick",
            Rewrite::Reverse(_) => "Revert",
            Rewrite::Reword(..) => "Reword",
            Rewrite::Squash(..) => "Squash",
            Rewrite::Drop(_) => "Drop",
        }
    }

    fn run(self, r: &dyn Rewriting) -> Result<String, String> {
        match self {
            Rewrite::Edit(id) => r.edit(&id),
            Rewrite::StartOn(ids) => r.start_on(&ids),
            Rewrite::Rebase(ids, moved, to) => r.rebase(&ids, moved, &to),
            Rewrite::Duplicate(ids, to) => r.duplicate(&ids, &to),
            Rewrite::Reverse(ids) => r.reverse(&ids),
            Rewrite::Reword(id, text) => r.reword(&id, &text),
            Rewrite::Squash(ids, into, text) => r.squash_into(&ids, &into, &text),
            Rewrite::Drop(ids) => r.drop(&ids),
        }
    }
}

/// What to check out ([`Target`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    Local(String),
    Remote(String),
    Detached(String),
}

/// How changes put aside are taken back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Taken {
    Apply,
    Pop,
    Drop,
}

/// A call, with all that working it out needs off the UI thread.
pub(crate) struct Ask {
    name: String,
    a: Value,
    repo: Arc<dyn Repository>,
    /// The project's folder.
    project: PathBuf,
    shelves: Option<PathBuf>,
    who: String,
    /// The repository is named in the question: there's another.
    several: bool,
}

impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.name, self.a)
    }
}

type Rows = Vec<(String, String)>;

/// A name an agent gave (a branch, a revision, a remote): never an option
/// to the system's program.
fn plain(name: &str, what: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("Give {what}."));
    }
    if name.starts_with('-') || name.chars().any(char::is_control) {
        return Err(format!("{name:?} can't be {what}."));
    }
    Ok(name.to_string())
}

impl Ask {
    fn s(&self, key: &str) -> &str {
        self.a[key].as_str().unwrap_or("").trim()
    }

    fn on(&self, key: &str, or: bool) -> bool {
        self.a[key].as_bool().unwrap_or(or)
    }

    fn root(&self) -> &Path {
        self.repo.root()
    }

    fn rel(&self, path: &Path) -> String {
        let rel = path.strip_prefix(self.root()).unwrap_or(path);
        rel.display().to_string()
    }

    /// A path in the project, as the repository knows it. It needn't be
    /// there: it may be deleted, or only in an older revision.
    fn path(&self, given: &str) -> Result<PathBuf, String> {
        let given = given.trim();
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let project = real(&self.project);
        let whole = match Path::new(given) {
            p if p.is_absolute() => p.to_path_buf(),
            p => project.join(p.strip_prefix("./").unwrap_or(p)),
        };
        let up = std::path::Component::ParentDir;
        let rel = whole
            .strip_prefix(&project)
            .or_else(|_| whole.strip_prefix(&self.project))
            .ok()
            .filter(|_| !whole.components().any(|c| c == up));
        let Some(rel) = rel else {
            return Err(format!("{given}: it isn't in the project."));
        };
        // Joining nothing would end it in a slash.
        let path = match rel.as_os_str().is_empty() {
            true => project,
            false => project.join(rel),
        };
        // Through a link out of it, neither. A link itself is a file.
        let parent = path.ancestors().skip(1).find(|p| p.exists());
        if parent.is_some_and(|p| {
            path != real(&self.project) && !real(p).starts_with(real(&self.project))
        }) {
            return Err(format!("{given}: a link leads out of the project."));
        }
        if !path.starts_with(self.root()) && !self.root().starts_with(&path) {
            return Err(format!(
                "{given} isn't in the repository {}.",
                self.root().display()
            ));
        }
        Ok(path)
    }

    fn files(&self) -> Result<Vec<PathBuf>, String> {
        let given = self.a["files"].as_array().into_iter().flatten();
        let mut files: Vec<PathBuf> = given
            .filter_map(Value::as_str)
            .map(|f| self.path(f))
            .collect::<Result<_, _>>()?;
        files.sort();
        files.dedup();
        Ok(files)
    }

    fn some_files(&self) -> Result<Vec<PathBuf>, String> {
        let files = self.files()?;
        match files.is_empty() {
            true => Err("Name the files (`files`).".into()),
            false => Ok(files),
        }
    }

    /// The files named, as the status has them: each must have changed.
    fn changed(&self, files: &[PathBuf]) -> Result<Vec<FileStatus>, String> {
        let status = git::changes(&*self.repo, &Changed::Everything)?.files;
        let find = |f: &PathBuf| {
            let found = status.iter().find(|s| s.path == *f).cloned();
            found.ok_or_else(|| match f.is_dir() {
                true => format!("{} is a folder: name its files.", self.rel(f)),
                false => format!("{} hasn't changed.", self.rel(f)),
            })
        };
        files.iter().map(find).collect()
    }

    /// A revision by a name for it; none, or `HEAD`: the current one.
    fn revision(&self, name: &str) -> Result<Revision, String> {
        match name.trim() {
            "" | "HEAD" | "current" => Ok(Revision::Current),
            name => {
                let name = plain(name, "a revision")?;
                let id = self.repo.resolve(&name);
                id.map(Revision::Id)
                    .map_err(|e| format!("No revision {name}: {e}"))
            }
        }
    }

    fn commit(&self, name: &str) -> Result<Commit, String> {
        let found = self.repo.log_of(&self.revision(name)?, None, 1)?;
        found
            .into_iter()
            .next()
            .ok_or("There are no commits.".into())
    }

    fn commits(&self) -> Result<Vec<Commit>, String> {
        self.named_commits("commits")
    }

    fn named_commits(&self, key: &str) -> Result<Vec<Commit>, String> {
        let given = self.a[key].as_array().into_iter().flatten();
        let all: Vec<Commit> = given
            .filter_map(Value::as_str)
            .map(|c| self.commit(c))
            .collect::<Result<_, _>>()?;
        match all.is_empty() {
            true => Err(format!("Name the commits (`{key}`).")),
            false => Ok(all),
        }
    }

    fn branches(&self) -> Result<&dyn BranchOps, String> {
        self.repo.branches().ok_or("It has no branches.".into())
    }

    fn local_branch(&self, name: &str) -> Result<String, String> {
        let name = plain(name, "a branch")?;
        match self.branches()?.list()?.local.contains(&name) {
            true => Ok(name),
            false => Err(format!("No local branch {name}.")),
        }
    }

    fn stopped(&self) -> Result<Operation, String> {
        let stopped = git::merging(&*self.repo)?.stopped();
        stopped.ok_or("No merge or other operation is stopped part way.".into())
    }
}

fn commit_json(c: &Commit) -> Value {
    let mut v = json!({
        "id": c.id,
        "author": format!("{} <{}>", c.author, c.email),
        "date": oxide_vcs::time_as("yyyy-MM-dd HH:mm:ss", c.time, c.offset),
        "message": c.message.trim_end(),
        "parents": c.parents,
    });
    if let Some(change) = &c.change {
        v["change"] = json!({
            "id": change.id,
            "current": change.current,
            "canBeRewritten": !change.fixed,
            "inConflict": change.conflict,
            "empty": change.empty,
        });
    }
    v
}

/// Commits a line each, for a question: at most 20.
fn lines(commits: &[Commit]) -> String {
    let mut s: Vec<String> = commits
        .iter()
        .take(20)
        .map(|c| format!("{} {}", c.shown_id(), c.summary))
        .collect();
    if commits.len() > 20 {
        s.push(format!("… and {} more", commits.len() - 20));
    }
    s.join("\n")
}

/// Commits a line each, all of them: those a call acts on.
fn every(commits: &[Commit]) -> String {
    let line = |c: &Commit| format!("{} {}", c.shown_id(), c.summary);
    commits.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Whether the system rewrites them all.
fn rewritable(commits: &[Commit]) -> Result<(), String> {
    let fixed = |c: &&Commit| c.change.as_ref().is_some_and(|c| c.fixed);
    match commits.iter().find(fixed) {
        Some(c) => Err(format!(
            "{} {} can't be rewritten: others may have it.",
            c.shown_id(),
            c.summary
        )),
        None => Ok(()),
    }
}

/// Commits a question looks through, to say how many there are.
const MANY: usize = 1_000;
/// As good as every commit, for a filter after the search.
const ALL: usize = 1_000_000;

impl Ask {
    /// A tool's answer, for one that only reads.
    fn read(&self) -> Result<Value, String> {
        let repo = &*self.repo;
        match self.name.as_str() {
            "vcs_log" => self.log(),
            "vcs_show_commit" => {
                let commit = self.commit(self.s("commit"))?;
                if !self.on("filesOnly", false) {
                    return Ok(cut(repo.commit_text(&commit.id)?));
                }
                let mut v = commit_json(&commit);
                v["files"] = self.file_list(&repo.commit_files(&commit.id)?);
                Ok(pretty(&v))
            }
            "vcs_diff" => self.diff(),
            "vcs_file_at_revision" => {
                let path = self.path(self.s("file"))?;
                let at = self.revision(self.s("revision"))?;
                match repo.content(&path, &at, MAX_FILE)? {
                    Content::Text(t) => Ok(cut(t)),
                    Content::Missing => Err("The file isn't in that revision.".into()),
                    Content::Binary => Err("The file isn't text.".into()),
                    Content::TooLarge(n) => Err(format!("The file is too large ({n} bytes).")),
                }
            }
            "vcs_annotate" => self.annotate(),
            "vcs_branches" => {
                let all = self.branches()?.list()?;
                let each = |b: &oxide_vcs::BranchRef| {
                    json!({
                        "name": b.name, "onServer": b.remote, "tracks": b.upstream,
                        "ahead": b.upstream.as_ref().map(|_| b.ahead),
                        "behind": b.upstream.as_ref().map(|_| b.behind),
                        "commit": b.commit,
                    })
                };
                Ok(pretty(&json!({
                    "vcs": repo.system(),
                    "current": all.current,
                    "commit": all.head_commit,
                    "stoppedOperation": all.operation.map(Operation::word),
                    "branches": all.refs.iter().map(each).collect::<Vec<_>>(),
                    "tags": all.tags,
                })))
            }
            "vcs_conflicts" => self.conflicts(),
            "vcs_locks" => {
                let locks = repo.locks().ok_or("It has no locks.")?.list()?;
                let each = |l: &oxide_vcs::locks::Lock| {
                    let by = match &l.owner {
                        Owner::Me => "you",
                        Owner::Other(who) => who,
                        Owner::Unknown => "(the server doesn't say)",
                    };
                    let since = l
                        .since
                        .map(|t| oxide_vcs::time_as("yyyy-MM-dd HH:mm:ss", t, 0) + " UTC");
                    json!({ "file": self.rel(&l.path), "by": by, "since": since })
                };
                Ok(pretty(&json!(locks.iter().map(each).collect::<Vec<_>>())))
            }
            "vcs_operations" => {
                let operations = repo.operations().ok_or(NO_OPERATIONS)?;
                let limit = self.a["limit"].as_u64().unwrap_or(30).clamp(1, 500);
                let each = |o: &oxide_vcs::Logged| {
                    let when = oxide_vcs::time_as("yyyy-MM-dd HH:mm:ss", o.time, 0) + " UTC";
                    json!({ "id": o.id, "what": o.what, "command": o.command, "when": when })
                };
                let list = operations.list(limit as usize)?;
                Ok(pretty(&json!(list.iter().map(each).collect::<Vec<_>>())))
            }
            "vcs_stashes" => {
                let stashes = oxide_git::stash::list(self.root())?;
                let stash =
                    |s: &oxide_git::stash::Stash| json!({ "name": s.name, "message": s.message });
                let shelf = |s: &oxide_git::shelf::Shelf| {
                    let files: Vec<&String> = s.files.iter().map(|f| &f.1).collect();
                    json!({ "name": shelf_name(s), "message": s.message, "files": files })
                };
                Ok(pretty(&json!({
                    "stashes": stashes.iter().map(stash).collect::<Vec<_>>(),
                    "shelves": self.shelves().iter().map(shelf).collect::<Vec<_>>(),
                })))
            }
            "vcs_worktrees" => {
                let all = oxide_git::worktree::list(self.root())?;
                let each = |w: &oxide_git::worktree::Listed| {
                    json!({
                        "folder": w.path.display().to_string(), "branch": w.branch,
                        "commit": w.head, "main": w.main, "locked": w.locked,
                    })
                };
                Ok(pretty(&json!(all.iter().map(each).collect::<Vec<_>>())))
            }
            _ => {
                let said = if self.on("unshallow", false) {
                    if !git::is_git(repo) {
                        return Err("Only a Git clone can be shallow.".into());
                    }
                    oxide_git::cli::unshallow(self.root())?
                } else {
                    git::remote(repo)?.fetch()?
                };
                Ok(text(or_done(said, "Fetched."), false))
            }
        }
    }

    fn file_list(&self, files: &[FileStatus]) -> Value {
        let each = |f: &FileStatus| json!({ "file": self.rel(&f.path), "status": kind(f.kind) });
        files.iter().map(each).collect()
    }

    fn log(&self) -> Result<Value, String> {
        let limit = self.a["limit"].as_u64().unwrap_or(30).clamp(1, 500) as usize;
        let date = |key: &str| -> Result<Option<When>, String> {
            let given = self.s(key);
            let shape: String = given
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect();
            match shape.as_str() {
                "" => Ok(None),
                "0000-00-00" if key == "since" => {
                    Ok(Some(When::Local(format!("{given} 00:00:00"))))
                }
                "0000-00-00" => Ok(Some(When::Local(format!("{given} 23:59:59")))),
                "0000-00-00 00:00:00" => Ok(Some(When::Local(given.to_string()))),
                _ => Err(format!(
                    "`{key}` is a date: 2026-11-30, or 2026-11-30 14:00:00."
                )),
            }
        };
        let (since, until) = (date("since")?, date("until")?);
        let (all, without) = (self.on("allBranches", false), self.s("without"));
        let (words, author) = (self.s("text"), self.s("author"));
        let path = match self.s("path") {
            "" => None,
            p => Some(self.path(p)?),
        };
        let searched =
            !words.is_empty() || !author.is_empty() || since.is_some() || until.is_some();
        let branch = self.revision(self.s("branch"))?;
        let mut found = if searched || (path.is_some() && (all || branch != Revision::Current)) {
            if words.chars().chain(author.chars()).any(char::is_control) {
                return Err("`text` and `author` are one line each.".into());
            }
            let branches = match all {
                true => Vec::new(),
                false => vec![self.commit(self.s("branch"))?.id],
            };
            let query = LogQuery {
                text: words.into(),
                branches,
                users: (!author.is_empty())
                    .then(|| author.to_string())
                    .into_iter()
                    .collect(),
                since,
                until,
                paths: path
                    .iter()
                    .map(|p| self.rel(p))
                    .filter(|p| !p.is_empty())
                    .collect(),
                ..Default::default()
            };
            let most = if without.is_empty() { limit } else { ALL };
            self.repo.search(&query, most)?
        } else if let Some(path) = &path {
            let history = self.repo.file_history(path)?;
            history.into_iter().map(|(c, _)| c).collect()
        } else if all {
            self.repo
                .log(if without.is_empty() { limit } else { ALL })?
        } else {
            let not = (!without.is_empty())
                .then(|| self.revision(without))
                .transpose()?;
            self.repo.log_of(&branch, not.as_ref(), limit)?
        };
        if !without.is_empty() && (searched || all || path.is_some()) {
            let had = self.repo.log_of(&self.revision(without)?, None, ALL)?;
            let had: std::collections::HashSet<String> = had.into_iter().map(|c| c.id).collect();
            found.retain(|c| !had.contains(&c.id));
        }
        found.truncate(limit);
        Ok(pretty(&found.iter().map(commit_json).collect()))
    }

    fn diff(&self) -> Result<Value, String> {
        let repo = &*self.repo;
        let scope = match self.s("path") {
            "" => self.path(&self.project.to_string_lossy())?,
            p => self.path(p)?,
        };
        let from = self.revision(self.s("from"))?;
        let to = match self.s("to") {
            "" => None,
            name => Some(self.commit(name)?.id),
        };
        let mut files = match &to {
            Some(to) => {
                let from = match &from {
                    Revision::Id(id) => id.clone(),
                    Revision::Current => self.commit("")?.id,
                };
                repo.files_between(&from, to)?
            }
            // All of it, where the project is more than the repository.
            None => repo.changed_since(
                &from,
                Some(&scope)
                    .filter(|s| s.starts_with(self.root()))
                    .map(PathBuf::as_path),
            )?,
        };
        files.retain(|f| f.path.starts_with(&scope));
        if files.is_empty() {
            return Ok(text("No differences.", false));
        }
        if self.on("filesOnly", false) {
            return Ok(pretty(&self.file_list(&files)));
        }
        let mut patch = String::new();
        for f in &files {
            if patch.len() > MAX_ANSWER {
                break;
            }
            let rel = self.rel(&f.path);
            let old = repo.content(&f.path, &from, MAX_FILE)?;
            let new = match &to {
                Some(id) => repo.content(&f.path, &Revision::Id(id.clone()), MAX_FILE)?,
                None => on_disk(&f.path)?,
            };
            let odd = |c: &Content| matches!(c, Content::Binary | Content::TooLarge(_));
            if odd(&old) || odd(&new) {
                patch.push_str(&format!("Binary or large file {rel} differs\n"));
            } else {
                let (old, new) = (old.into_text(), new.into_text());
                patch.push_str(&oxide_vcs::unified_text(
                    &rel,
                    old.as_deref(),
                    new.as_deref(),
                ));
            }
        }
        Ok(cut(patch))
    }

    fn annotate(&self) -> Result<Value, String> {
        let path = self.path(self.s("file"))?;
        let at = self.revision(self.s("revision"))?;
        let by = self
            .repo
            .annotations()
            .ok_or("It can't tell who changed lines.")?;
        let Content::Text(all) = self.repo.content(&path, &at, MAX_FILE)? else {
            return Err("The file isn't text in that revision, or isn't in it.".into());
        };
        let blame = by.annotate(&path, &at, &BlameOptions::default())?;
        let line = |key: &str, or: usize| self.a[key].as_u64().map_or(or, |n| n.max(1) as usize);
        let (first, last) = (line("startLine", 1), line("endLine", usize::MAX));
        let mut out = String::new();
        for (i, l) in all.lines().enumerate().take(last).skip(first - 1) {
            let who = blame.lines.get(i).and_then(|b| blame.commits.get(b.commit));
            let who = who.map_or_else(String::new, |c| {
                let day = oxide_vcs::time_as("yyyy-MM-dd", c.time, c.offset);
                format!("{} {day} {}", c.short(), c.author)
            });
            out.push_str(&format!("{:>6} {who} | {l}\n", i + 1));
        }
        Ok(cut(out))
    }

    /// `change`, for the conflicts it keeps; `None`: the files on disk's.
    fn kept(&self) -> Result<Option<Commit>, String> {
        match self.s("change") {
            "" => Ok(None),
            name => Ok(Some(self.commit(&plain(name, "a change (`change`)")?)?)),
        }
    }

    fn conflicts(&self) -> Result<Value, String> {
        let kept = self.kept()?.map(|c| c.id);
        crate::conflicts::with(&*self.repo, kept.as_deref(), |m| self.conflicts_in(m))
    }

    fn conflicts_in(&self, merging: &dyn oxide_vcs::merge::Merging) -> Result<Value, String> {
        let sides =
            |names: Option<[String; 2]>| names.map(|[o, t]| json!({ "ours": o, "theirs": t }));
        if !self.s("file").is_empty() {
            let path = self.path(self.s("file"))?;
            let mut v = match merging.conflict(&path)? {
                Conflict::Text(s) => {
                    json!({ "kind": "text", "base": s.base, "ours": s.ours, "theirs": s.theirs })
                }
                Conflict::DeletedByUs { theirs } => {
                    json!({ "kind": "deleted by us, changed by them", "theirs": theirs })
                }
                Conflict::DeletedByThem { ours } => {
                    json!({ "kind": "deleted by them, changed by us", "ours": ours })
                }
                Conflict::Binary => json!({ "kind": "binary" }),
                Conflict::Many(n) => json!({
                    "kind": format!("{n} sides: they're between the markers in the file"),
                }),
            };
            if let Some(from) = sides(merging.names(&path)) {
                v["from"] = from;
            }
            return Ok(pretty(&v));
        }
        let stopped = merging.stopped();
        let files = merging.conflicted()?;
        let each = |c: &oxide_vcs::merge::Conflicted| {
            let mut v = json!({
                "file": self.rel(&c.path),
                "ours": kind(c.ours),
                "theirs": kind(c.theirs),
            });
            if let Some(from) = sides(c.names.clone()) {
                v["from"] = from;
            }
            v
        };
        let what = stopped.is_some() || (!merging.stops() && !files.is_empty());
        Ok(pretty(&json!({
            "operation": stopped.map(Operation::word),
            "what": what.then(|| merging.heading()),
            "files": files.iter().map(each).collect::<Vec<_>>(),
        })))
    }

    fn shelves(&self) -> Vec<oxide_git::shelf::Shelf> {
        let store = self.shelves.as_deref();
        store.map(oxide_git::shelf::list).unwrap_or_default()
    }
}

/// A shelf's name for the tools: its folder's.
fn shelf_name(s: &oxide_git::shelf::Shelf) -> String {
    let name = s.dir.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// A file as it is on disk; a link is one that isn't text.
fn on_disk(path: &Path) -> Result<Content, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Content::Missing),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(m) if !m.is_file() => Ok(Content::Binary),
        Ok(m) if m.len() > MAX_FILE => Ok(Content::TooLarge(m.len())),
        Ok(_) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(match String::from_utf8(bytes) {
                Ok(t) if !t.contains('\0') => Content::Text(t.replace("\r\n", "\n")),
                _ => Content::Binary,
            })
        }
    }
}

fn or_done(said: String, done: &str) -> String {
    match said.trim() {
        "" => done.to_string(),
        said => said.to_string(),
    }
}

impl Ask {
    /// What a tool that changes something would do, and how it's asked.
    fn plan(self: &Arc<Self>) -> Result<GitPlan, String> {
        let mut rows: Rows = Vec::new();
        if self.several {
            rows.push(("Repository".into(), self.root().display().to_string()));
        }
        // Where it all happens, unless the question says it another way.
        if let Some(branches) = self.repo.branches()
            && matches!(
                self.name.as_str(),
                "vcs_commit" | "vcs_apply_commits" | "vcs_rewrite_commits" | "vcs_operation"
            )
        {
            rows.push(("Branch".into(), branches.list()?.head_label()));
        }
        let (what, act) = self.act(&mut rows)?;
        Ok(GitPlan {
            first: format!("{} wants to {what} ({}):", self.who, self.repo.system()),
            rows,
            push: None,
            pr: None,
            act: Some((act, Some(self.clone()))),
        })
    }

    fn act(&self, rows: &mut Rows) -> Result<(&'static str, Act), String> {
        let repo = &*self.repo;
        let root = self.root();
        let action = self.s("action");
        let odd = || Err(format!("{}: no action {action:?}.", self.name));
        let mut row = |label: &str, text: String| rows.push((label.to_string(), text));
        let file_row = |files: &[PathBuf]| -> String {
            let all: Vec<String> = files.iter().map(|f| self.rel(f)).collect();
            all.join("\n")
        };
        let status_row = |files: &[FileStatus]| -> String {
            let line = |f: &FileStatus| format!("{} {}", kind(f.kind), self.rel(&f.path));
            files.iter().map(line).collect::<Vec<_>>().join("\n")
        };
        Ok(match self.name.as_str() {
            "vcs_commit" => {
                let message = self.s("message").to_string();
                if message.is_empty() {
                    return Err("Give the commit a message (`message`).".into());
                }
                let (staged, amend) = (self.on("staged", false), self.on("amend", false));
                let files = self.files()?;
                if staged {
                    if !files.is_empty() {
                        return Err("Give `files` or `staged`, not both.".into());
                    }
                    let index = repo
                        .index()
                        .ok_or("It has no staging area: name the files.")?;
                    let entries = index.status()?;
                    let staged = entries
                        .iter()
                        .filter_map(|e| Some(format!("{} {}", kind(e.staged?), self.rel(&e.path))));
                    let staged: Vec<String> = staged.collect();
                    if staged.is_empty() && !amend {
                        return Err("Nothing is staged.".into());
                    }
                    row("Staged", staged.join("\n"));
                } else if !files.is_empty() {
                    row("Files", status_row(&self.changed(&files)?));
                } else if !amend {
                    return Err("Name the files to commit (`files`), or say `staged`.".into());
                }
                row("Message", message.clone());
                if amend {
                    row("Replaces", lines(&[self.commit("")?]));
                }
                let author = match self.s("author") {
                    "" => None,
                    author => Some(plain(author, "an author")?),
                };
                if let Some(author) = &author {
                    row("Author", author.clone());
                }
                let options = CommitOptions {
                    amend,
                    signoff: self.on("signoff", false),
                    author,
                    ..Default::default()
                };
                let act = Act::Commit {
                    files,
                    staged,
                    message,
                    options,
                };
                (
                    if amend {
                        "amend the last commit"
                    } else {
                        "commit"
                    },
                    act,
                )
            }
            "vcs_change" => {
                let working = change_view::working(repo)?;
                let change = working.current()?;
                let given = self.s("description").trim_end().to_string();
                if action == "edit" || (action == "new" && self.a["on"].is_array()) {
                    return self.other_change(action, &mut row);
                }
                let first = change.description.lines().next().unwrap_or_default();
                row("Change", format!("{} {first}", change.short_id()));
                match action {
                    "describe" if given.is_empty() => {
                        return Err("Give the change a description (`description`).".into());
                    }
                    "describe" => {
                        row("Description", given.clone());
                        ("describe the current change", Act::Describe(given))
                    }
                    "new" => {
                        let text = match given.is_empty() {
                            true => change.description,
                            false => given,
                        };
                        row("Description", text.clone());
                        ("start a new change", Act::NewChange(text))
                    }
                    "squash" => {
                        let into = change.squashes_into()?;
                        let files = self.files()?;
                        let text = match (given.is_empty(), files.is_empty()) {
                            (false, _) => given,
                            (true, true) => into.described_with(&change.description),
                            (true, false) => into.description.clone(),
                        };
                        let taken = match files.is_empty() {
                            true => git::changes(repo, &Changed::Everything)?.files,
                            false => self.changed(&files)?,
                        };
                        if taken.is_empty() {
                            return Err("There are no changes to squash.".into());
                        }
                        row("Files", status_row(&taken));
                        row("Description after", text.clone());
                        let part = (!files.is_empty()).then(|| Part {
                            whole: files,
                            texts: Vec::new(),
                        });
                        (
                            "squash into the change before",
                            Act::SquashChange(part, text),
                        )
                    }
                    _ => return odd(),
                }
            }
            "vcs_stage" => {
                let files = self.some_files()?;
                row("Files", file_row(&files));
                match self.on("unstage", false) {
                    true => ("unstage files", Act::Stage(files, false)),
                    false => ("stage files", Act::Stage(files, true)),
                }
            }
            "vcs_rollback" => {
                let files = self.changed(&self.some_files()?)?;
                if let Some(f) = files.iter().find(|f| f.kind == StatusKind::Untracked) {
                    return Err(format!(
                        "{} isn't under version control.",
                        self.rel(&f.path)
                    ));
                }
                row("Changes lost", status_row(&files));
                ("roll back files", Act::Rollback(files))
            }
            "vcs_update" => {
                if !self.s("branch").is_empty() {
                    let name = self.local_branch(self.s("branch"))?;
                    row("Branch", name.clone());
                    ("move a branch on to the server's", Act::UpdateBranch(name))
                } else {
                    let method = match self.s("method") {
                        "" | "merge" => UpdateMethod::Merge,
                        "rebase" => UpdateMethod::Rebase,
                        other => return Err(format!("No method {other}: merge or rebase.")),
                    };
                    let only = self.repo.remote().and_then(|r| r.only_method());
                    let method = only.unwrap_or(method);
                    let current = self.branches()?.list()?.current;
                    let current = match current {
                        // Its change goes on the server's main one.
                        None if self.repo.working_change().is_some() => "none".to_string(),
                        current => current.ok_or("On no branch: check one out.")?,
                    };
                    row("Branch", current);
                    let how = if method == UpdateMethod::Merge {
                        "Merge"
                    } else {
                        "Rebase"
                    };
                    row("Method", how.into());
                    ("update from the server", Act::Update(method))
                }
            }
            "vcs_checkout" => {
                let name = plain(self.s("target"), "a branch, tag or commit")?;
                let all = self.branches()?.list()?;
                let place = if all.local.contains(&name) {
                    row("Branch", name.clone());
                    Place::Local(name)
                } else if all.remote.contains(&name) {
                    row("The server's branch", name.clone());
                    Place::Remote(name)
                } else {
                    let commit = self.commit(&name)?;
                    row("On no branch, at", format!("{name}\n{}", lines(&[commit])));
                    Place::Detached(name)
                };
                let changes = match self.s("localChanges") {
                    "" | "refuse" => LocalChanges::Refuse,
                    "carry" => {
                        row("Local changes", "Set aside and put back".into());
                        LocalChanges::Carry
                    }
                    "discard" => {
                        row("Local changes", "LOST".into());
                        LocalChanges::Discard
                    }
                    other => return Err(format!("No {other}: refuse, carry or discard.")),
                };
                ("check out", Act::Checkout(place, changes))
            }
            "vcs_branch" => {
                let given = plain(self.s("name"), "a branch's name")?;
                match action {
                    "create" => {
                        let checkout = self.on("checkout", true);
                        let from = match self.s("from") {
                            "" => None,
                            from => {
                                row("From", format!("{from}\n{}", lines(&[self.commit(from)?])));
                                Some(from.to_string())
                            }
                        };
                        row("Branch", given.clone());
                        row("Check it out", if checkout { "Yes" } else { "No" }.into());
                        let new = NewBranch {
                            name: given,
                            from,
                            checkout,
                            overwrite: false,
                        };
                        ("create a branch", Act::Create(new))
                    }
                    "rename" => {
                        let from = self.local_branch(&given)?;
                        let to = plain(self.s("newName"), "the new name (`newName`)")?;
                        row("Branch", from.clone());
                        row("New name", to.clone());
                        ("rename a branch", Act::Rename(from, to))
                    }
                    "delete" => {
                        let name = self.local_branch(&given)?;
                        let at = Revision::Id(repo.resolve(&name)?);
                        let own = repo.log_of(&at, Some(&Revision::Current), MANY)?;
                        row("Branch", name.clone());
                        if !own.is_empty() {
                            row("Commits the current branch hasn't", lines(&own));
                        }
                        ("delete a branch", Act::Delete(name))
                    }
                    "delete_on_server" => {
                        if !self.branches()?.list()?.remote.contains(&given) {
                            return Err(format!(
                                "No branch {given} on the server (as last fetched)."
                            ));
                        }
                        row("The server's branch", given.clone());
                        ("delete a branch on the server", Act::DeleteOnServer(given))
                    }
                    _ => return odd(),
                }
            }
            "vcs_merge" => {
                let from = plain(self.s("from"), "what to merge (`from`)")?;
                let new = repo.log_of(&self.revision(&from)?, Some(&Revision::Current), MANY)?;
                if new.is_empty() {
                    return Err(format!(
                        "Nothing to merge: the current branch has all of {from}."
                    ));
                }
                row("From", from.clone());
                let into = self.branches()?.list()?.head_label();
                row("Into", into);
                row("Commits", lines(&new));
                let message = Some(self.s("message")).filter(|m| !m.is_empty());
                if let Some(m) = message {
                    row("Message", m.into());
                }
                let flags = match self.on("noFastForward", false) {
                    true => vec!["--no-ff".to_string()],
                    false => Vec::new(),
                };
                let message = message.map(str::to_string);
                (
                    "merge",
                    Act::Merge {
                        from,
                        message,
                        flags,
                    },
                )
            }
            "vcs_rebase" | "vcs_apply_commits" | "vcs_rewrite_commits"
                if repo.rewriting().is_some() =>
            {
                self.rewrite(action, &mut row)?
            }
            "vcs_rebase" => {
                let onto = plain(self.s("onto"), "what to rebase onto (`onto`)")?;
                let own = repo.log_of(&Revision::Current, Some(&self.revision(&onto)?), MANY)?;
                row("Branch", self.branches()?.list()?.head_label());
                row("Onto", format!("{onto}\n{}", lines(&[self.commit(&onto)?])));
                row("Commits that get new ids", lines(&own));
                ("rebase the current branch", Act::Rebase(onto))
            }
            "vcs_apply_commits" => {
                let commits = self.commits()?;
                row("Commits", every(&commits));
                let ids = commits.into_iter().map(|c| c.id).collect();
                match action {
                    "cherry_pick" => ("cherry-pick commits", Act::CherryPick(ids)),
                    "revert" => ("revert commits", Act::Revert(ids)),
                    _ => return odd(),
                }
            }
            "vcs_rewrite_commits" => {
                let commits = self.commits()?;
                row("Commits", every(&commits));
                if commits
                    .iter()
                    .any(|c| oxide_git::rewrite::pushed(root, &c.id))
                {
                    row(
                        "Already pushed",
                        "Others may have them: the branch will differ from the server's".into(),
                    );
                }
                let message = self.s("message").to_string();
                if action != "drop" {
                    if message.is_empty() {
                        return Err("Give the new message (`message`).".into());
                    }
                    row("Message", message.clone());
                }
                let mut ids: Vec<String> = commits.into_iter().map(|c| c.id).collect();
                match (action, ids.len()) {
                    ("reword", 1) => {
                        let id = ids.remove(0);
                        ("change a commit's message", Act::Reword(id, message))
                    }
                    ("reword", _) => return Err("Reword one commit at a time.".into()),
                    ("squash", 1) => return Err("Name at least two commits to squash.".into()),
                    ("squash", _) => ("squash commits", Act::Squash(ids, message)),
                    ("drop", _) => ("drop commits", Act::Drop(ids)),
                    _ => return odd(),
                }
            }
            "vcs_reset" => {
                if self.s("commit").is_empty() {
                    return Err("Name the commit (`commit`).".into());
                }
                let to = self.commit(self.s("commit"))?;
                let (mode, then) = match self.s("mode") {
                    "soft" => (ResetMode::Soft, "Kept, staged"),
                    "" | "mixed" => (ResetMode::Mixed, "Kept, unstaged"),
                    "hard" => (ResetMode::Hard, "LOST, with every local change"),
                    "keep" => (ResetMode::Keep, "LOST; local changes are kept"),
                    other => return Err(format!("No mode {other}.")),
                };
                let gone = Revision::Id(to.id.clone());
                let gone = repo.log_of(&Revision::Current, Some(&gone), MANY)?;
                row("Branch", self.branches()?.list()?.head_label());
                row("To", lines(std::slice::from_ref(&to)));
                if !gone.is_empty() {
                    row("Commits taken off it", lines(&gone));
                }
                row("Their changes", then.into());
                ("reset the current branch", Act::Reset(to.id, mode))
            }
            "vcs_resolve_conflict" => {
                let files = self.some_files()?;
                let kept = self.kept()?;
                rewritable(kept.as_slice())?;
                let id = kept.as_ref().map(|c| c.id.clone());
                let conflicted = crate::conflicts::with(repo, id.as_deref(), |m| m.conflicted())?;
                if let Some(f) = files
                    .iter()
                    .find(|f| conflicted.iter().all(|c| c.path != **f))
                {
                    return Err(format!("{} isn't in conflict.", self.rel(f)));
                }
                let text = self.a["text"].as_str();
                let default = if text.is_some() { "text" } else { "" };
                let how = Some(self.s("resolution")).filter(|r| !r.is_empty());
                let how = match how.unwrap_or(default) {
                    "ours" => Settled::Side(Resolution::Ours),
                    "theirs" => Settled::Side(Resolution::Theirs),
                    "delete" => Settled::Side(Resolution::Delete),
                    "as_on_disk" => Settled::OnDisk,
                    "text" => Settled::Text(text.ok_or("Give the settled file (`text`).")?.into()),
                    "" => return Err("Say how (`resolution`, or `text`).".into()),
                    other => return Err(format!("No resolution {other:?}.")),
                };
                let marked = |t: &str| t.lines().any(|l| l.starts_with("<<<<<<< "));
                match &how {
                    Settled::OnDisk if id.is_some() => {
                        return Err("That change's files aren't those on disk: give `text`.".into());
                    }
                    Settled::OnDisk => {
                        let left =
                            |f: &&PathBuf| matches!(on_disk(f), Ok(Content::Text(t)) if marked(&t));
                        if let Some(f) = files.iter().find(left) {
                            return Err(format!("{} still has conflict markers.", self.rel(f)));
                        }
                    }
                    Settled::Text(_) if files.len() > 1 => {
                        return Err("A `text` is for one file.".into());
                    }
                    Settled::Text(t) if marked(t) => {
                        return Err("The text still has conflict markers.".into());
                    }
                    _ => {}
                }
                row("Files", file_row(&files));
                if let Some(c) = &kept {
                    row("In", every(std::slice::from_ref(c)));
                }
                let names = conflicted.iter().find(|c| files.contains(&c.path));
                let [ours, theirs] = names.and_then(|c| c.names.clone()).map_or_else(
                    || ["Ours", "Theirs"].map(str::to_string),
                    |[o, t]| [format!("Ours, {o}"), format!("Theirs, {t}")],
                );
                let says = match &how {
                    Settled::Side(Resolution::Ours) => ours,
                    Settled::Side(Resolution::Theirs) => theirs,
                    Settled::Side(Resolution::Delete) => "The file deleted".into(),
                    Settled::OnDisk => "As it is on disk".into(),
                    Settled::Text(t) => cut(t.clone()).as_str().unwrap_or_default().to_string(),
                };
                row("With", says);
                ("resolve conflicts", Act::Resolve(files, how, id))
            }
            "vcs_operation" => {
                let stopped = self.stopped()?;
                let merging = git::merging(repo)?;
                row("Operation", merging.heading());
                match action {
                    "continue" => {
                        let left = merging.conflicted()?;
                        if !left.is_empty() {
                            let left: Vec<PathBuf> = left.into_iter().map(|c| c.path).collect();
                            return Err(format!("Still in conflict:\n{}", file_row(&left)));
                        }
                        ("go on with a stopped operation", Act::Continue(stopped))
                    }
                    "abort" => ("give up a stopped operation", Act::Abort(stopped)),
                    "skip" if stopped == Operation::Rebase && git::is_git(repo) => {
                        ("skip a rebase's commit", Act::Skip)
                    }
                    "skip" => return Err("Only a rebase's commit can be skipped.".into()),
                    _ => return odd(),
                }
            }
            "vcs_undo" => {
                let operations = repo.operations().ok_or(NO_OPERATIONS)?;
                let wanted = self.s("operation");
                let id = match wanted.is_empty() {
                    true => operations.last()?.ok_or("There's nothing to undo.")?.id,
                    false => wanted.to_string(),
                };
                let all = operations.list(500)?;
                let mut found = all
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.id.starts_with(&id));
                let (at, one) = match (found.next(), found.next()) {
                    (Some(one), None) => one,
                    (None, _) => return Err(format!("No operation {id}: see vcs_operations.")),
                    _ => return Err(format!("{id} is the start of several operations' ids.")),
                };
                if one.first {
                    return Err("There was no repository before that.".into());
                }
                if one.stays {
                    return Err("That can't be undone.".into());
                }
                // What was undone, and its undo: nothing's lost by going
                // past them to the one before.
                let after = all[..at].iter().filter(|o| !o.stays).count();
                if after > 0 && !wanted.is_empty() && !self.on("later", false) {
                    return Err(format!(
                        "It isn't the newest, with {} since: give `later` to undo those too.",
                        count(after, "operation")
                    ));
                }
                row("Undo", one.what.clone());
                if !one.command.is_empty() {
                    row("Which was", one.command.clone());
                }
                if at > 0 {
                    let after = all[..at].iter().filter(|o| !o.stays);
                    let after: Vec<&str> = after.map(|o| o.what.as_str()).collect();
                    if !after.is_empty() {
                        row("And those after it", after.join("\n"));
                    }
                }
                ("undo an operation", Act::Undo(one.id.clone(), at + 1))
            }
            "vcs_lock" => {
                let files = self.some_files()?;
                row("Files", file_row(&files));
                if !self.on("unlock", false) {
                    ("lock files", Act::Lock(files, true))
                } else {
                    let held = repo.locks().ok_or("It has no locks.")?.list()?;
                    let theirs = held.iter().filter(|l| files.contains(&l.path));
                    let theirs = theirs.filter_map(|l| match &l.owner {
                        Owner::Other(who) => Some(format!("{} by {who}", self.rel(&l.path))),
                        _ => None,
                    });
                    let theirs = theirs.collect::<Vec<_>>().join("\n");
                    if !theirs.is_empty() {
                        row("Locked by others", theirs);
                    }
                    ("unlock files", Act::Lock(files, false))
                }
            }
            "vcs_tag" => {
                let name = plain(self.s("name"), "a tag's name")?;
                row("Tag", name.clone());
                match action {
                    "create" => {
                        let on = self.commit(self.s("commit"))?;
                        row("On", lines(std::slice::from_ref(&on)));
                        ("create a tag", Act::Tag(name, on.id))
                    }
                    "delete" => ("delete a tag", Act::DeleteTag(name)),
                    "push" if !git::is_git(repo) => {
                        return Err(format!("{} can't push a tag.", repo.system()));
                    }
                    "push" => {
                        let remote = match self.s("remote") {
                            "" => "origin".to_string(),
                            r => plain(r, "a remote")?,
                        };
                        row("To", remote.clone());
                        ("push a tag", Act::PushTag(name, remote))
                    }
                    _ => return odd(),
                }
            }
            "vcs_stash" => self.stash(action, &mut row)?,
            "vcs_worktree" => {
                let given = plain(self.s("folder"), "a folder")?;
                let folder = self.project.join(given);
                row("Folder", folder.display().to_string());
                match action {
                    "add" => {
                        if folder.exists() {
                            return Err(format!("{} is there already.", folder.display()));
                        }
                        let branch = plain(self.s("branch"), "a branch (`branch`)")?;
                        let all = self.branches()?.list()?;
                        let new = !all.local.contains(&branch);
                        row(if new { "New branch" } else { "Branch" }, branch.clone());
                        let from = match new {
                            true => {
                                let from = self.commit(self.s("from"))?;
                                row("From", lines(std::slice::from_ref(&from)));
                                Some(from.id)
                            }
                            false => None,
                        };
                        (
                            "add a worktree",
                            Act::AddWorktree {
                                folder,
                                branch,
                                from,
                            },
                        )
                    }
                    "remove" => {
                        let real = folder.canonicalize().unwrap_or(folder);
                        let all = oxide_git::worktree::list(root)?;
                        if !all.iter().any(|w| w.path == real && !w.main) {
                            return Err(format!("{} isn't one of its worktrees.", real.display()));
                        }
                        ("remove a worktree", Act::RemoveWorktree(real))
                    }
                    _ => return odd(),
                }
            }
            "vcs_remote" => {
                let name = plain(self.s("name"), "a remote's name")?;
                row("Remote", name.clone());
                match action {
                    "add" => {
                        let url = plain(self.s("url"), "its address (`url`)")?;
                        row("Address", url.clone());
                        ("add a remote", Act::AddRemote(name, url))
                    }
                    "remove" => ("remove a remote", Act::RemoveRemote(name)),
                    _ => return odd(),
                }
            }
            other => return Err(format!("No tool {other}.")),
        })
    }

    /// vcs_change's `edit`, and `new` on other changes.
    fn other_change(
        &self,
        action: &str,
        row: &mut impl FnMut(&str, String),
    ) -> Result<(&'static str, Act), String> {
        if self.repo.rewriting().is_none() {
            return Err("It can only work on the current change.".into());
        }
        if action == "edit" {
            let to = self.commit(&plain(self.s("change"), "a change (`change`)")?)?;
            rewritable(std::slice::from_ref(&to))?;
            row("Go back to", every(std::slice::from_ref(&to)));
            return Ok(("edit another change", Act::Rewrite(Rewrite::Edit(to.id))));
        }
        let on = self.named_commits("on")?;
        row("On", every(&on));
        let ids = on.into_iter().map(|c| c.id).collect();
        Ok(("start a new change", Act::Rewrite(Rewrite::StartOn(ids))))
    }

    /// vcs_rebase, vcs_apply_commits and vcs_rewrite_commits, where any
    /// change can be rewritten.
    fn rewrite(
        &self,
        action: &str,
        row: &mut impl FnMut(&str, String),
    ) -> Result<(&'static str, Act), String> {
        let repo = &*self.repo;
        let working = change_view::working(repo)?;
        let ids = |of: &[Commit]| of.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        if self.name == "vcs_rebase" {
            let onto = self.commit(&plain(self.s("onto"), "what to rebase onto (`onto`)")?)?;
            let (moved, commits) = match self.a["commits"].is_array() {
                true if self.on("withLater", false) => (Moved::WithLater, self.commits()?),
                true => (Moved::Alone, self.commits()?),
                false => (Moved::Line, vec![self.commit(&working.current()?.id)?]),
            };
            rewritable(&commits)?;
            let what = match moved {
                Moved::Alone => "Changes",
                Moved::WithLater => "Changes, and those after them",
                Moved::Line => "The line of",
            };
            row(what, every(&commits));
            let (label, to) = match self.s("place") {
                "" | "on" => ("On top of", To::On(onto.id.clone())),
                "after" => ("Right after", To::After(onto.id.clone())),
                "before" => ("Right before", To::Before(onto.id.clone())),
                other => return Err(format!("No place {other}.")),
            };
            row(label, every(&[onto]));
            let act = Rewrite::Rebase(ids(&commits), moved, to);
            return Ok(("rebase changes", Act::Rewrite(act)));
        }
        let commits = self.commits()?;
        row("Commits", every(&commits));
        let all = ids(&commits);
        let before = || Ok::<_, String>(To::Before(self.commit(&working.current()?.id)?.id));
        let (what, act) = match action {
            "cherry_pick" => ("cherry-pick commits", Rewrite::Duplicate(all, before()?)),
            "revert" => ("revert commits", Rewrite::Reverse(all)),
            "reword" | "squash" | "drop" => {
                rewritable(&commits)?;
                let text = self.s("message").to_string();
                if action != "drop" {
                    if text.is_empty() {
                        return Err("Give the new message (`message`).".into());
                    }
                    row("Message", text.clone());
                }
                match (action, all.len()) {
                    ("drop", _) => ("drop commits", Rewrite::Drop(all)),
                    ("reword", 1) => {
                        let id = commits[0].id.clone();
                        ("change a commit's message", Rewrite::Reword(id, text))
                    }
                    ("reword", _) => return Err("Reword one commit at a time.".into()),
                    (_, 1) => return Err("Name at least two commits to squash.".into()),
                    _ => {
                        // Into the oldest: the last the log lists.
                        let log = repo.log(ALL)?;
                        let into = log.iter().rev().find(|c| all.contains(&c.id));
                        let into = into.ok_or("The commits aren't in the log.")?.id.clone();
                        let rest = all.into_iter().filter(|id| *id != into).collect();
                        ("squash commits", Rewrite::Squash(rest, into, text))
                    }
                }
            }
            _ => return Err(format!("{}: no action {action:?}.", self.name)),
        };
        Ok((what, Act::Rewrite(act)))
    }

    fn stash(
        &self,
        action: &str,
        row: &mut impl FnMut(&str, String),
    ) -> Result<(&'static str, Act), String> {
        let (root, shelf) = (self.root(), self.on("shelf", false));
        let message = self.s("message").to_string();
        let taken = match action {
            "save" => {
                let files = self.files()?;
                if shelf {
                    let store = self
                        .shelves
                        .clone()
                        .ok_or("There's nowhere to keep shelves.")?;
                    let rels: Vec<String> = files.iter().map(|f| self.rel(f)).collect();
                    let all = oxide_git::shelf::changed(root, &rels)?;
                    if all.is_empty() {
                        return Err("No changes to shelve.".into());
                    }
                    let all: Vec<String> = all.iter().map(|(s, p)| format!("{s} {p}")).collect();
                    row("Files", all.join("\n"));
                    row("Message", message.clone());
                    return Ok(("shelve changes", Act::Shelve(store, message, rels)));
                }
                if !files.is_empty() {
                    return Err("A stash takes every change: use `shelf` for chosen files.".into());
                }
                let untracked = self.on("untracked", false);
                let mut all = git::changes(&*self.repo, &Changed::Everything)?.files;
                all.retain(|f| untracked || f.kind != StatusKind::Untracked);
                if all.is_empty() {
                    return Err("No changes to stash.".into());
                }
                let line = |f: &FileStatus| format!("{} {}", kind(f.kind), self.rel(&f.path));
                row("Files", all.iter().map(line).collect::<Vec<_>>().join("\n"));
                row("Message", message.clone());
                return Ok(("stash changes", Act::Stash(message, untracked)));
            }
            "apply" => Taken::Apply,
            "pop" => Taken::Pop,
            "drop" => Taken::Drop,
            _ => return Err(format!("vcs_stash: no action {action:?}.")),
        };
        let name = self.s("name");
        let what = match taken {
            Taken::Drop => "delete changes put aside",
            _ => "take back changes put aside",
        };
        row(
            "Keep them put aside too",
            if taken == Taken::Apply { "Yes" } else { "No" }.into(),
        );
        if shelf {
            let mut all = self.shelves().into_iter();
            let found = all.find(|s| name.is_empty() || shelf_name(s) == name);
            let found = found.ok_or("No such shelf (see vcs_stashes).")?;
            row("Shelf", format!("{} {}", shelf_name(&found), found.message));
            return Ok((what, Act::Unshelve(Box::new(found), taken)));
        }
        let mut all = oxide_git::stash::list(root)?.into_iter();
        let found = all.find(|s| name.is_empty() || s.name == name);
        let found = found.ok_or("No such stash (see vcs_stashes).")?;
        row(
            "Stash",
            format!("{} {} ({:.10})", found.name, found.message, found.id),
        );
        Ok((what, Act::Unstash(found.name, taken)))
    }
}

impl Act {
    /// The dialog's title and its button.
    pub(crate) fn asked(&self) -> (&'static str, &'static str) {
        const CHANGE: &str = "Change the Repository on the Agent's Behalf?";
        const PUBLISH: &str = crate::ide_tools_git::PUBLISH_TITLE;
        match self {
            Act::Init => (CHANGE, "Create Repository"),
            Act::Commit { .. } => (CHANGE, "Commit"),
            Act::Describe(_) => (CHANGE, "Describe"),
            Act::NewChange(_) => (CHANGE, "New Change"),
            Act::SquashChange(..) => (CHANGE, "Squash"),
            Act::Rewrite(what) => (CHANGE, what.button()),
            Act::Stage(_, true) => (CHANGE, "Stage"),
            Act::Stage(_, false) => (CHANGE, "Unstage"),
            Act::Rollback(_) => (CHANGE, "Rollback"),
            Act::Update(_) | Act::UpdateBranch(_) => (CHANGE, "Update"),
            Act::Checkout(..) => (CHANGE, "Checkout"),
            Act::Create(_) | Act::Tag(..) => (CHANGE, "Create"),
            Act::Rename(..) => (CHANGE, "Rename"),
            Act::Delete(_) | Act::DeleteTag(_) => (CHANGE, "Delete"),
            Act::DeleteOnServer(_) => (PUBLISH, "Delete"),
            Act::PushTag(..) => (PUBLISH, "Push"),
            Act::Merge { .. } => (CHANGE, "Merge"),
            Act::Rebase(_) => (CHANGE, "Rebase"),
            Act::CherryPick(_) => (CHANGE, "Cherry-Pick"),
            Act::Revert(_) => (CHANGE, "Revert"),
            Act::Reword(..) => (CHANGE, "Reword"),
            Act::Squash(..) => (CHANGE, "Squash"),
            Act::Drop(_) => (CHANGE, "Drop"),
            Act::Reset(..) => (CHANGE, "Reset"),
            Act::Resolve(..) => (CHANGE, "Resolve"),
            Act::Continue(_) => (CHANGE, "Continue"),
            Act::Abort(_) => (CHANGE, "Abort"),
            Act::Skip => (CHANGE, "Skip"),
            Act::Undo(..) => (CHANGE, "Undo"),
            Act::Lock(_, true) => (CHANGE, "Lock"),
            Act::Lock(_, false) => (CHANGE, "Unlock"),
            Act::Stash(..) => (CHANGE, "Stash"),
            Act::Shelve(..) => (CHANGE, "Shelve"),
            Act::Unstash(_, Taken::Drop) | Act::Unshelve(_, Taken::Drop) => (CHANGE, "Delete"),
            Act::Unstash(..) => (CHANGE, "Unstash"),
            Act::Unshelve(..) => (CHANGE, "Unshelve"),
            Act::AddWorktree { .. } | Act::AddRemote(..) => (CHANGE, "Add"),
            Act::RemoveWorktree(_) | Act::RemoveRemote(_) => (CHANGE, "Remove"),
        }
    }

    /// Do it, off the UI thread. What was done.
    fn run(self, repo: &dyn Repository) -> Result<String, String> {
        let root = repo.root();
        let branches = || repo.branches().ok_or("It has no branches.".to_string());
        let index = || repo.index().ok_or("It has no staging area.".to_string());
        let locks = || repo.locks().ok_or("It has no locks.".to_string());
        let tags = || repo.tags().ok_or("It has no tags.".to_string());
        let remotes = || {
            repo.remotes()
                .ok_or("Its remotes can't be changed.".to_string())
        };
        use oxide_git::{branch_ops, rewrite, shelf, stash, worktree};
        match self {
            Act::Init => Err("It's under version control already.".into()),
            Act::Commit {
                files,
                staged,
                message,
                options,
            } => {
                let made = match staged {
                    true => index()?.commit(&message, &options, false)?,
                    false => repo.commit(&files, &message, &options)?,
                };
                let id = repo.log_of(&Revision::Current, None, 1)?;
                let id = id.first().map(|c| c.id.as_str()).unwrap_or_default();
                Ok(format!("Committed {id}\n{}", made.said.trim()))
            }
            Act::Describe(text) => {
                let done = change_view::working(repo)?.describe(&text);
                done.map(|()| "Described.".into())
            }
            Act::NewChange(text) => {
                let working = change_view::working(repo)?;
                working.start_new(&text)?;
                Ok(format!("The current change is {}.", working.current()?.id))
            }
            Act::SquashChange(part, text) => {
                let done = change_view::working(repo)?.squash(part.as_ref(), &text);
                done.map(|()| "Squashed.".into())
            }
            Act::Rewrite(what) => {
                let rewriting = repo.rewriting().ok_or("It can't rewrite changes.")?;
                let said = what.run(rewriting)?;
                Ok(match said.is_empty() {
                    true => "Done.".into(),
                    false => format!("Done: {said}."),
                })
            }
            Act::Stage(files, true) => index()?.stage(&files).map(|()| "Staged.".into()),
            Act::Stage(files, false) => index()?.unstage(&files).map(|()| "Unstaged.".into()),
            Act::Rollback(files) => {
                repo.revert(&files)?;
                Ok(format!("Rolled back {}.", count(files.len(), "file")))
            }
            Act::Update(method) => {
                let options = UpdateOptions {
                    method,
                    shelf: None,
                };
                let done = git::remote(repo)?.update(&options)?;
                if done.commits.is_empty() && done.before == done.after {
                    return Ok(format!("{} was up to date.", done.branch));
                }
                Ok(format!(
                    "Updated {}: {} and {} arrived.\n{}",
                    done.branch,
                    count(done.commits.len(), "commit"),
                    count(done.files.len(), "changed file"),
                    lines(&done.commits)
                ))
            }
            Act::UpdateBranch(name) => git::remote(repo)?.update_branch(&name),
            Act::Checkout(place, changes) => {
                let (target, name) = match &place {
                    Place::Local(n) => (Target::Local(n), n),
                    Place::Remote(n) => (Target::Remote(n), n),
                    Place::Detached(n) => (Target::Detached(n), n),
                };
                branches()?.checkout(target, changes)?.done()?;
                Ok(format!("Checked out {name}."))
            }
            Act::Create(new) => branches()?.create(&new),
            Act::Rename(from, to) => {
                branches()?.rename(&from, &to, false)?;
                Ok(format!("Renamed {from} to {to}."))
            }
            Act::Delete(name) => {
                let gone = branches()?.delete(&name)?;
                Ok(format!("Deleted {name}, which was at {}.", gone.tip))
            }
            Act::DeleteOnServer(name) => git::remote(repo)?.delete_branch(&name),
            Act::Merge {
                from,
                message,
                flags,
            } => branch_ops::merge_with(root, &from, &flags, message.as_deref()),
            Act::Rebase(onto) => branch_ops::rebase_with(root, Some(&onto), None, None, &[]),
            Act::CherryPick(ids) => rewrite::cherry_pick(root, &ids),
            Act::Revert(ids) => rewrite::revert(root, &ids),
            Act::Reword(id, message) => rewrite::reword(root, &id, &message),
            Act::Squash(ids, message) => rewrite::squash(root, &ids, &message),
            Act::Drop(ids) => rewrite::drop(root, &ids),
            Act::Reset(id, mode) => rewrite::reset(root, &id, mode),
            Act::Resolve(files, how, kept) => {
                crate::conflicts::with(repo, kept.as_deref(), |merging| {
                    for f in &files {
                        match &how {
                            Settled::Side(how) => merging.settle(f, *how)?,
                            Settled::Text(text) => merging.settle_with(f, text)?,
                            Settled::OnDisk => merging.mark_resolved(f)?,
                        }
                    }
                    let left = merging.conflicted()?.len();
                    Ok(match left {
                        0 if merging.stopped().is_some() => {
                            "Every conflict is resolved: go on with vcs_operation.".into()
                        }
                        0 => "Every conflict is resolved.".into(),
                        n => format!("{} still in conflict.", count(n, "file")),
                    })
                })
            }
            Act::Continue(op) => git::merging(repo)?.resume(op),
            Act::Abort(op) => git::merging(repo)?.abort(op),
            Act::Skip => branch_ops::skip_commit(root),
            Act::Undo(id, n) => {
                crate::operations::back(repo, &id, n)?;
                Ok("Undone.".into())
            }
            Act::Lock(files, true) => locks()?.lock(&files).map(|()| "Locked.".into()),
            Act::Lock(files, false) => locks()?.unlock(&files).map(|()| "Unlocked.".into()),
            Act::Tag(name, id) => {
                let made = tags()?.create(&name, &id);
                made.map(|()| format!("Created {name}."))
            }
            Act::DeleteTag(name) => {
                let gone = tags()?.delete(&name);
                gone.map(|()| format!("Deleted {name}."))
            }
            Act::PushTag(name, remote) => branch_ops::push_tag(root, &name, &remote),
            Act::Stash(message, untracked) => stash::push(root, &message, false, untracked),
            Act::Unstash(name, Taken::Drop) => stash::drop(root, &name),
            Act::Unstash(name, taken) => stash::apply(root, &name, taken == Taken::Pop, false),
            Act::Shelve(store, message, files) => {
                let made = shelf::shelve(root, &store, &message, &files)?;
                Ok(format!("Shelved as {}.", shelf_name(&made)))
            }
            Act::Unshelve(s, Taken::Drop) => shelf::delete(&s),
            Act::Unshelve(s, taken) => shelf::unshelve(root, &s, taken == Taken::Pop),
            Act::AddWorktree {
                folder,
                branch,
                from,
            } => worktree::add_at(root, &folder, &branch, from.as_deref()),
            Act::RemoveWorktree(folder) => worktree::remove_at(root, &folder),
            Act::AddRemote(name, url) => {
                remotes()?.add(&name, &url)?;
                Ok(format!("Added {name}."))
            }
            Act::RemoveRemote(name) => {
                remotes()?.remove(&name)?;
                Ok(format!("Removed {name}."))
            }
        }
    }
}

/// `act`'s answer; one that stopped on conflicts says what's next.
fn answer(act: Act, repo: &dyn Repository) -> Value {
    match act.run(repo) {
        Ok(said) => text(or_done(said, "Done."), false),
        Err(e) => {
            let conflicts = repo.merging().is_some_and(|m| m.says_conflicts(&e));
            let next = match conflicts {
                true => {
                    "\nIt stopped on conflicts: see vcs_conflicts, settle each file with vcs_resolve_conflict, then vcs_operation."
                }
                false => "",
            };
            text(format!("{}{next}", e.trim_end()), true)
        }
    }
}

impl Workbench {
    /// The repository a call is about: the one it names, its files', or
    /// the project's own.
    fn vcs_for(&self, a: &Value) -> Result<Arc<dyn Repository>, String> {
        let named = a["repository"].as_str().filter(|r| !r.trim().is_empty());
        if let Some(named) = named {
            let path = self.tool_path(named);
            let path = path.canonicalize().unwrap_or(path);
            let mut all = self.git.repositories().into_iter();
            return all
                .find(|r| r.root() == path)
                .ok_or_else(|| format!("No repository at {named} (see get_repositories)."));
        }
        let files = a["files"].as_array().and_then(|f| f.first());
        let file = files.or(a.get("file")).or(a.get("path"));
        let of_file = file.and_then(Value::as_str).and_then(|f| {
            let path = self.tool_path(f);
            self.git
                .repository(&path)
                .or_else(|| self.git.repository(&path.canonicalize().ok()?))
        });
        of_file
            .or_else(|| self.git.vcs().cloned())
            .ok_or_else(|| self.no_vcs().to_string())
    }

    /// One of version control's tools.
    pub(crate) fn vcs_tool(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let who = self.caller_who(call.from);
        if call.name == "vcs_init" {
            if let Some(repo) = self.git.vcs() {
                let why = format!(
                    "The project is under version control already ({}).",
                    repo.system()
                );
                return self.tool_fail(&call, why);
            }
            let folder = self.root_dir.clone();
            let plan = GitPlan {
                first: format!("{who} wants to create a Git repository:"),
                rows: vec![("Folder".into(), folder.display().to_string())],
                push: None,
                pr: None,
                act: Some((Act::Init, None)),
            };
            return self.git_plan_ready(tree, call, plan);
        }
        let repo = match self.vcs_for(&call.arguments) {
            Ok(r) => r,
            Err(e) => return self.tool_fail(&call, e),
        };
        if !offers(&*repo, &call.name) {
            let why = format!(
                "{} doesn't do that here: get_repositories lists the tools that work in each repository.",
                repo.system()
            );
            return self.tool_fail(&call, why);
        }
        let ask = Arc::new(Ask {
            name: call.name.clone(),
            a: call.arguments.clone(),
            repo,
            project: self.root_dir.clone(),
            shelves: self.shelf_store.clone(),
            who,
            several: self.git.repositories().len() > 1,
        });
        // What's typed is what's compared and committed.
        if call.name == "vcs_diff" || !READS.contains(&call.name.as_str()) {
            self.save_all(tree);
        }
        if READS.contains(&call.name.as_str()) {
            return self
                .answer_on_worker(call, move || ask.read().unwrap_or_else(|e| text(e, true)));
        }
        self.work_out(call, move || ask.plan());
    }

    /// Do what was shown, off the UI thread. It's worked out again first:
    /// if the answer's no longer what was shown (a commit made meanwhile,
    /// another branch checked out), nothing is done.
    pub(crate) fn carry_out_act(&mut self, tree: &mut WidgetTree, call: ToolCall, plan: GitPlan) {
        self.save_all(tree);
        let ask = plan.act.and_then(|(_, ask)| ask);
        let Some(ask) = ask else {
            let folder = self.root_dir.clone();
            return self.answer_on_worker(call, move || match oxide_git::cli::init(&folder) {
                Ok(said) => text(or_done(said, "Created."), false),
                Err(e) => text(e, true),
            });
        };
        let shown = plan.rows;
        self.answer_on_worker(call, move || match ask.plan() {
            Ok(now) if now.rows == shown => match now.act {
                Some((act, _)) => answer(act, &*ask.repo),
                None => text("Nothing to do.", true),
            },
            Ok(_) => text(
                "The repository changed while the user was asked, so nothing was done: call it again.",
                true,
            ),
            Err(e) => text(e, true),
        });
    }

    /// Why there's no repository to speak of.
    pub(crate) fn no_vcs(&self) -> &'static str {
        match self.safe.on {
            true => UNTRUSTED,
            false => NOT_UNDER,
        }
    }
}

const UNTRUSTED: &str =
    "The project is open in Safe Mode: its version control isn't read until the user trusts it.";

/// Said where there's no repository.
const NOT_UNDER: &str =
    "The project isn't under version control (vcs_init makes it a Git repository).";

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::agent_tools::Caller;
    use crate::ide_tools::{ASKS_FIRST, BRAVE_KEY, Wait};

    struct Bench {
        tree: WidgetTree,
        wb: Workbench,
        base: PathBuf,
        dir: PathBuf,
    }

    fn g(d: &Path, a: &[&str]) -> String {
        oxide_git::cli::git(d, a).unwrap()
    }

    /// A clone, `work`, of `up.git` with one commit on `main`; brave.
    fn bench(name: &str) -> Bench {
        let base = std::env::temp_dir().join(format!("oxide-vcs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        g(&base, &["init", "-q", "--bare", "-b", "main", "up.git"]);
        g(&base, &["clone", "-q", "up.git", "work"]);
        let dir = base.join("work");
        for (k, v) in [
            ("user.email", "t@t"),
            ("user.name", "T"),
            ("commit.gpgsign", "false"),
        ] {
            g(&dir, &["config", k, v]);
        }
        g(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        g(&dir, &["add", "."]);
        g(&dir, &["commit", "-qm", "First"]);
        g(&dir, &["push", "-qu", "origin", "main"]);
        open(base, dir)
    }

    fn open(base: PathBuf, dir: PathBuf) -> Bench {
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        wb.shelf_store = Some(base.join("shelves"));
        let mut b = Bench {
            tree,
            wb,
            base,
            dir,
        };
        b.brave(true);
        b
    }

    impl Bench {
        fn brave(&mut self, on: bool) {
            let global = crate::settings::Scope::Global;
            self.wb
                .settings
                .set(BRAVE_KEY, Some(Value::Bool(on)), global);
        }

        fn write(&self, file: &str, text: &str) {
            std::fs::write(self.dir.join(file), text).unwrap();
        }

        fn read(&self, file: &str) -> String {
            std::fs::read_to_string(self.dir.join(file)).unwrap()
        }

        fn send(&mut self, name: &str, a: Value) -> std::sync::mpsc::Receiver<Value> {
            let (tx, rx) = std::sync::mpsc::channel();
            let n = crate::mcp_server::next_id();
            self.wb.remote_replies.borrow_mut().insert(n, tx);
            let call = ToolCall {
                from: Caller::Remote(n),
                session: None,
                id: json!(n),
                name: name.into(),
                arguments: a,
            };
            self.wb.run_agent_tool(&mut self.tree, call);
            rx
        }

        fn answer(&mut self, rx: &std::sync::mpsc::Receiver<Value>) -> (String, bool) {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                if let Ok(v) = rx.try_recv() {
                    let t = v["content"][0]["text"].as_str().unwrap_or("").to_string();
                    return (t, v["isError"].as_bool().unwrap_or(false));
                }
                assert!(Instant::now() < until, "no answer");
                self.wb.run_tool_waits(&mut self.tree);
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        #[track_caller]
        fn ok(&mut self, name: &str, a: Value) -> String {
            let rx = self.send(name, a);
            let (t, err) = self.answer(&rx);
            assert!(!err, "{name}: {t}");
            t
        }

        #[track_caller]
        fn fails(&mut self, name: &str, a: Value, with: &str) {
            let rx = self.send(name, a);
            let (t, err) = self.answer(&rx);
            assert!(err && t.contains(with), "{name}: {t}");
        }

        #[track_caller]
        fn json(&mut self, name: &str, a: Value) -> Value {
            serde_json::from_str(&self.ok(name, a)).unwrap()
        }

        /// The question's rows, once it's asked.
        fn asked(&mut self) -> Vec<(String, String)> {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(Wait::Confirm { plan: Some(p), .. }) = self.wb.tool_waits.last() {
                    return p.rows.clone();
                }
                assert!(Instant::now() < until, "no question");
                self.wb.run_tool_waits(&mut self.tree);
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn choose(&mut self, n: usize) {
            let Some(Wait::Confirm { choice, .. }) = self.wb.tool_waits.last() else {
                panic!("no question");
            };
            choice.set(Some(n));
        }

        fn subject(&self, at: &str) -> String {
            g(&self.dir, &["log", "-1", "--format=%s", at])
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    /// A tool either only reads or asks first; Safe Mode holds them all.
    #[test]
    fn every_tool_that_changes_something_asks() {
        for t in tools() {
            let name = t["name"].as_str().unwrap();
            assert_ne!(READS.contains(&name), ASKS_FIRST.contains(&name), "{name}");
            assert!(crate::safe_mode::held_tool(name), "{name}");
        }
    }

    #[test]
    fn the_active_system_and_its_tools_are_told() {
        let mut b = bench("active");
        let all = b.json("get_repositories", json!({}));
        assert_eq!(
            (&all[0]["vcs"], &all[0]["active"]),
            (&json!("Git"), &json!(true))
        );
        assert_eq!(all[0]["branch"], "main");
        let has = |v: &Value, t: &str| v[0]["tools"].as_array().unwrap().contains(&json!(t));
        assert!(has(&all, "vcs_stash") && has(&all, "push_branch") && !has(&all, "vcs_lock"));
        assert!(
            b.ok("git_status", json!({}))
                .starts_with("Version control: Git\nOn branch")
        );
        b.fails(
            "vcs_lock",
            json!({ "files": ["a.txt"] }),
            "Git doesn't do that",
        );
        // Another system: named, and without what only Git does.
        let told = git::tests::told(&b.dir);
        b.wb.git.set_for_tests(Some(told));
        let all = b.json("get_repositories", json!({}));
        assert_eq!(all[0]["vcs"], "Told");
        assert!(has(&all, "vcs_commit") && !has(&all, "vcs_stash"));
        b.fails(
            "vcs_stash",
            json!({ "action": "save" }),
            "Told doesn't do that",
        );
        b.fails("vcs_update", json!({}), "Told doesn't do that");
        // Safe Mode says why there's nothing to tell.
        b.wb.git.set_for_tests(None);
        assert!(
            b.ok("get_repositories", json!({}))
                .contains("isn't under version control")
        );
        b.wb.safe.on = true;
        assert!(b.ok("get_repositories", json!({})).contains("Safe Mode"));
    }

    #[test]
    fn a_change_is_asked_about_and_done_only_as_shown() {
        let mut b = bench("asked");
        b.brave(false);
        b.write("a.txt", "one\nTWO\n");
        let a = json!({ "message": "Second", "files": ["a.txt"] });
        let rx = b.send("vcs_commit", a.clone());
        let rows = b.asked();
        let row = |l: &str| rows.iter().find(|r| r.0 == l).map(|r| r.1.as_str());
        assert_eq!(row("Branch"), Some("main"));
        assert_eq!(row("Files"), Some("modified a.txt"));
        assert_eq!(row("Message"), Some("Second"));
        // Canceled: nothing's done.
        b.choose(1);
        assert!(b.answer(&rx).1);
        assert_eq!(b.subject("HEAD"), "First");
        // Another branch checked out while it's asked: nothing either.
        let rx = b.send("vcs_commit", a.clone());
        b.asked();
        g(&b.dir, &["switch", "-qc", "other"]);
        b.choose(0);
        let (t, err) = b.answer(&rx);
        assert!(err && t.contains("changed while"), "{t}");
        assert_eq!(b.subject("HEAD"), "First");
        let rx = b.send("vcs_commit", a);
        b.asked();
        b.choose(0);
        assert!(!b.answer(&rx).1);
        assert_eq!(b.subject("HEAD"), "Second");
        // Safe Mode: held.
        b.wb.enter_safe_mode(&mut b.tree, false);
        b.send("vcs_log", json!({}));
        assert_eq!(b.wb.safe.held.len(), 1);
    }

    #[test]
    fn commits_and_history() {
        let mut b = bench("history");
        b.write("a.txt", "one\nTWO\n");
        b.write("new.txt", "new\n");
        assert!(b.ok("vcs_diff", json!({})).contains("+TWO"));
        b.ok(
            "vcs_commit",
            json!({ "message": "Second", "files": ["a.txt", "new.txt"] }),
        );
        b.ok(
            "vcs_commit",
            json!({ "message": "Second, better", "amend": true }),
        );
        let log = b.json("vcs_log", json!({}));
        assert_eq!(log[0]["message"], "Second, better");
        assert_eq!(log.as_array().unwrap().len(), 2);
        for (a, n) in [
            (json!({ "path": "new.txt" }), 1),
            (json!({ "path": "a.txt" }), 2),
            (json!({ "without": "origin/main" }), 1),
            (json!({ "text": "first" }), 1),
            (json!({ "text": "first", "without": "origin/main" }), 0),
            (json!({ "author": "nobody" }), 0),
            (json!({ "since": "2001-01-01", "limit": 1 }), 1),
            (json!({ "until": "2001-01-01" }), 0),
            (json!({ "branch": "origin/main" }), 1),
            (json!({ "allBranches": true }), 2),
        ] {
            let found = b.json("vcs_log", a.clone());
            assert_eq!(found.as_array().unwrap().len(), n, "{a}");
        }
        assert!(b.ok("vcs_show_commit", json!({})).contains("+TWO"));
        let one = b.json("vcs_show_commit", json!({ "filesOnly": true }));
        assert_eq!(one["files"].as_array().unwrap().len(), 2);
        let d = b.ok(
            "vcs_diff",
            json!({ "from": "origin/main", "to": "main", "path": "a.txt" }),
        );
        assert!(d.contains("-two") && !d.contains("new"), "{d}");
        let at = json!({ "file": "a.txt", "revision": "origin/main" });
        assert_eq!(b.ok("vcs_file_at_revision", at), "one\ntwo\n");
        let blame = b.ok("vcs_annotate", json!({ "file": "a.txt", "startLine": 2 }));
        assert!(blame.contains("TWO") && !blame.contains("one"), "{blame}");
        // The staging area, and rolling back.
        b.write("a.txt", "three\n");
        b.write("new.txt", "newer\n");
        b.ok("vcs_stage", json!({ "files": ["a.txt", "new.txt"] }));
        b.ok(
            "vcs_stage",
            json!({ "files": ["new.txt"], "unstage": true }),
        );
        let status = b.ok("git_status", json!({}));
        assert!(status.contains("staged (modified): a.txt"), "{status}");
        assert!(!status.contains("staged (modified): new.txt"), "{status}");
        b.ok("vcs_commit", json!({ "message": "Third", "staged": true }));
        b.ok("vcs_rollback", json!({ "files": ["new.txt"] }));
        assert_eq!(b.read("new.txt"), "new\n");
        assert_eq!(g(&b.dir, &["status", "--porcelain"]), "");
        // What isn't a name or a file of the project.
        b.fails("vcs_diff", json!({ "from": "--output=x" }), "can't be");
        b.fails(
            "vcs_annotate",
            json!({ "file": "../up.git/HEAD" }),
            "isn't in the project",
        );
        b.fails(
            "vcs_rollback",
            json!({ "files": ["a.txt"] }),
            "hasn't changed",
        );
        let odd = json!({ "message": "M", "amend": true, "author": "-x" });
        b.fails("vcs_commit", odd, "can't be");
        // Rewriting.
        b.ok(
            "vcs_rewrite_commits",
            json!({ "action": "reword", "commits": ["HEAD"], "message": "3rd" }),
        );
        assert_eq!(b.subject("HEAD"), "3rd");
        b.ok(
            "vcs_apply_commits",
            json!({ "action": "revert", "commits": ["HEAD"] }),
        );
        assert_eq!(b.read("a.txt"), "one\nTWO\n");
        b.ok(
            "vcs_rewrite_commits",
            json!({ "action": "drop", "commits": ["HEAD"] }),
        );
        assert_eq!(b.subject("HEAD"), "3rd");
        let two = json!({ "action": "squash", "commits": ["HEAD", "HEAD~1"], "message": "Both" });
        b.ok("vcs_rewrite_commits", two);
        assert_eq!(b.subject("HEAD~1"), "First");
        b.ok(
            "vcs_reset",
            json!({ "commit": "origin/main", "mode": "hard" }),
        );
        assert_eq!(b.read("a.txt"), "one\ntwo\n");
    }

    #[test]
    fn branches_and_conflicts() {
        let mut b = bench("branches");
        b.ok("vcs_branch", json!({ "action": "create", "name": "feat" }));
        b.write("a.txt", "one\nfeat\n");
        b.ok(
            "vcs_commit",
            json!({ "message": "Feat", "files": ["a.txt"] }),
        );
        b.ok("vcs_checkout", json!({ "target": "main" }));
        b.write("a.txt", "one\nmain\n");
        b.fails("vcs_checkout", json!({ "target": "feat" }), "");
        b.ok(
            "vcs_commit",
            json!({ "message": "Main", "files": ["a.txt"] }),
        );
        b.fails("vcs_merge", json!({ "from": "feat" }), "vcs_conflicts");
        assert_eq!(
            b.json("vcs_branches", json!({}))["stoppedOperation"],
            "merge"
        );
        // Read now, not what the IDE last knew.
        let status = b.ok("git_status", json!({}));
        assert!(
            status.contains("On branch main\nStopped part way: merge")
                && status.contains("conflicted: a.txt"),
            "{status}"
        );
        let c = b.json("vcs_conflicts", json!({}));
        assert_eq!(c["files"][0]["file"], "a.txt");
        let c = b.json("vcs_conflicts", json!({ "file": "a.txt" }));
        assert_eq!(c["theirs"], "one\nfeat\n");
        let disk = json!({ "files": ["a.txt"], "resolution": "as_on_disk" });
        b.fails("vcs_resolve_conflict", disk.clone(), "markers");
        b.fails(
            "vcs_operation",
            json!({ "action": "continue" }),
            "Still in conflict",
        );
        b.write("a.txt", "one\nboth\n");
        b.ok("vcs_resolve_conflict", disk);
        b.ok("vcs_operation", json!({ "action": "continue" }));
        assert_eq!(g(&b.dir, &["rev-list", "--count", "--merges", "HEAD"]), "1");
        // Given up, and a side taken whole.
        b.ok("vcs_reset", json!({ "commit": "HEAD~1", "mode": "hard" }));
        b.fails("vcs_rebase", json!({ "onto": "feat" }), "vcs_conflicts");
        b.ok("vcs_operation", json!({ "action": "abort" }));
        assert_eq!(b.subject("HEAD"), "Main");
        b.fails(
            "vcs_apply_commits",
            json!({ "action": "cherry_pick", "commits": ["feat"] }),
            "vcs_conflicts",
        );
        b.ok(
            "vcs_resolve_conflict",
            json!({ "files": ["a.txt"], "resolution": "theirs" }),
        );
        b.ok("vcs_operation", json!({ "action": "continue" }));
        assert_eq!(b.read("a.txt"), "one\nfeat\n");
        // Names, tags, and a commit on no branch.
        b.ok(
            "vcs_branch",
            json!({ "action": "rename", "name": "feat", "newName": "done" }),
        );
        b.ok(
            "vcs_tag",
            json!({ "action": "create", "name": "v1", "commit": "done" }),
        );
        b.ok("vcs_tag", json!({ "action": "push", "name": "v1" }));
        assert!(g(&b.base.join("up.git"), &["tag"]).contains("v1"));
        b.ok("vcs_checkout", json!({ "target": "v1" }));
        assert_eq!(b.json("vcs_branches", json!({}))["current"], Value::Null);
        b.ok("vcs_tag", json!({ "action": "delete", "name": "v1" }));
        b.ok("vcs_checkout", json!({ "target": "main" }));
        b.ok("vcs_branch", json!({ "action": "delete", "name": "done" }));
        let left = b.json("vcs_branches", json!({}));
        assert!(!left.to_string().contains("done"), "{left}");
    }

    #[test]
    fn the_server_and_changes_put_aside() {
        let mut b = bench("server");
        // Someone else pushes.
        g(&b.base, &["clone", "-q", "up.git", "other"]);
        let other = b.base.join("other");
        std::fs::write(other.join("b.txt"), "b\n").unwrap();
        g(&other, &["add", "."]);
        let who = [
            "-c",
            "user.name=O",
            "-c",
            "user.email=o@o",
            "-c",
            "commit.gpgsign=false",
        ];
        g(&other, &[&who[..], &["commit", "-qm", "Theirs"]].concat());
        g(&other, &["push", "-q", "origin", "main", "main:extra"]);
        b.ok("vcs_fetch", json!({}));
        let all = b.json("vcs_branches", json!({}));
        let main = all["branches"].as_array().unwrap().iter();
        let main = main.clone().find(|r| r["name"] == "main").unwrap().clone();
        assert_eq!(main["behind"], 1);
        assert!(
            b.ok("vcs_update", json!({ "method": "rebase" }))
                .contains("Theirs")
        );
        assert_eq!(b.read("b.txt"), "b\n");
        assert!(b.ok("vcs_update", json!({})).contains("up to date"));
        b.ok(
            "vcs_branch",
            json!({ "action": "delete_on_server", "name": "origin/extra" }),
        );
        assert!(!g(&b.base.join("up.git"), &["branch"]).contains("extra"));
        // Stash and shelf.
        b.write("a.txt", "mine\n");
        b.ok(
            "vcs_stash",
            json!({ "action": "save", "message": "Put by" }),
        );
        assert_eq!(b.read("a.txt"), "one\ntwo\n");
        assert!(b.ok("vcs_stashes", json!({})).contains("Put by"));
        b.ok("vcs_stash", json!({ "action": "pop" }));
        b.write("b.txt", "mine too\n");
        let some =
            json!({ "action": "save", "shelf": true, "files": ["a.txt"], "message": "Some" });
        b.ok("vcs_stash", some);
        assert_eq!(
            (b.read("a.txt"), b.read("b.txt")),
            ("one\ntwo\n".into(), "mine too\n".into())
        );
        let shelves = b.json("vcs_stashes", json!({}));
        let name = shelves["shelves"][0]["name"].clone();
        b.ok(
            "vcs_stash",
            json!({ "action": "apply", "shelf": true, "name": name }),
        );
        assert_eq!(b.read("a.txt"), "mine\n");
        b.ok("vcs_stash", json!({ "action": "drop", "shelf": true }));
        b.fails(
            "vcs_stash",
            json!({ "action": "drop", "shelf": true }),
            "No such shelf",
        );
        // Worktrees and remotes.
        b.ok(
            "vcs_worktree",
            json!({ "action": "add", "folder": "../tree", "branch": "wt" }),
        );
        assert!(b.base.join("tree/a.txt").exists());
        assert!(b.ok("vcs_worktrees", json!({})).contains("wt"));
        b.ok(
            "vcs_worktree",
            json!({ "action": "remove", "folder": "../tree" }),
        );
        assert!(!b.base.join("tree").exists());
        b.ok(
            "vcs_remote",
            json!({ "action": "add", "name": "two", "url": "../other" }),
        );
        assert!(b.ok("get_repositories", json!({})).contains("two ../other"));
        b.ok("vcs_remote", json!({ "action": "remove", "name": "two" }));
    }

    #[test]
    fn a_folder_becomes_a_repository() {
        let base = std::env::temp_dir().join(format!("oxide-vcs-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("plain")).unwrap();
        let base = base.canonicalize().unwrap();
        let dir = base.join("plain");
        let mut b = open(base, dir);
        b.fails("vcs_log", json!({}), "vcs_init");
        b.ok("vcs_init", json!({}));
        assert!(b.dir.join(".git").is_dir());
    }

    /// The current change, in a system that has one.
    #[test]
    fn the_current_change() {
        let mut b = bench("change");
        assert!(b.json("get_repositories", json!({}))[0]["change"].is_null());
        b.fails("vcs_change", json!({ "action": "new" }), "doesn't do that");
        let told = git::tests::told(&b.dir);
        *told.change.lock().unwrap() = Some(oxide_vcs::Change {
            id: "c1".into(),
            ..Default::default()
        });
        told.files
            .lock()
            .unwrap()
            .push(("a.txt", StatusKind::Modified));
        b.wb.git.set_for_tests(Some(told.clone()));
        let ok = |b: &mut Bench, a: Value| b.ok("vcs_change", a);
        b.fails("vcs_change", json!({ "action": "describe" }), "description");
        b.fails(
            "vcs_change",
            json!({ "action": "squash" }),
            "before this one",
        );
        b.fails("vcs_change", json!({ "action": "undo" }), "no action");
        ok(
            &mut b,
            json!({ "action": "describe", "description": "One" }),
        );
        assert!(
            b.ok("git_status", json!({}))
                .contains("Current change c1: One")
        );
        let said = ok(&mut b, json!({ "action": "new" }));
        assert!(said.contains("c1+"), "{said}");
        let all = b.json("get_repositories", json!({}));
        assert_eq!(all[0]["change"]["on"], json!(["c1"]));
        b.fails("vcs_change", json!({ "action": "squash" }), "no changes");
        told.files
            .lock()
            .unwrap()
            .push(("a.txt", StatusKind::Modified));
        ok(&mut b, json!({ "action": "squash", "files": ["a.txt"] }));
        ok(&mut b, json!({ "action": "squash", "description": "Both" }));
        let steps = told.steps.lock().unwrap().clone();
        assert_eq!(
            steps[steps.len() - 2..],
            [
                "squash Some(\"a.txt and 0 partly\") \"One\"",
                "squash None \"Both\""
            ]
        );
    }

    /// Any change rewritten, in a system that can.
    /// Conflicts kept in a change, settled there.
    #[test]
    fn a_changes_conflicts_are_settled() {
        let mut b = bench("kept");
        let told = git::tests::told(&b.dir);
        *told.change.lock().unwrap() = Some(oxide_vcs::Change {
            id: "r4".into(),
            ..Default::default()
        });
        *told.kept.lock().unwrap() = Some(vec!["a.txt", "bin"]);
        b.wb.git.set_for_tests(Some(told.clone()));
        let of = json!({ "change": "r2" });
        let c = b.json("vcs_conflicts", of.clone());
        assert_eq!(c["what"], "Conflicts in r2");
        assert_eq!(c["files"][0]["file"], "a.txt");
        assert_eq!(c["files"][0]["from"]["ours"], "\u{201c}One\u{201d}");
        assert_eq!(b.json("vcs_conflicts", json!({}))["files"], json!([]));
        let one = json!({ "change": "r2", "file": "a.txt" });
        let c = b.json("vcs_conflicts", one);
        assert_eq!((&c["base"], &c["theirs"]), (&json!("b\n"), &json!("two\n")));
        assert_eq!(c["from"]["theirs"], "\u{201c}Two\u{201d}");

        let mut settle = |more: Value, fails: Option<&str>| -> String {
            let mut a = json!({ "change": "r2", "files": ["a.txt"] });
            a.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            match fails {
                Some(with) => {
                    b.fails("vcs_resolve_conflict", a, with);
                    String::new()
                }
                None => b.ok("vcs_resolve_conflict", a),
            }
        };
        settle(json!({}), Some("Say how"));
        settle(json!({ "resolution": "as_on_disk" }), Some("on disk"));
        settle(json!({ "text": "<<<<<<< x\n" }), Some("markers"));
        settle(
            json!({ "text": "x", "files": ["a.txt", "bin"] }),
            Some("one file"),
        );
        settle(
            json!({ "text": "x", "files": ["b.txt"] }),
            Some("isn't in conflict"),
        );
        settle(
            json!({ "text": "x", "change": "r1" }),
            Some("can't be rewritten"),
        );
        let left = settle(json!({ "text": "both\n" }), None);
        assert!(left.contains("1 file still"), "{left}");
        let left = settle(json!({ "resolution": "theirs", "files": ["bin"] }), None);
        assert!(left.contains("Every conflict is resolved."), "{left}");
        let steps = told.steps.lock().unwrap().clone();
        let want = [
            "settle a.txt of r2: \"both\\n\"",
            "settle bin of r2: Theirs",
        ];
        assert_eq!(steps, want);
        // Nothing stops, so there's nothing to go on with.
        let tools = &b.json("get_repositories", json!({}))[0]["tools"];
        let has = |name: &str| tools.as_array().unwrap().contains(&json!(name));
        assert!(has("vcs_conflicts") && !has("vcs_operation"), "{tools}");
    }

    #[test]
    fn operations_are_listed_and_undone() {
        let mut b = bench("operations");
        let told = git::tests::told(&b.dir);
        *told.recorded.lock().unwrap() = Some(Vec::new());
        for what in ["init", "fetch", "describe"] {
            told.record(what, false);
        }
        b.wb.git.set_for_tests(Some(told.clone()));
        let done = |told: &git::tests::Told| told.steps.lock().unwrap().pop();
        let all = b.json("vcs_operations", json!({ "limit": 2 }));
        assert_eq!(all[0]["id"], "o3");
        assert_eq!(all[1]["command"], "told fetch");
        assert_eq!(all.as_array().unwrap().len(), 2);
        b.fails("vcs_undo", json!({ "operation": "o2" }), "`later`");
        b.fails(
            "vcs_undo",
            json!({ "operation": "o1", "later": true }),
            "no repository",
        );
        b.fails("vcs_undo", json!({ "operation": "x" }), "No operation x");
        // Those that stay aren't undone, nor in the way.
        told.recorded.lock().unwrap().as_mut().unwrap()[0].stays = true;
        b.fails(
            "vcs_undo",
            json!({ "operation": "o3" }),
            "That can't be undone",
        );
        told.recorded.lock().unwrap().as_mut().unwrap()[0].stays = false;
        assert_eq!(done(&told), None);
        b.ok("vcs_undo", json!({}));
        assert_eq!(done(&told).unwrap(), "undo o3 false");
        b.ok("vcs_undo", json!({ "operation": "o2", "later": true }));
        assert_eq!(done(&told).unwrap(), "undo o2 true");

        let remove = json!({ "action": "remove", "name": "mine" });
        b.fails("vcs_remote", remove.clone(), "doesn't do that here");
        let on = std::sync::atomic::Ordering::Relaxed;
        told.hosted.store(true, on);
        let add = json!({ "action": "add", "name": "two", "url": "u" });
        b.ok("vcs_remote", add);
        assert_eq!(done(&told).unwrap(), "add remote two u");
        b.ok("vcs_remote", remove);
        assert_eq!(done(&told).unwrap(), "remove remote mine");
    }

    #[test]
    fn changes_are_rewritten() {
        let mut b = bench("rewriting");
        let told = git::tests::told(&b.dir);
        *told.change.lock().unwrap() = Some(oxide_vcs::Change {
            id: "r4".into(),
            ..Default::default()
        });
        b.wb.git.set_for_tests(Some(told.clone()));
        let done = |told: &git::tests::Told| told.steps.lock().unwrap().pop().unwrap();
        let mut does = |name: &str, a: Value, step: &str| {
            b.ok(name, a);
            assert_eq!(done(&told), step);
        };
        does(
            "vcs_change",
            json!({ "action": "edit", "change": "r2" }),
            "edit r2",
        );
        does(
            "vcs_change",
            json!({ "action": "new", "on": ["r3", "r1"] }),
            "new on r3 r1",
        );
        does(
            "vcs_rebase",
            json!({ "onto": "r1" }),
            "rebase r4 Line On(\"r1\")",
        );
        does(
            "vcs_rebase",
            json!({ "onto": "r1", "commits": ["r3"], "withLater": true, "place": "after" }),
            "rebase r3 WithLater After(\"r1\")",
        );
        does(
            "vcs_apply_commits",
            json!({ "action": "cherry_pick", "commits": ["r1"] }),
            "duplicate r1 Before(\"r4\")",
        );
        does(
            "vcs_apply_commits",
            json!({ "action": "revert", "commits": ["r1"] }),
            "reverse r1",
        );
        does(
            "vcs_rewrite_commits",
            json!({ "action": "reword", "commits": ["r2"], "message": "Two" }),
            "reword r2 \"Two\"",
        );
        does(
            "vcs_rewrite_commits",
            json!({ "action": "squash", "commits": ["r3", "r2", "r4"], "message": "All" }),
            "squash r3 r4 into r2 \"All\"",
        );
        does(
            "vcs_rewrite_commits",
            json!({ "action": "drop", "commits": ["r3"] }),
            "drop r3",
        );
        b.fails(
            "vcs_rewrite_commits",
            json!({ "action": "drop", "commits": ["r1"] }),
            "can't be rewritten",
        );
        b.fails(
            "vcs_rebase",
            json!({ "onto": "r3", "place": "under" }),
            "No place",
        );
        let log = b.json("vcs_log", json!({ "allBranches": true }));
        assert_eq!(log[0]["change"]["current"], true);
        assert_eq!(log[3]["change"]["canBeRewritten"], false);
    }

    /// Locks, in a system that has them.
    #[test]
    fn locks_are_taken_and_listed() {
        let mut b = bench("locks");
        let told = git::tests::told(&b.dir);
        *told.locked.lock().unwrap() = Some(Vec::new());
        b.wb.git.set_for_tests(Some(told));
        b.ok("vcs_lock", json!({ "files": ["a.txt"] }));
        let all = b.json("vcs_locks", json!({}));
        assert_eq!(
            (&all[0]["file"], &all[0]["by"]),
            (&json!("a.txt"), &json!("you"))
        );
        b.ok("vcs_lock", json!({ "files": ["a.txt"], "unlock": true }));
        assert_eq!(b.json("vcs_locks", json!({})), json!([]));
    }
}
