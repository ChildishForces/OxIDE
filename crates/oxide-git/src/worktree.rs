//! Worktrees for coding agents (D-267): a session can run in a checkout of
//! its own, on its own branch, so its edits stay out of yours until you
//! accept them. Through the user's `git` (ADR 0007), as the rest of
//! `cli`. Each call is quick but runs `git`: keep it off the UI thread
//! where it may be slow (a big checkout).

use std::path::{Path, PathBuf};

use crate::cli::{git, git_raw};

/// An agent's worktree: where it is, its branch, and the commit it
/// started from.
#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
}

/// A file changed in a worktree: its status (`A`dded, `M`odified,
/// `D`eleted), its path in the repository, lines added and removed.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub status: char,
    pub path: PathBuf,
    pub added: usize,
    pub removed: usize,
}

/// A commit made in a worktree since it started.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitChange {
    pub id: String,
    pub summary: String,
    pub files: Vec<FileChange>,
}

/// What a worktree changed: not yet committed, and committed (newest
/// first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub uncommitted: Vec<FileChange>,
    pub commits: Vec<CommitChange>,
}

/// A worktree of the repository (D-428), as `git worktree list` tells it:
/// where, its branch (`None`: detached), its commit, and whether it's the
/// main one, locked or prunable (its folder gone).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: String,
    pub main: bool,
    pub locked: bool,
    pub prunable: bool,
    pub bare: bool,
}

/// Add a worktree at `path` with `branch` checked out, made at `from` if
/// it's a new one.
pub fn add_at(
    repo: &Path,
    path: &Path,
    branch: &str,
    from: Option<&str>,
) -> Result<String, String> {
    let path = path.to_string_lossy();
    match from {
        Some(from) => git(repo, &["worktree", "add", "-b", branch, "--", &path, from]),
        None => git(repo, &["worktree", "add", "--", &path, branch]),
    }
}

/// Remove the worktree at `path`; refused if it has changes.
pub fn remove_at(repo: &Path, path: &Path) -> Result<String, String> {
    git(repo, &["worktree", "remove", &path.to_string_lossy()])
}

/// Lock a worktree (S19): `git worktree prune` and remove leave it.
pub fn lock(repo: &Path, path: &Path) -> Result<String, String> {
    git(repo, &["worktree", "lock", &path.to_string_lossy()])
}

/// Unlock a worktree (S19).
pub fn unlock(repo: &Path, path: &Path) -> Result<String, String> {
    git(repo, &["worktree", "unlock", &path.to_string_lossy()])
}

/// Prune (S19): forget the worktrees whose folders are gone.
pub fn prune(repo: &Path) -> Result<String, String> {
    git(repo, &["worktree", "prune", "--verbose"])
}

/// Every worktree of the repository at `repo`, the main one first.
pub fn list(repo: &Path) -> Result<Vec<Listed>, String> {
    git(repo, &["worktree", "list", "--porcelain"]).map(|out| parse_list(&out))
}

/// `git worktree list --porcelain`'s stanzas.
pub fn parse_list(out: &str) -> Vec<Listed> {
    let mut all: Vec<Listed> = Vec::new();
    for stanza in out.split("\n\n") {
        let mut w = Listed::default();
        let mut any = false;
        for line in stanza.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "worktree" => {
                    w.path = PathBuf::from(value);
                    any = true;
                }
                "HEAD" => w.head = value.to_string(),
                "branch" => {
                    w.branch = Some(value.trim_start_matches("refs/heads/").to_string());
                }
                "locked" => w.locked = true,
                "prunable" => w.prunable = true,
                "bare" => w.bare = true,
                _ => {}
            }
        }
        if any {
            w.main = all.is_empty();
            all.push(w);
        }
    }
    all
}

/// The repository's top folder for a folder in it.
pub fn toplevel(dir: &Path) -> Result<PathBuf, String> {
    git(dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

/// A new worktree at `path` on a new `branch`, from the repository's
/// current commit.
pub fn add(repo: &Path, path: &Path, branch: &str) -> Result<Worktree, String> {
    let base = git(repo, &["rev-parse", "HEAD"])?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let p = path.to_string_lossy();
    git(repo, &["worktree", "add", "-b", branch, &p, &base])?;
    Ok(Worktree {
        path: path.to_path_buf(),
        branch: branch.to_string(),
        base,
    })
}

/// The worktree renamed: its branch to `branch`, then its folder to
/// `folder` beside where it is (`folder-2`… if that's taken). Git moves no
/// worktree that's locked or has submodules: its folder then stays, and
/// why comes with it. An error if the branch can't be renamed, with
/// nothing changed.
pub fn rename(
    repo: &Path,
    w: &Worktree,
    branch: &str,
    folder: &str,
) -> Result<(Worktree, Option<String>), String> {
    if branch != w.branch {
        crate::branch_ops::rename(repo, &w.branch, branch, false)?;
    }
    let mut now = Worktree {
        branch: branch.to_string(),
        ..w.clone()
    };
    if w.path.file_name().is_some_and(|n| n == folder) {
        return Ok((now, None));
    }
    // Never a folder that's there: git would move the worktree into it.
    let to = std::iter::once(w.path.with_file_name(folder))
        .chain((2..).map(|n| w.path.with_file_name(format!("{folder}-{n}"))))
        .find(|p| p.symlink_metadata().is_err())
        .expect("a free name");
    let moved = git(
        repo,
        &[
            "worktree",
            "move",
            "--",
            &w.path.to_string_lossy(),
            &to.to_string_lossy(),
        ],
    );
    Ok(match moved {
        Ok(_) => {
            now.path = to;
            (now, None)
        }
        Err(e) => (now, Some(e)),
    })
}

/// The worktree and its branch gone (its changes with them).
pub fn remove(repo: &Path, w: &Worktree) -> Result<(), String> {
    let p = w.path.to_string_lossy();
    let removed = git(repo, &["worktree", "remove", "--force", &p]);
    // Gone already (deleted by hand): forget it.
    let _ = git(repo, &["worktree", "prune"]);
    git(repo, &["branch", "-D", &w.branch])?;
    removed.map(|_| ())
}

/// `git diff --numstat`'s lines: added, removed, path (binary files count
/// nothing).
fn numstat(out: &str) -> Vec<(usize, usize, PathBuf)> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.splitn(3, '\t');
            let a = f.next()?.parse().unwrap_or(0);
            let r = f.next()?.parse().unwrap_or(0);
            Some((a, r, PathBuf::from(f.next()?)))
        })
        .collect()
}

/// `--name-status` lines: the status letter and path.
fn name_status(out: &str) -> Vec<(char, PathBuf)> {
    out.lines()
        .filter_map(|l| {
            let (s, p) = l.split_once('\t')?;
            Some((s.chars().next()?, PathBuf::from(p)))
        })
        .collect()
}

/// Files changed between `from` and `to` (a commit, or `None` for the
/// working tree), with their counts.
fn diff(dir: &Path, from: &str, to: Option<&str>) -> Result<Vec<FileChange>, String> {
    let mut args = vec!["diff", "--no-renames", "--numstat", from];
    args.extend(to);
    let counts = numstat(&git(dir, &args)?);
    args[2] = "--name-status";
    let statuses = name_status(&git(dir, &args)?);
    Ok(statuses
        .into_iter()
        .map(|(status, path)| {
            let (added, removed) = counts
                .iter()
                .find(|c| c.2 == path)
                .map_or((0, 0), |c| (c.0, c.1));
            FileChange {
                status,
                path,
                added,
                removed,
            }
        })
        .collect())
}

/// Untracked files (not ignored), each counted as all added.
fn untracked(dir: &Path) -> Result<Vec<FileChange>, String> {
    Ok(git(dir, &["ls-files", "--others", "--exclude-standard"])?
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let added = std::fs::read_to_string(dir.join(l)).map_or(0, |t| t.lines().count());
            FileChange {
                status: 'A',
                path: PathBuf::from(l),
                added,
                removed: 0,
            }
        })
        .collect())
}

/// What the worktree changed since `base`: what's not committed (against
/// its last commit, new files included), and each commit since.
pub fn changes(w: &Worktree) -> Result<Changes, String> {
    let mut uncommitted = diff(&w.path, "HEAD", None)?;
    uncommitted.extend(untracked(&w.path)?);
    let range = format!("{}..HEAD", w.base);
    let log = git(&w.path, &["log", "--format=%H%x09%s", &range])?;
    let mut commits = Vec::new();
    for line in log.lines() {
        let Some((id, summary)) = line.split_once('\t') else {
            continue;
        };
        let parent = format!("{id}^");
        commits.push(CommitChange {
            id: id.to_string(),
            summary: summary.to_string(),
            files: diff(&w.path, &parent, Some(id))?,
        });
    }
    Ok(Changes {
        uncommitted,
        commits,
    })
}

/// Every file the worktree changed since its base (committed or not, new
/// files included): what Accept brings over.
pub fn changed_since_base(w: &Worktree) -> Result<Vec<FileChange>, String> {
    let mut all = diff(&w.path, &w.base, None)?;
    all.extend(untracked(&w.path)?);
    Ok(all)
}

/// A file's text at a commit (`None`: it wasn't there).
pub fn show(dir: &Path, rev: &str, path: &Path) -> Option<String> {
    let spec = format!("{rev}:{}", path.to_string_lossy());
    git_raw(dir, &["show", &spec]).ok()
}

/// One file back as it was at the worktree's start (gone if it was new).
pub fn rollback_file(w: &Worktree, path: &Path) -> Result<(), String> {
    match show(&w.path, &w.base, path) {
        Some(_) => {
            let p = path.to_string_lossy();
            git(&w.path, &["checkout", &w.base, "--", &p]).map(|_| ())
        }
        None => std::fs::remove_file(w.path.join(path)).map_err(|e| e.to_string()),
    }
}

/// The whole worktree back to its start: commits since undone, changes and
/// new files gone.
pub fn rollback_all(w: &Worktree) -> Result<(), String> {
    git(&w.path, &["reset", "--hard", &w.base])?;
    git(&w.path, &["clean", "-fd"]).map(|_| ())
}

/// New Worktree (S15, IntelliJ's dialog): a worktree at `path` from
/// `source` (a branch, remote branch or tag), on `new_branch` made there
/// when given; else on `source` itself if it's a local branch, or at its
/// commit, detached.
pub fn add_from(
    repo: &Path,
    path: &Path,
    source: &str,
    new_branch: Option<&str>,
) -> Result<String, String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let p = path.to_string_lossy();
    let local = git(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{source}"),
        ],
    )
    .is_ok();
    match new_branch {
        Some(b) => git(repo, &["worktree", "add", "-b", b, "--", &p, source]),
        None if local => git(repo, &["worktree", "add", "--", &p, source]),
        None => git(repo, &["worktree", "add", "--detach", "--", &p, source]),
    }
}

/// The untracked files `.worktreeinclude` names (gitignore patterns: a
/// `.env`, local settings), relative, to copy into a new worktree.
pub fn included(repo: &Path) -> Vec<String> {
    if !repo.join(".worktreeinclude").is_file() {
        return Vec::new();
    }
    git_raw(
        repo,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-from=.worktreeinclude",
            "-z",
        ],
    )
    .map(|o| {
        o.split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

/// Copy `files` (relative to `repo`) into the worktree at `dest`, folders
/// made as needed. How many were copied.
pub fn copy_included(repo: &Path, dest: &Path, files: &[String]) -> Result<usize, String> {
    let mut n = 0;
    for f in files {
        let to = dest.join(f);
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::copy(repo.join(f), &to).map_err(|e| format!("Can't copy {f}: {e}"))?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    /// Lock, Unlock and Prune (S19): a locked worktree says so; one whose
    /// folder went is forgotten by Prune.
    #[test]
    fn worktrees_lock_unlock_and_prune() {
        let base = std::env::temp_dir().join(format!("oxide-wt-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("r");
        std::fs::create_dir_all(&repo).unwrap();
        use super::*;
        let g = |a: &[&str]| git(&repo, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("a"), "a").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "a"]);
        let w = base.join("w");
        g(&["worktree", "add", "-q", "-b", "side", &w.to_string_lossy()]);
        lock(&repo, &w).unwrap();
        let locked = |r: &Path| list(r).unwrap().iter().any(|l| l.locked);
        assert!(locked(&repo));
        unlock(&repo, &w).unwrap();
        assert!(!locked(&repo));
        std::fs::remove_dir_all(&w).unwrap();
        assert_eq!(list(&repo).unwrap().len(), 2, "missing, not forgotten yet");
        prune(&repo).unwrap();
        assert_eq!(list(&repo).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn new_worktrees_from_branches_tags_and_includes() {
        use super::*;

        let base = std::env::temp_dir().join(format!("oxide-wt-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("conf")).unwrap();
        let g = |a: &[&str]| git(&repo, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "T"]);
        std::fs::write(repo.join(".gitignore"), ".env\nconf/local.toml\ntarget/\n").unwrap();
        std::fs::write(repo.join(".worktreeinclude"), ".env\nconf/local.toml\n").unwrap();
        std::fs::write(repo.join("a.txt"), "a\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "one"]);
        g(&["tag", "v1"]);
        g(&["branch", "side"]);
        std::fs::write(repo.join(".env"), "KEY=1\n").unwrap();
        std::fs::write(repo.join("conf/local.toml"), "x = 1\n").unwrap();
        std::fs::create_dir_all(repo.join("target")).unwrap();
        std::fs::write(repo.join("target/big"), "").unwrap();
        // A new branch from main, with the included files copied.
        let w1 = base.join("w1");
        add_from(&repo, &w1, "main", Some("feat")).unwrap();
        let files = included(&repo);
        assert_eq!(files, [".env", "conf/local.toml"]);
        assert_eq!(copy_included(&repo, &w1, &files).unwrap(), 2);
        assert_eq!(std::fs::read_to_string(w1.join(".env")).unwrap(), "KEY=1\n");
        assert_eq!(git(&w1, &["branch", "--show-current"]).unwrap(), "feat");
        // An existing local branch; a tag, detached.
        let w2 = base.join("w2");
        add_from(&repo, &w2, "side", None).unwrap();
        assert_eq!(git(&w2, &["branch", "--show-current"]).unwrap(), "side");
        let w3 = base.join("w3");
        add_from(&repo, &w3, "v1", None).unwrap();
        assert_eq!(git(&w3, &["branch", "--show-current"]).unwrap(), "");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The main worktree first; branches without `refs/heads/`; detached,
    /// locked and prunable ones told.
    #[test]
    fn worktree_lists_are_read() {
        let out = "worktree /repo\nHEAD 1111\nbranch refs/heads/main\n\n\
                   worktree /w/a\nHEAD 2222\nbranch refs/heads/feat/x\nlocked reason\n\n\
                   worktree /w/b\nHEAD 3333\ndetached\nprunable gitdir file points to non-existent location\n";
        let l = parse_list(out);
        assert_eq!(l.len(), 3);
        assert!(l[0].main && !l[1].main);
        assert_eq!(l[0].branch.as_deref(), Some("main"));
        assert_eq!(l[1].branch.as_deref(), Some("feat/x"));
        assert!(l[1].locked);
        assert_eq!(l[2].branch, None);
        assert!(l[2].prunable);
        assert_eq!(l[2].head, "3333");
    }

    use super::*;

    /// A worktree renamed: its branch and folder both, changes kept; a
    /// folder that's taken is stepped past; a branch that exists changes
    /// nothing; a locked one keeps its folder and says why.
    #[test]
    fn a_worktree_is_renamed() {
        let dir = std::env::temp_dir().join(format!("oxide-wt-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git(&repo, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "first"]);
        let w = add(&repo, &dir.join("wt/agent-1"), "oxide/agent-1").unwrap();
        std::fs::write(w.path.join("new.txt"), "x\n").unwrap();

        assert!(rename(&repo, &w, "main", "main").is_err());
        assert!(w.path.exists());

        std::fs::create_dir_all(dir.join("wt/fix")).unwrap();
        let (r, stayed) = rename(&repo, &w, "oxide/fix", "fix").unwrap();
        assert_eq!(stayed, None);
        assert_eq!(r.path, dir.join("wt/fix-2"));
        assert!(!w.path.exists());
        assert_eq!(
            git(&r.path, &["branch", "--show-current"]).unwrap(),
            "oxide/fix"
        );
        assert_eq!(changes(&r).unwrap().uncommitted.len(), 1);

        lock(&repo, &r.path).unwrap();
        let (l, stayed) = rename(&repo, &r, "other", "other").unwrap();
        assert!(stayed.is_some());
        assert_eq!((l.path.as_path(), &*l.branch), (&*r.path, "other"));
        unlock(&repo, &r.path).unwrap();

        remove(&repo, &l).unwrap();
        assert!(!l.path.exists());
        assert!(!g(&["branch"]).contains("other"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository with one commit, a worktree from it; changes in the
    /// worktree (an edit, a new file, a commit) seen, rolled back, and the
    /// worktree removed with its branch.
    #[test]
    fn a_worktree_keeps_and_reports_its_changes() {
        let dir = std::env::temp_dir().join(format!("oxide-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git(&repo, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        std::fs::write(repo.join("a.txt"), "one\ntwo\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "first"]);
        assert_eq!(toplevel(&repo).unwrap().file_name(), repo.file_name());

        let w = add(&repo, &dir.join("wt/agent-1"), "agent/1").unwrap();
        assert!(w.path.join("a.txt").is_file());
        std::fs::write(w.path.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        std::fs::write(w.path.join("new.txt"), "x\ny\n").unwrap();
        let c = changes(&w).unwrap();
        assert_eq!(c.uncommitted.len(), 2);
        let a = c
            .uncommitted
            .iter()
            .find(|f| f.path == Path::new("a.txt"))
            .unwrap();
        assert_eq!((a.status, a.added, a.removed), ('M', 2, 1));
        let n = c
            .uncommitted
            .iter()
            .find(|f| f.path == Path::new("new.txt"))
            .unwrap();
        assert_eq!((n.status, n.added), ('A', 2));
        // Your checkout untouched.
        assert_eq!(
            std::fs::read_to_string(repo.join("a.txt")).unwrap(),
            "one\ntwo\n"
        );

        // Committed: listed as a commit, and still changed since the base.
        git(&w.path, &["add", "a.txt"]).unwrap();
        git(&w.path, &["commit", "-qm", "Edit a"]).unwrap();
        let c = changes(&w).unwrap();
        assert_eq!(c.commits.len(), 1);
        assert_eq!(c.commits[0].summary, "Edit a");
        assert_eq!(c.commits[0].files[0].path, Path::new("a.txt"));
        assert_eq!(c.uncommitted.len(), 1, "the new file only");
        assert_eq!(changed_since_base(&w).unwrap().len(), 2);
        assert_eq!(
            show(&w.path, &w.base, Path::new("a.txt")).as_deref(),
            Some("one\ntwo\n")
        );

        rollback_file(&w, Path::new("new.txt")).unwrap();
        assert!(!w.path.join("new.txt").exists());
        rollback_all(&w).unwrap();
        assert_eq!(changed_since_base(&w).unwrap(), []);

        remove(&repo, &w).unwrap();
        assert!(!w.path.exists());
        assert!(!g(&["branch"]).contains("agent/1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
