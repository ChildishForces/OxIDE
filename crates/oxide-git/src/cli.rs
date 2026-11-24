//! Writes and network operations through the user's `git` (ADR 0007): the
//! same binary, config, hooks, signing and credentials as the terminal.
//! `git` never prompts here (`GIT_TERMINAL_PROMPT=0`): an operation that
//! needs a password the credential helper doesn't have fails with git's
//! message instead of hanging.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{FileStatus, StatusKind};

/// Run `git args…` in `root`. `Ok` with its output (stdout then stderr)
/// if it succeeded, else `Err` with its error output.
pub fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(git_path())
        // No colour codes or pager in what we show.
        .args(["-c", "color.ui=false", "--no-pager"])
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text.trim().to_string())
    } else {
        Err(text.trim().to_string())
    }
}

/// `git args…`' standard output exactly as written (a file's text, its
/// last newline kept), or its error output.
pub(crate) fn git_raw(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(git_path())
        .args(["-c", "color.ui=false", "--no-pager"])
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}

/// The `git` to run (the settings' Path to Git executable, D-160).
static GIT: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Use `path` as `git` from now on (empty: `git` on the `PATH`).
pub fn set_git_path(path: &str) {
    if let Ok(mut g) = GIT.write() {
        *g = path.to_string();
    }
}

fn git_path() -> String {
    GIT.read()
        .ok()
        .map(|g| g.clone())
        .filter(|g| !g.trim().is_empty())
        .unwrap_or_else(|| "git".into())
}

/// Commit `paths` (changes, additions and deletions) with `message`,
/// whatever else is staged, as IntelliJ commits the files ticked. With
/// `amend`, amend the last commit instead; with `signoff`, add a
/// Signed-off-by line. Returns git's summary.
pub fn commit(
    root: &Path,
    paths: &[PathBuf],
    message: &str,
    amend: bool,
    signoff: bool,
) -> Result<String, String> {
    if paths.is_empty() && !amend {
        return Err("No files selected to commit".into());
    }
    let rels: Vec<String> = paths.iter().map(|p| rel(root, p)).collect();
    if !rels.is_empty() {
        // Tracked files (changed or deleted) with `add -u`, which doesn't
        // refuse ones under an ignored folder; new files with `add`.
        let mut ls = vec!["ls-files", "--"];
        ls.extend(rels.iter().map(String::as_str));
        let tracked: std::collections::HashSet<String> =
            git(root, &ls)?.lines().map(str::to_string).collect();
        let (old, new): (Vec<&String>, Vec<&String>) = rels
            .iter()
            .partition(|r| tracked.contains(r.as_str()) || tracked.contains(&r.replace('\\', "/")));
        if !old.is_empty() {
            let mut add = vec!["add", "-u", "--"];
            add.extend(old.iter().map(|s| s.as_str()));
            git(root, &add)?;
        }
        if !new.is_empty() {
            let mut add = vec!["add", "--"];
            add.extend(new.iter().map(|s| s.as_str()));
            git(root, &add)?;
        }
    }
    let mut args = vec!["commit", "-m", message];
    if amend {
        args.push("--amend");
    }
    if signoff {
        args.push("--signoff");
    }
    if !rels.is_empty() {
        args.push("--");
        args.extend(rels.iter().map(String::as_str));
    }
    git(root, &args)
}

/// Undo the changes to `files` (IntelliJ's Rollback): tracked files go
/// back to `HEAD` (staged changes too), added files are unstaged (the file
/// stays, untracked). Untracked files are left alone.
pub fn rollback(root: &Path, files: &[FileStatus]) -> Result<(), String> {
    let pick = |kinds: &[StatusKind]| -> Vec<String> {
        files
            .iter()
            .filter(|f| kinds.contains(&f.kind))
            .map(|f| rel(root, &f.path))
            .collect()
    };
    let tracked = pick(&[
        StatusKind::Modified,
        StatusKind::Deleted,
        StatusKind::Renamed,
        StatusKind::Conflicted,
    ]);
    if !tracked.is_empty() {
        let mut args = vec!["restore", "--source=HEAD", "--staged", "--worktree", "--"];
        args.extend(tracked.iter().map(String::as_str));
        git(root, &args)?;
    }
    let added = pick(&[StatusKind::Added]);
    if !added.is_empty() {
        let mut args = vec!["rm", "--cached", "-q", "--"];
        args.extend(added.iter().map(String::as_str));
        git(root, &args)?;
    }
    Ok(())
}

/// Push the current branch, setting its upstream to `origin` the first
/// time.
pub fn push(root: &Path) -> Result<String, String> {
    match git(root, &["push"]) {
        Err(e) if e.contains("has no upstream branch") || e.contains("--set-upstream") => {
            let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
            git(root, &["push", "--set-upstream", "origin", branch.trim()])
        }
        r => r,
    }
}

/// Update the current branch from its upstream (git's configured merge or
/// rebase).
pub fn pull(root: &Path) -> Result<String, String> {
    git(root, &["pull"])
}

pub fn fetch(root: &Path) -> Result<String, String> {
    git(root, &["fetch", "--all", "--prune"])
}

/// Switch to `branch`: a local one, or a remote one (`origin/x`) as a new
/// local branch tracking it.
pub fn checkout(root: &Path, branch: &str, remote: bool) -> Result<String, String> {
    if remote {
        let local = branch.split_once('/').map_or(branch, |(_, b)| b);
        git(root, &["switch", "--track", "-c", local, branch])
    } else {
        git(root, &["switch", branch])
    }
}

/// A new branch from `HEAD`, switched to.
pub fn new_branch(root: &Path, name: &str) -> Result<String, String> {
    git(root, &["switch", "-c", name])
}

/// The files a commit changed: (status letter, path). A merge's are what
/// it changed against its first parent, as IntelliJ shows them; the first
/// commit's, everything it added.
pub fn commit_files(root: &Path, id: &str) -> Result<Vec<(char, PathBuf)>, String> {
    let out = git(
        root,
        &[
            "diff-tree",
            "-r",
            "--root",
            "--no-commit-id",
            "--name-status",
            "--no-renames",
            "-m",
            "--first-parent",
            id,
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, root.join(p)))
        })
        .collect())
}
