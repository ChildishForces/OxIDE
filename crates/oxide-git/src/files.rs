//! What a repository's own files say, read without running anything: for
//! folders that aren't trusted or open (the Home screen, Safe Mode's
//! question), and where a process would be too slow (each prompt's
//! completions). gitoxide isn't used either: opening a repository with it
//! reads its configuration.

use std::path::{Path, PathBuf};

/// The Git folder of the repository at `dir`: `.git`, or where a
/// worktree's `.git` file points.
pub fn git_dir(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let to = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?;
    Some(dir.join(to.trim()))
}

/// Whether `dir` is a repository's folder, or a worktree's.
pub fn is_root(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// The nearest folder that's a repository's, from `dir` up.
pub fn containing(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|d| is_root(d))
}

/// Where the repository at `dir` keeps what its worktrees share: its Git
/// folder, or a worktree's main one's.
fn common_dir(dir: &Path) -> Option<PathBuf> {
    let git = git_dir(dir)?;
    let common = std::fs::read_to_string(git.join("commondir"));
    Some(common.map_or(git.clone(), |c| git.join(c.trim())))
}

/// Whether it's a clone without its whole history (S15).
pub fn is_shallow(dir: &Path) -> bool {
    common_dir(dir).is_some_and(|d| d.join("shallow").exists())
}

/// The branch checked out at `dir`, from its `HEAD`: its name, or a
/// detached `HEAD`'s short hash.
pub fn branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(dir)?.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(b) => Some(b.to_string()),
        None => (head.len() >= 7).then(|| head[..7].to_string()),
    }
}

/// The branches of the repository at `dir`, its own and its remotes'
/// (`origin/main`), each sorted; a worktree's from its common folder.
pub fn branches(dir: &Path) -> (Vec<String>, Vec<String>) {
    let Some(common) = common_dir(dir) else {
        return Default::default();
    };
    let packed = std::fs::read_to_string(common.join("packed-refs")).unwrap_or_default();
    let under = |prefix: &str| {
        let base = common.join(prefix);
        let mut found = Vec::new();
        let mut folders = vec![base.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if let Ok(rel) = path.strip_prefix(&base) {
                    found.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let refs = packed.lines().filter_map(|l| l.split_once(' '));
        let refs = refs.filter_map(|(_, r)| r.strip_prefix(prefix)?.strip_prefix('/'));
        found.extend(refs.map(str::to_string));
        found.sort();
        found.dedup();
        found
    };
    let mut remote = under("refs/remotes");
    remote.retain(|r| !r.ends_with("/HEAD"));
    (under("refs/heads"), remote)
}

/// Whether the repository at `root` has a detached `HEAD`, and whether a
/// rebase is under way.
pub fn detached_and_rebasing(root: &Path) -> (bool, bool) {
    let Some(git) = git_dir(root) else {
        return (false, false);
    };
    let detached = std::fs::read_to_string(git.join("HEAD"))
        .is_ok_and(|h| !h.trim_start().starts_with("ref:"));
    let rebasing = git.join("rebase-merge").is_dir() || git.join("rebase-apply").is_dir();
    (detached, rebasing)
}

/// Is `path` the state of the repository at `root` (its `HEAD`, index or
/// refs)?
pub fn is_state(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root.join(".git")) else {
        return false;
    };
    let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
    match parts.next().as_deref() {
        Some("HEAD" | "index" | "packed-refs" | "FETCH_HEAD" | "ORIG_HEAD" | "MERGE_HEAD") => true,
        // Other tools keep refs of their own, some at every look at the
        // files: taking those for a change would never end.
        Some("refs") => matches!(
            parts.next().as_deref(),
            None | Some("heads" | "remotes" | "tags" | "stash")
        ),
        _ => false,
    }
}

/// The main working tree of the repository `root` is a linked worktree
/// of, read from the files as git writes them, running nothing (D-756).
/// Only a real one counts, and anything else is `None`:
/// - `root/.git` is a file whose `gitdir:` resolves (canonically) to
///   `<main>/.git/worktrees/<name>`, `<main>/.git` a real folder;
/// - that folder's `commondir`, if any, resolves to `<main>/.git`;
/// - its `gitdir` file (git's link back) resolves to `root/.git`, so a
///   project can't name another repository's worktree as its own.
pub fn main_worktree(root: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let dot_git = root.join(".git");
    if !std::fs::symlink_metadata(&dot_git).ok()?.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let gitdir = root.join(gitdir).canonicalize().ok()?;
    if !gitdir.is_dir() {
        return None;
    }
    let worktrees = gitdir.parent()?;
    let common = worktrees.parent()?;
    if worktrees.file_name()? != "worktrees"
        || common.file_name()? != ".git"
        || !std::fs::symlink_metadata(common).ok()?.is_dir()
    {
        return None;
    }
    if let Ok(c) = std::fs::read_to_string(gitdir.join("commondir"))
        && gitdir.join(c.trim()).canonicalize().ok()? != common
    {
        return None;
    }
    let back = std::fs::read_to_string(gitdir.join("gitdir")).ok()?;
    let back = gitdir.join(back.trim()).canonicalize().ok()?;
    if back != dot_git {
        return None;
    }
    common.parent().map(Path::to_path_buf)
}
