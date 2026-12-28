//! What GitHub's and GitLab's features ask of the repository itself: which
//! commit a page can show, a pull request's commits and branches, and
//! sharing a project. The servers' own side is the workbench's.

use std::path::{Path, PathBuf};

use crate::cli::git;

/// The newest commit of `HEAD`'s that's on a remote, so a page for it
/// exists; `HEAD` itself without one. `None`: no commits yet.
pub fn newest_pushed(root: &Path) -> Option<String> {
    let g = |args: &[&str]| git(root, args).ok();
    let head = g(&["rev-parse", "HEAD"])?;
    let on_a_remote = g(&["branch", "-r", "--contains", &head]);
    if on_a_remote.is_some_and(|b| !b.trim().is_empty()) {
        return Some(head);
    }
    g(&["merge-base", "HEAD", "@{upstream}"]).or(Some(head))
}

/// The remote the current branch's upstream is on.
pub fn upstream_remote(root: &Path) -> Option<String> {
    let args = [
        "rev-parse",
        "--abbrev-ref",
        "--symbolic-full-name",
        "@{upstream}",
    ];
    let upstream = git(root, &args).ok()?;
    upstream.split_once('/').map(|(r, _)| r.to_string())
}

/// Fetch pull request `number`'s head, which targets `base_ref`: the
/// commits its files are compared between, where it left its base and its
/// head. `shas` are its base's and head's as the server gave them (the
/// head's empty: whatever was fetched).
pub fn pull_request_ends(
    root: &Path,
    remote: &str,
    number: u64,
    base_ref: &str,
    shas: (&str, &str),
) -> Result<(String, String), String> {
    let head_ref = format!("+pull/{number}/head");
    git(root, &["fetch", remote, &head_ref, base_ref])?;
    let head = match shas.1 {
        "" => "FETCH_HEAD",
        sha => sha,
    };
    let base = git(root, &["merge-base", &format!("{remote}/{base_ref}"), head])
        .map(|b| b.trim().to_string())
        .unwrap_or_else(|_| shas.0.to_string());
    Ok((base, head.to_string()))
}

/// Check out pull request `number`'s `branch` (S15): fetched, and checked
/// out as a local branch tracking it (`fork`, one of a fork's: as
/// `pr/N-branch`); or, `worktree`, in a new worktree beside the repository.
/// The local branch, and the worktree.
pub fn checkout_pull_request(
    root: &Path,
    remote: &str,
    number: u64,
    branch: &str,
    fork: bool,
    worktree: bool,
) -> Result<(String, Option<PathBuf>), String> {
    let branch = if fork {
        let local = format!("pr/{number}-{branch}");
        git(
            root,
            &["fetch", remote, &format!("+pull/{number}/head:{local}")],
        )?;
        local
    } else {
        git(root, &["fetch", remote, branch])?;
        branch.to_string()
    };
    let local_ref = format!("refs/heads/{branch}");
    let local = git(root, &["show-ref", "--verify", "--quiet", &local_ref]).is_ok();
    let upstream = format!("{remote}/{branch}");
    if worktree {
        let name = root
            .file_name()
            .map_or("repo".into(), |n| n.to_string_lossy().into_owned());
        let dir = root
            .parent()
            .unwrap_or(root)
            .join(format!("{name}-pr-{number}"));
        let d = dir.to_string_lossy().into_owned();
        if local {
            git(root, &["worktree", "add", "--", &d, &branch])?;
        } else {
            git(
                root,
                &[
                    "worktree", "add", "--track", "-b", &branch, "--", &d, &upstream,
                ],
            )?;
        }
        return Ok((branch, Some(dir)));
    }
    if local {
        git(root, &["checkout", &branch])?;
        if !fork {
            let _ = git(root, &["merge", "--ff-only", &upstream]);
        }
    } else {
        git(root, &["checkout", "--track", "-b", &branch, &upstream])?;
    }
    Ok((branch, None))
}

/// `remote`'s branches as last fetched, without its name.
pub fn remote_branches(root: &Path, remote: &str) -> Vec<String> {
    let prefix = format!("refs/remotes/{remote}/");
    git(root, &["for-each-ref", "--format=%(refname)", &prefix])
        .unwrap_or_default()
        .lines()
        .filter_map(|r| r.strip_prefix(&prefix))
        .filter(|b| *b != "HEAD")
        .map(str::to_string)
        .collect()
}

/// A title and description for a pull request of `head` into `remote`'s
/// `base`, from the commits it has that the base hasn't: the first one's
/// subject, then the others', or a single one's own body.
pub fn describe_pull_request(
    root: &Path,
    remote: &str,
    base: &str,
    head: &str,
) -> (String, String) {
    let range = format!("{remote}/{base}..HEAD");
    let subjects = git(root, &["log", "--reverse", "--format=%s", &range]).unwrap_or_default();
    let mut lines = subjects.lines();
    let title = lines.next().unwrap_or(head).to_string();
    let rest: Vec<String> = lines.map(|l| format!("- {l}")).collect();
    let body = if rest.is_empty() {
        git(root, &["log", "-1", "--format=%b", &range]).unwrap_or_default()
    } else {
        rest.join("\n")
    };
    (title, body.trim().to_string())
}

/// How many commits local branch `head` has that `remote`'s `base` hasn't.
pub fn commits_ahead(root: &Path, remote: &str, base: &str, head: &str) -> Result<usize, String> {
    let range = format!("{remote}/{base}..refs/heads/{head}");
    let count = git(root, &["rev-list", "--count", &range])?;
    Ok(count.trim().parse().unwrap_or(0))
}

/// Push the current branch, `branch`, to `remote` with its upstream set,
/// unless it's there already and up to date.
pub fn ensure_pushed(root: &Path, remote: &str, branch: &str) -> Result<(), String> {
    let there = format!("refs/remotes/{remote}/{branch}");
    let theirs = git(root, &["rev-parse", "--verify", "--quiet", &there]).ok();
    let ours = git(root, &["rev-parse", "HEAD"]).ok();
    if theirs.is_some() && theirs == ours {
        return Ok(());
    }
    git(root, &["push", "--set-upstream", remote, branch]).map(drop)
}

/// Forget `remote`'s branches that are gone there.
pub fn prune(root: &Path, remote: &str) -> Result<String, String> {
    git(root, &["fetch", "--prune", remote])
}

/// Sync a fork: the original at `url` as the remote `upstream`, and the
/// current branch rebased onto its `branch`.
pub fn sync_fork(root: &Path, url: &str, branch: &str) -> Result<String, String> {
    if git(root, &["remote", "get-url", "upstream"]).is_err() {
        git(root, &["remote", "add", "upstream", url])?;
    }
    git(root, &["fetch", "upstream"])?;
    git(root, &["rebase", &format!("upstream/{branch}")])
        .map(|o| format!("Synced with upstream/{branch}\n{o}"))
}

/// Whether the repository has a commit.
pub fn has_commits(root: &Path) -> bool {
    git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok()
}

/// The files a first commit could have: all but the ignored ones, relative
/// to the repository.
pub fn files_to_share(root: &Path) -> Vec<String> {
    let args = ["ls-files", "--others", "--cached", "--exclude-standard"];
    let files = git(root, &args).unwrap_or_default();
    let files = files.lines().filter(|l| !l.is_empty());
    files.map(str::to_string).collect()
}

/// Commit `files` (relative) as they are on disk, the first commit.
pub fn first_commit(root: &Path, files: &[String], message: &str) -> Result<(), String> {
    let mut args = vec!["add", "--"];
    args.extend(files.iter().map(String::as_str));
    git(root, &args)?;
    git(root, &["commit", "-q", "-m", message]).map(drop)
}

/// Add the remote `name` at `url`, and push the current branch to it.
pub fn share(root: &Path, name: &str, url: &str) -> Result<(), String> {
    git(root, &["remote", "add", name, url])?;
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    git(root, &["push", "--set-upstream", name, branch.trim()]).map(drop)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    /// A project shared from nothing, then a pull request made ready,
    /// checked out by another clone, and its commits compared.
    #[test]
    fn shares_and_proposes() {
        let base = std::env::temp_dir().join(format!("oxide-hosting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (up, mine, other) = (base.join("up"), base.join("mine"), base.join("other"));
        std::fs::create_dir_all(&mine).unwrap();
        let g = |d: &Path, args: &[&str]| git(d, args).unwrap();
        g(&base, &["init", "-q", "--bare", "-b", "main", &folder(&up)]);
        let me = |d: &Path| {
            g(d, &["config", "user.name", "T"]);
            g(d, &["config", "user.email", "t@example.com"]);
        };
        g(&mine, &["init", "-q", "-b", "main"]);
        me(&mine);
        assert!(!has_commits(&mine) && newest_pushed(&mine).is_none());
        std::fs::write(mine.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(mine.join("a.txt"), "a\n").unwrap();
        std::fs::write(mine.join("x.log"), "x\n").unwrap();
        let files = files_to_share(&mine);
        assert_eq!(files, [".gitignore", "a.txt"]);
        first_commit(&mine, &files, "First").unwrap();
        share(&mine, "origin", &folder(&up)).unwrap();
        assert!(has_commits(&mine));
        assert_eq!(upstream_remote(&mine).as_deref(), Some("origin"));

        // Two commits on a branch: ahead of main; a page is for what's
        // pushed.
        let first = g(&mine, &["rev-parse", "HEAD"]);
        g(&mine, &["switch", "-qc", "topic", "--track"]);
        for n in ["Second", "Third"] {
            std::fs::write(mine.join("a.txt"), n).unwrap();
            g(&mine, &["commit", "-qam", n]);
        }
        assert_eq!(newest_pushed(&mine), Some(first.clone()));
        assert_eq!(commits_ahead(&mine, "origin", "main", "topic"), Ok(2));
        assert_eq!(
            describe_pull_request(&mine, "origin", "main", "topic"),
            ("Second".to_string(), "- Third".to_string())
        );
        ensure_pushed(&mine, "origin", "topic").unwrap();
        ensure_pushed(&mine, "origin", "topic").unwrap();
        assert_eq!(remote_branches(&mine, "origin"), ["main", "topic"]);
        let head = g(&mine, &["rev-parse", "HEAD"]);
        assert_eq!(newest_pushed(&mine), Some(head.clone()));

        // As a server keeps a pull request's head.
        g(&up, &["update-ref", "refs/pull/7/head", &head]);
        g(&base, &["clone", "-q", &folder(&up), &folder(&other)]);
        me(&other);
        let ends = pull_request_ends(&other, "origin", 7, "main", ("", ""));
        assert_eq!(ends, Ok((first, "FETCH_HEAD".to_string())));
        let made = checkout_pull_request(&other, "origin", 7, "topic", false, false);
        assert_eq!(made, Ok(("topic".to_string(), None)));
        assert_eq!(g(&other, &["rev-parse", "HEAD"]), head);
        let (branch, tree) =
            checkout_pull_request(&other, "origin", 7, "topic", true, true).unwrap();
        assert_eq!(branch, "pr/7-topic");
        assert_eq!(g(&tree.unwrap(), &["rev-parse", "HEAD"]), head);

        // Deleted there, forgotten here.
        g(&up, &["update-ref", "-d", "refs/heads/topic"]);
        prune(&mine, "origin").unwrap();
        assert_eq!(remote_branches(&mine, "origin"), ["main"]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
