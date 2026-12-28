//! What the Branches popup's items do (D-319), as OpenIDEA's (its
//! `ide-vcs` `write.rs`, `manage.rs`, `ops.rs`), through the user's `git`
//! (ADR 0007). Each is quick but runs `git`: off the UI thread.

use std::path::{Path, PathBuf};

use crate::cli::git;
use oxide_vcs::{Checkout, DeletedBranch, Operation, UpdateMethod, Updated, local_name};

fn local_exists(root: &Path, name: &str) -> bool {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .is_ok()
}

/// The files git says a checkout would overwrite, from its error.
fn overwritten(err: &str) -> Option<Vec<String>> {
    let at = err.find("would be overwritten by checkout")?;
    let files = err[at..]
        .lines()
        .skip(1)
        .take_while(|l| l.starts_with('\t') || l.starts_with("  "))
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    Some(files)
}

/// `git switch` with `args`, its "would be overwritten" failure as such.
fn switch(root: &Path, args: &[&str]) -> Result<Checkout, String> {
    let mut a = vec!["switch"];
    a.extend_from_slice(args);
    match git(root, &a) {
        Ok(_) => Ok(Checkout::Done),
        Err(e) => match overwritten(&e) {
            Some(files) => Ok(Checkout::WouldOverwrite(files)),
            None => Err(e),
        },
    }
}

/// Check out a local branch, a remote one (as OpenIDEA's: a new tracking
/// branch, or the local one reset to it when it isn't ahead), or a tag or
/// revision (detached). `force` discards local changes in the way.
pub fn checkout(
    root: &Path,
    name: &str,
    remote: bool,
    detach: bool,
    force: bool,
) -> Result<Checkout, String> {
    let discard: &[&str] = if force { &["--discard-changes"] } else { &[] };
    if detach {
        let mut a = vec!["--detach", name];
        a.extend_from_slice(discard);
        return switch(root, &a);
    }
    if !remote {
        let mut a = vec![name];
        a.extend_from_slice(discard);
        return switch(root, &a);
    }
    let local = local_name(name);
    if !local_exists(root, local) {
        let mut a = vec!["-c", local, "--track", name];
        a.extend_from_slice(discard);
        return switch(root, &a);
    }
    // A local branch of that name: tracking something else, ahead, or
    // safe to reset to the remote one.
    let upstream = git(
        root,
        &[
            "rev-parse",
            "--abbrev-ref",
            &format!("{local}@{{upstream}}"),
        ],
    )
    .ok();
    if upstream.as_deref().is_some_and(|u| u.trim() != name) {
        return Ok(Checkout::TracksOther {
            local: local.to_string(),
        });
    }
    let ahead = git(
        root,
        &[
            "rev-list",
            "--count",
            &format!("{name}..refs/heads/{local}"),
        ],
    )?;
    if ahead.trim() != "0" {
        return Ok(Checkout::LocalAhead {
            local: local.to_string(),
        });
    }
    let mut a = vec!["-C", local, "--track", name];
    a.extend_from_slice(discard);
    switch(root, &a)
}

/// Check out `remote_branch`'s local one, reset to it: the commits only the
/// local one has are dropped.
pub(crate) fn checkout_dropping_local(
    root: &Path,
    remote_branch: &str,
) -> Result<Checkout, String> {
    let local = local_name(remote_branch);
    switch(root, &["-C", local, "--track", remote_branch])
}

/// Smart Checkout: stash local changes, check out, put them back.
pub fn smart_checkout(
    root: &Path,
    name: &str,
    remote: bool,
    detach: bool,
) -> Result<Checkout, String> {
    git(
        root,
        &[
            "stash",
            "push",
            "-q",
            "-m",
            &format!("Uncommitted changes before checkout of {name}"),
        ],
    )?;
    let r = checkout(root, name, remote, detach, false);
    unstash(root)?;
    r
}

/// `git stash pop`, the index too where it can.
fn unstash(root: &Path) -> Result<(), String> {
    git(root, &["stash", "pop", "-q", "--index"])
        .or_else(|_| git(root, &["stash", "pop", "-q"]))
        .map(|_| ())
}

/// Whether the working tree has changes (tracked files).
fn dirty(root: &Path) -> bool {
    git(root, &["status", "--porcelain", "--untracked-files=no"])
        .is_ok_and(|s| !s.trim().is_empty())
}

/// Run `op` with local changes stashed around it (`why` names the stash),
/// as OpenIDEA's "Local changes saved before …".
fn preserving<T>(
    root: &Path,
    why: &str,
    op: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let saved = dirty(root) && git(root, &["stash", "push", "-q", "-m", why]).is_ok();
    let r = op();
    // Stopped on conflicts: the changes stay stashed until it's resolved.
    if saved && operation_stopped(root).is_none() {
        unstash(root)?;
    }
    r
}

/// The operation stopped part way (on conflicts, or to edit), if any.
fn operation_stopped(root: &Path) -> Option<Operation> {
    let dir = git(root, &["rev-parse", "--git-dir"]).ok()?;
    let dir = root.join(dir.trim());
    let has = |f: &str| dir.join(f).exists();
    if has("rebase-merge") || has("rebase-apply") {
        Some(Operation::Rebase)
    } else if has("MERGE_HEAD") {
        Some(Operation::Merge)
    } else if has("CHERRY_PICK_HEAD") {
        Some(Operation::CherryPick)
    } else if has("REVERT_HEAD") {
        Some(Operation::Revert)
    } else {
        None
    }
}

/// A branch's ref, spelled so a tag of the same name isn't taken.
fn branch_ref(name: &str, remote: bool) -> String {
    if remote {
        format!("refs/remotes/{name}")
    } else {
        format!("refs/heads/{name}")
    }
}

/// Rebase the current branch onto `onto` (a local or remote branch).
pub fn rebase_onto(root: &Path, onto: &str, remote: bool) -> Result<String, String> {
    preserving(root, "Local changes saved before rebase", || {
        git(root, &["rebase", &branch_ref(onto, remote)])
    })
}

/// Check out local branch `name`, then rebase it onto the remote branch
/// `onto`.
pub fn switch_and_rebase(root: &Path, name: &str, onto: &str) -> Result<String, String> {
    git(root, &["switch", name])?;
    rebase_onto(root, onto, true)
}

/// Merge `from` into the current branch.
pub fn merge(root: &Path, from: &str, remote: bool) -> Result<String, String> {
    preserving(root, "Local changes saved before merge", || {
        git(root, &["merge", "--no-edit", &branch_ref(from, remote)])
    })
}

/// Check out `name`, then rebase it onto `onto` (the branch that was
/// current).
pub fn checkout_and_rebase(
    root: &Path,
    name: &str,
    remote: bool,
    onto: &str,
) -> Result<String, String> {
    preserving(
        root,
        "Local changes saved before rebase",
        || match checkout(root, name, remote, false, false)? {
            Checkout::Done => git(root, &["rebase", &branch_ref(onto, false)]),
            other => Err(format!("Couldn't check out {name}: {other:?}")),
        },
    )
}

/// Pull `remote_branch` (`origin/feat/x`) into the current branch.
pub fn pull_from(root: &Path, remote_branch: &str, rebase: bool) -> Result<String, String> {
    let (remote, branch) = remote_branch.split_once('/').ok_or("not a remote branch")?;
    preserving(root, "Local changes saved before update", || {
        git(
            root,
            &[
                "pull",
                if rebase { "--rebase" } else { "--no-rebase" },
                remote,
                branch,
            ],
        )
    })
}

/// The Pull dialog (S15): `branch` of `remote` into the current branch,
/// with the options chosen (`--rebase`, `--ff-only`, `--no-ff`,
/// `--squash`, `--no-commit`, `--no-verify`); local changes saved around
/// it. A merge's message is git's own (no editor).
pub fn pull_with(
    root: &Path,
    remote: &str,
    branch: &str,
    flags: &[String],
) -> Result<String, String> {
    let mut a: Vec<&str> = vec!["-c", "core.editor=true", "pull"];
    if !flags.iter().any(|f| f == "--rebase") {
        a.push("--no-rebase");
        a.push("--no-edit");
    }
    a.extend(flags.iter().map(String::as_str));
    a.extend(["--", remote, branch]);
    preserving(root, "Local changes saved before update", || git(root, &a))
}

/// The Merge dialog (S15): `rev` (a branch, local or `origin/x`, or a
/// tag) into the current branch with the options chosen (`--no-ff`,
/// `--ff-only`, `--squash`, `--no-commit`, `--no-verify`,
/// `--allow-unrelated-histories`), and `message` as the merge commit's
/// (`-m`) when given.
pub fn merge_with(
    root: &Path,
    rev: &str,
    flags: &[String],
    message: Option<&str>,
) -> Result<String, String> {
    let mut a: Vec<&str> = vec!["-c", "core.editor=true", "merge"];
    a.extend(flags.iter().map(String::as_str));
    match message {
        Some(m) => a.extend(["-m", m]),
        None => a.push("--no-edit"),
    }
    a.push(rev);
    preserving(root, "Local changes saved before merge", || git(root, &a))
}

/// The Rebase dialog (S15): the current branch (or `branch`) onto
/// `upstream` (`None` with `--root`), or with `onto` its commits after
/// `upstream` onto `onto` (`--onto`), with the options chosen
/// (`--rebase-merges`, `--keep-empty`, `--root`, `--update-refs`,
/// `--autosquash`). Never interactive here: that's OxIDE's own (D-663).
pub fn rebase_with(
    root: &Path,
    upstream: Option<&str>,
    onto: Option<&str>,
    branch: Option<&str>,
    flags: &[String],
) -> Result<String, String> {
    let mut a: Vec<&str> = vec!["-c", "core.editor=true", "rebase"];
    a.extend(flags.iter().map(String::as_str));
    if let Some(o) = onto {
        a.extend(["--onto", o]);
    }
    if let Some(u) = upstream {
        a.push(u);
    }
    if let Some(b) = branch {
        a.push(b);
    }
    preserving(root, "Local changes saved before rebase", || git(root, &a))
}

/// Update Project (⌘T, S15), IntelliJ's: fetch the current branch's
/// remote, then merge or rebase onto its upstream, local changes saved
/// around it (stashed, or with `shelf_store` shelved there, as IntelliJ's
/// "Clean working tree before update"), then the submodules. What
/// arrived, for the Update Info tab.
pub fn update_project(
    root: &Path,
    method: UpdateMethod,
    shelf_store: Option<&Path>,
) -> Result<Updated, String> {
    let branch = git(root, &["symbolic-ref", "--short", "-q", "HEAD"])
        .map_err(|_| "Can't update: HEAD isn't on a branch".to_string())?;
    let upstream = git(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"],
    )
    .map_err(|_| {
        format!(
            "No tracked branch configured for branch {branch}. To make it track a remote \
             branch, push it with its upstream, or run git branch --set-upstream-to=origin/{branch} {branch}"
        )
    })?;
    if let Ok(remote) = git(root, &["config", &format!("branch.{branch}.remote")])
        && remote.trim() != "."
    {
        let mut args = vec!["fetch", "--prune"];
        args.extend(crate::fetch_tag_args());
        args.push(remote.trim());
        git(root, &args)?;
    }
    let before = git(root, &["rev-parse", "HEAD"])?;
    let op = || match method {
        UpdateMethod::Merge => git(
            root,
            &["-c", "core.editor=true", "merge", "--no-edit", &upstream],
        ),
        UpdateMethod::Rebase => git(root, &["-c", "core.editor=true", "rebase", &upstream]),
    };
    match shelf_store {
        Some(store) if dirty(root) => {
            let shelf =
                crate::shelf::shelve(root, store, "Local changes saved before update", &[])?;
            let r = op();
            // Stopped on conflicts: the shelf stays until it's resolved.
            if operation_stopped(root).is_none() {
                crate::shelf::unshelve(root, &shelf, true)?;
            }
            r?;
        }
        _ => {
            preserving(root, "Local changes saved before update", op)?;
        }
    }
    let submodules = root.join(".gitmodules").is_file();
    if submodules {
        git(root, &["submodule", "update", "--init", "--recursive"])?;
    }
    let after = git(root, &["rev-parse", "HEAD"])?;
    let (commits, files) = if before == after {
        (Vec::new(), Vec::new())
    } else {
        (
            crate::cli::log_range(root, &format!("{before}..{after}"), 1000)?,
            crate::cli::files_between(root, &before, &after)?,
        )
    };
    Ok(Updated {
        branch,
        before,
        after,
        commits,
        files,
        submodules,
    })
}

/// Files changed here, not committed, and by the upstream's commits `HEAD`
/// hasn't (S19).
pub(crate) fn incoming_conflicts(root: &Path) -> Vec<PathBuf> {
    let names = |args: &[&str]| -> Vec<String> {
        let out = git(root, args).unwrap_or_default();
        let names = out.lines().filter(|l| !l.is_empty());
        names.map(str::to_string).collect()
    };
    let incoming = names(&["diff", "--name-only", "HEAD...@{upstream}"]);
    if incoming.is_empty() {
        return Vec::new();
    }
    let mut local = names(&["diff", "--name-only", "HEAD"]);
    local.extend(names(&["diff", "--name-only", "--cached"]));
    let mut out: Vec<PathBuf> = incoming
        .into_iter()
        .filter(|f| local.contains(f))
        .map(|f| root.join(f))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Update a local branch that isn't current: fetch its remote, then
/// fast-forward it to what it tracks.
pub fn update_branch(root: &Path, name: &str) -> Result<String, String> {
    let upstream = git(
        root,
        &["rev-parse", "--abbrev-ref", &format!("{name}@{{upstream}}")],
    )
    .map_err(|_| format!("Not updated, no tracked branch: {name}"))?;
    let upstream = upstream.trim();
    if let Some((remote, _)) = upstream.split_once('/') {
        git(root, &["fetch", remote])?;
    }
    git(
        root,
        &[
            "fetch",
            ".",
            &format!("refs/remotes/{upstream}:refs/heads/{name}"),
        ],
    )
    .map_err(|_| format!("Not updated, cannot be fast-forwarded: {name}"))
}

/// A new branch `name` from `from` (a branch, tag or commit; `HEAD` when
/// empty), checked out or not; `overwrite` replaces one of that name.
pub fn new_branch(
    root: &Path,
    name: &str,
    from: &str,
    checkout: bool,
    overwrite: bool,
) -> Result<String, String> {
    let from = if from.is_empty() { "HEAD" } else { from };
    // A remote branch of another name: not tracked (pushing it mustn't go
    // there).
    let is_remote = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/remotes/{from}"),
        ],
    )
    .is_ok();
    let no_track = is_remote && local_name(from) != name;
    // Options first, then the names.
    let mut a: Vec<&str> = if checkout {
        vec!["switch"]
    } else {
        vec!["branch"]
    };
    if no_track {
        a.push("--no-track");
    }
    if checkout {
        a.extend([if overwrite { "-C" } else { "-c" }, name, from]);
    } else {
        if overwrite {
            a.push("--force");
        }
        a.extend(["--", name, from]);
    }
    git(root, &a)
}

/// Rename branch `from` to `to`, its upstream unset if asked.
pub fn rename(root: &Path, from: &str, to: &str, unset_upstream: bool) -> Result<String, String> {
    git(root, &["branch", "-m", "--", from, to])?;
    if unset_upstream {
        git(root, &["branch", "--unset-upstream", "--", to]).map_err(|e| {
            format!("Renamed branch '{from}' to '{to}', but could not unset its upstream: {e}")
        })?;
    }
    Ok(String::new())
}

/// Delete local branch `name`: merged, else forced (as IntelliJ, no
/// confirmation). Whether it was forced, and its tip (to restore it).
pub fn delete(root: &Path, name: &str) -> Result<(bool, String), String> {
    delete_branch(root, name).map(|d| (d.unmerged, d.tip))
}

/// Delete local branch `name` (forced if it isn't merged), saying what's
/// needed to restore it.
pub fn delete_branch(root: &Path, name: &str) -> Result<DeletedBranch, String> {
    let tip = git(root, &["rev-parse", &format!("refs/heads/{name}")])?
        .trim()
        .to_string();
    let upstream = git(
        root,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            &format!("{name}@{{upstream}}"),
        ],
    )
    .ok()
    .map(|u| u.trim().to_string())
    .filter(|u| !u.is_empty());
    let unmerged = match git(root, &["branch", "-d", "--", name]) {
        Ok(_) => false,
        Err(e) if e.contains("not fully merged") => {
            git(root, &["branch", "-D", "--", name])?;
            true
        }
        Err(e) => return Err(e),
    };
    Ok(DeletedBranch {
        name: name.to_string(),
        tip,
        unmerged,
        upstream,
    })
}

/// Restore a deleted branch: made again at its last commit, tracking what
/// it tracked (if that's still there).
pub fn restore_branch(root: &Path, d: &DeletedBranch) -> Result<String, String> {
    git(root, &["branch", "--", &d.name, &d.tip])?;
    if let Some(u) = &d.upstream {
        let _ = git(
            root,
            &["branch", &format!("--set-upstream-to={u}"), "--", &d.name],
        );
    }
    Ok(format!("Restored {}", d.name))
}

/// Delete branch `origin/x` on its remote (the tracking branch goes too).
pub fn delete_remote(root: &Path, remote_branch: &str) -> Result<String, String> {
    let (remote, branch) = remote_branch.split_once('/').ok_or("not a remote branch")?;
    git(root, &["push", remote, "--delete", branch])
}

/// New Tag (D-658): a lightweight tag `name` on `rev`.
pub fn new_tag(root: &Path, name: &str, rev: &str) -> Result<String, String> {
    git(root, &["tag", name, rev])
}

pub fn delete_tag(root: &Path, tag: &str) -> Result<String, String> {
    git(root, &["tag", "-d", tag])
}

pub fn push_tag(root: &Path, tag: &str, remote: &str) -> Result<String, String> {
    git(
        root,
        &["push", remote, &format!("refs/tags/{tag}:refs/tags/{tag}")],
    )
}

/// Continue, skip a commit of, or abort an operation stopped part way.
pub fn continue_op(root: &Path, op: Operation) -> Result<String, String> {
    // No editor for the commit message (`GIT_EDITOR=true` keeps git's).
    let args: &[&str] = match op {
        Operation::Rebase => &["-c", "core.editor=true", "rebase", "--continue"],
        Operation::CherryPick => &["-c", "core.editor=true", "cherry-pick", "--continue"],
        Operation::Revert => &["-c", "core.editor=true", "revert", "--continue"],
        Operation::Merge => &["-c", "core.editor=true", "commit", "--no-edit"],
        Operation::Am => &["am", "--continue"],
    };
    git(root, args)
}

pub fn skip_commit(root: &Path) -> Result<String, String> {
    git(root, &["rebase", "--skip"])
}

pub fn abort_op(root: &Path, op: Operation) -> Result<String, String> {
    git(root, &[op.word(), "--abort"])
}

/// The commits in `to` and not in `from`, newest first: one-line
/// summaries (`abc1234 Fix the lexer`), for Compare.
pub fn commits_between(root: &Path, from: &str, to: &str) -> Result<Vec<String>, String> {
    let out = git(
        root,
        &[
            "log",
            "--format=%h %s",
            "-n",
            "500",
            &format!("{from}..{to}"),
        ],
    )?;
    Ok(out.lines().map(str::to_string).collect())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn repo(name: &str) -> std::path::PathBuf {
        let base = std::env::temp_dir().join(format!("oxide-bops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("up")).unwrap();
        let up = base.join("up");
        let g = |d: &Path, a: &[&str]| git(d, a).unwrap();
        g(&up, &["init", "-q", "-b", "main"]);
        g(&up, &["config", "user.email", "a@example.com"]);
        g(&up, &["config", "user.name", "A"]);
        std::fs::write(up.join("f.txt"), "one\n").unwrap();
        g(&up, &["add", "."]);
        g(&up, &["commit", "-qm", "one"]);
        g(&up, &["branch", "feat/x"]);
        g(&base, &["clone", "-q", "up", "work"]);
        let w = base.join("work");
        g(&w, &["config", "user.email", "a@example.com"]);
        g(&w, &["config", "user.name", "A"]);
        w
    }

    fn head(w: &Path) -> String {
        git(w, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap()
    }

    /// Update Project (S15): fetched, merged or rebased, local changes
    /// stashed or shelved around it, and what arrived.
    #[test]
    fn update_project_merges_or_rebases_and_says_what_arrived() {
        let w = repo("upd");
        let up = w.parent().unwrap().join("up");
        let commit = |d: &Path, f: &str, m: &str| {
            std::fs::write(d.join(f), format!("{m}\n")).unwrap();
            git(d, &["add", "."]).unwrap();
            git(d, &["commit", "-qm", m]).unwrap();
        };
        // Up to date: nothing arrived.
        let u = update_project(&w, UpdateMethod::Merge, None).unwrap();
        assert!(u.commits.is_empty() && u.before == u.after);
        // Two upstream commits; a local one; a local change (stashed).
        commit(&up, "u1.txt", "u1");
        commit(&up, "u2.txt", "u2");
        commit(&w, "l.txt", "local");
        std::fs::write(w.join("f.txt"), "changed\n").unwrap();
        let u = update_project(&w, UpdateMethod::Rebase, None).unwrap();
        let subjects: Vec<String> = u.commits.iter().map(|c| c.summary.clone()).collect();
        assert_eq!(
            subjects,
            ["local", "u2", "u1"],
            "rebased: the local one again"
        );
        assert_eq!(git(&w, &["rev-list", "--merges", "HEAD"]).unwrap(), "");
        assert_eq!(
            std::fs::read_to_string(w.join("f.txt")).unwrap(),
            "changed\n"
        );
        // Merge, the change shelved around it.
        commit(&up, "u3.txt", "u3");
        let store = w.parent().unwrap().join("shelf");
        let u = update_project(&w, UpdateMethod::Merge, Some(&store)).unwrap();
        assert!(
            u.files
                .iter()
                .any(|f| f.path == w.join("u3.txt") && f.kind.letter() == 'A'),
            "{:?}",
            u.files
        );
        assert_eq!(
            git(&w, &["rev-list", "--merges", "--count", "HEAD"]).unwrap(),
            "1"
        );
        assert_eq!(
            std::fs::read_to_string(w.join("f.txt")).unwrap(),
            "changed\n"
        );
        assert!(
            crate::shelf::list(&store).is_empty(),
            "unshelved and removed"
        );
        // No upstream: said so.
        git(&w, &["switch", "-q", "-c", "lonely"]).unwrap();
        let e = update_project(&w, UpdateMethod::Merge, None).unwrap_err();
        assert!(
            e.starts_with("No tracked branch configured for branch lonely"),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(w.parent().unwrap());
    }

    /// Check for conflicts with the server (S19): a file changed here that
    /// the upstream's new commits change too is named; one only changed
    /// here isn't.
    #[test]
    fn server_conflicts_are_files_changed_on_both_sides() {
        let base =
            std::env::temp_dir().join(format!("oxide-server-conflicts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (orig, mine) = (base.join("orig"), base.join("mine"));
        std::fs::create_dir_all(&orig).unwrap();
        let g = |dir: &Path, a: &[&str]| git(dir, a).unwrap();
        g(&orig, &["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "T"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
        ] {
            g(&orig, &["config", k, v]);
        }
        std::fs::write(orig.join("a.txt"), "a\n").unwrap();
        std::fs::write(orig.join("b.txt"), "b\n").unwrap();
        g(&orig, &["add", "."]);
        g(&orig, &["commit", "-qm", "first"]);
        g(&base, &["clone", "-q", &orig.to_string_lossy(), "mine"]);
        std::fs::write(orig.join("a.txt"), "a from the server\n").unwrap();
        g(&orig, &["commit", "-qam", "theirs"]);
        std::fs::write(mine.join("a.txt"), "a here\n").unwrap();
        std::fs::write(mine.join("b.txt"), "b here\n").unwrap();
        g(&mine, &["fetch", "-q"]);
        assert_eq!(incoming_conflicts(&mine), [mine.join("a.txt")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The Pull, Merge and Rebase dialogs' operations (S15) with options.
    #[test]
    fn pull_merge_and_rebase_with_options() {
        let w = repo("opts");
        let up = w.parent().unwrap().join("up");
        let commit = |d: &Path, f: &str, m: &str| {
            std::fs::write(d.join(f), format!("{m}\n")).unwrap();
            git(d, &["add", "."]).unwrap();
            git(d, &["commit", "-qm", m]).unwrap();
        };
        let count = |d: &Path, r: &str| git(d, &["rev-list", "--count", r]).unwrap();
        // Upstream moves on; a local commit too: --ff-only refuses, and
        // --rebase replays the local one on top (no merge commit).
        commit(&up, "u.txt", "upstream");
        commit(&w, "l.txt", "local");
        let flags = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(pull_with(&w, "origin", "main", &flags(&["--ff-only"])).is_err());
        pull_with(&w, "origin", "main", &flags(&["--rebase"])).unwrap();
        assert_eq!(count(&w, "HEAD"), "3", "one, upstream, local");
        assert_eq!(git(&w, &["rev-list", "--merges", "HEAD"]).unwrap(), "");
        // Merge --no-ff with a message: a merge commit with it.
        git(&w, &["switch", "-q", "-c", "side"]).unwrap();
        commit(&w, "s.txt", "side");
        git(&w, &["switch", "-q", "main"]).unwrap();
        merge_with(&w, "side", &flags(&["--no-ff"]), Some("Merge side in")).unwrap();
        assert_eq!(
            git(&w, &["log", "-1", "--format=%s"]).unwrap(),
            "Merge side in"
        );
        // --squash: the changes staged, nothing committed.
        git(&w, &["switch", "-q", "-c", "sq", "HEAD~1"]).unwrap();
        commit(&w, "q.txt", "sq");
        git(&w, &["switch", "-q", "main"]).unwrap();
        let before = count(&w, "HEAD");
        merge_with(&w, "sq", &flags(&["--squash"]), None).unwrap();
        assert_eq!(count(&w, "HEAD"), before);
        assert_eq!(
            git(&w, &["diff", "--cached", "--name-only"]).unwrap(),
            "q.txt"
        );
        git(&w, &["reset", "-q", "--hard"]).unwrap();
        // Rebase another branch (sq) onto main, --onto: only its own
        // commit moves.
        rebase_with(&w, Some("side"), Some("main"), Some("sq"), &[]).unwrap();
        assert_eq!(head(&w), "sq");
        assert_eq!(
            git(&w, &["rev-parse", "HEAD~1"]).unwrap(),
            git(&w, &["rev-parse", "main"]).unwrap()
        );
        let _ = std::fs::remove_dir_all(w.parent().unwrap());
    }

    #[test]
    fn checkouts_as_openidea() {
        let w = repo("co");
        // A remote branch with no local one: a tracking branch.
        assert_eq!(
            checkout(&w, "origin/feat/x", true, false, false),
            Ok(Checkout::Done)
        );
        assert_eq!(head(&w), "feat/x");
        // A commit there: it's ahead now.
        std::fs::write(w.join("g.txt"), "g\n").unwrap();
        git(&w, &["add", "."]).unwrap();
        git(&w, &["commit", "-qm", "local"]).unwrap();
        git(&w, &["switch", "-q", "main"]).unwrap();
        assert_eq!(
            checkout(&w, "origin/feat/x", true, false, false),
            Ok(Checkout::LocalAhead {
                local: "feat/x".into()
            })
        );
        // Local changes in the way: named; Smart Checkout keeps them.
        std::fs::write(w.join("f.txt"), "changed on main\n").unwrap();
        git(&w, &["switch", "-q", "-c", "other"]).unwrap();
        git(&w, &["switch", "-q", "main"]).unwrap();
        let r = checkout(&w, "feat/x", false, false, false).unwrap();
        assert_eq!(r, Checkout::Done, "f.txt is the same there: no conflict");
        git(&w, &["switch", "-q", "main"]).unwrap();
        // A tag, detached.
        git(&w, &["tag", "v1"]).unwrap();
        assert_eq!(checkout(&w, "v1", false, true, false), Ok(Checkout::Done));
        assert_eq!(head(&w), "HEAD");
        let _ = std::fs::remove_dir_all(w.parent().unwrap());
    }

    #[test]
    fn branches_made_renamed_deleted_and_merged() {
        let w = repo("ops");
        new_branch(&w, "dev", "", true, false).unwrap();
        assert_eq!(head(&w), "dev");
        std::fs::write(w.join("d.txt"), "d\n").unwrap();
        git(&w, &["add", "."]).unwrap();
        git(&w, &["commit", "-qm", "dev work"]).unwrap();
        // From a remote branch of another name: not tracking it.
        new_branch(&w, "mine", "origin/feat/x", false, false).unwrap();
        assert!(git(&w, &["rev-parse", "--abbrev-ref", "mine@{upstream}"]).is_err());
        rename(&w, "mine", "yours", false).unwrap();
        assert!(!delete(&w, "yours").unwrap().0, "merged: -d");
        git(&w, &["switch", "-q", "main"]).unwrap();
        // dev isn't merged into main: forced, its tip given back.
        let (forced, tip) = delete(&w, "dev").unwrap();
        assert!(forced && tip.len() == 40);
        git(&w, &["branch", "dev", &tip]).unwrap();
        // Merged into main, with a local change kept around it.
        std::fs::write(w.join("f.txt"), "uncommitted\n").unwrap();
        merge(&w, "dev", false).unwrap();
        assert!(w.join("d.txt").exists());
        assert_eq!(
            std::fs::read_to_string(w.join("f.txt")).unwrap(),
            "uncommitted\n"
        );
        assert_eq!(commits_between(&w, "origin/main", "main").unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(w.parent().unwrap());
    }
}
