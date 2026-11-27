//! Branches as the title bar's branch widget and its popup show them
//! (D-317, as OpenIDEA's): every local and remote branch with its
//! upstream, how far ahead and behind it is, and its commit; the tags;
//! `HEAD` (a branch, or a detached commit); and an operation stopped part
//! way (a rebase, a merge…). One `git for-each-ref` reads the branches.

use std::path::Path;

use crate::cli::git_unlogged;

/// A branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchRef {
    /// `main`, or `origin/main` for a remote one.
    pub name: String,
    pub remote: bool,
    /// What it tracks (`origin/main`), if anything.
    pub upstream: Option<String>,
    /// Commits it has that its upstream hasn't, and the other way.
    pub ahead: u32,
    pub behind: u32,
    pub commit: String,
    /// Its commit's time (seconds since the epoch).
    pub time: i64,
}

/// An operation git stopped part way through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Rebase,
    Merge,
    CherryPick,
    Revert,
    /// `git am`.
    Am,
}

impl Operation {
    /// "Rebasing main", or "Rebasing" without a branch (OpenIDEA's
    /// `operationTitle`).
    pub fn title(self, head: Option<&str>) -> String {
        let (verb, to) = match self {
            Operation::Rebase => ("Rebasing", false),
            Operation::Merge => ("Merging", false),
            Operation::CherryPick => ("Cherry-picking", false),
            Operation::Revert => ("Reverting", false),
            Operation::Am => ("Applying patches", true),
        };
        match head {
            Some(h) if to => format!("{verb} to {h}"),
            Some(h) => format!("{verb} {h}"),
            None => verb.to_string(),
        }
    }

    /// As git names it in messages (`git rebase`): "rebase", "merge"…
    pub fn word(self) -> &'static str {
        match self {
            Operation::Rebase => "rebase",
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Am => "am",
        }
    }
}

const SEP: char = '\u{1f}';

/// `git for-each-ref`'s `%(upstream:track,nobracket)`: "ahead 2, behind
/// 1", "ahead 3", "gone", or nothing.
fn track(s: &str) -> (u32, u32) {
    let (mut ahead, mut behind) = (0, 0);
    for part in s.split(',') {
        let mut w = part.split_whitespace();
        match (w.next(), w.next().and_then(|n| n.parse().ok())) {
            (Some("ahead"), Some(n)) => ahead = n,
            (Some("behind"), Some(n)) => behind = n,
            _ => {}
        }
    }
    (ahead, behind)
}

/// The branches and tags of the repository at `root`, sorted by name.
pub fn read(root: &Path) -> Result<(Vec<BranchRef>, Vec<String>), String> {
    let format = format!(
        "--format=%(refname){SEP}%(upstream:short){SEP}%(upstream:track,nobracket){SEP}%(objectname){SEP}%(committerdate:unix)"
    );
    // Read after every status: kept out of the Git console (D-428).
    let out = git_unlogged(
        root,
        &[
            "for-each-ref",
            &format,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let (mut branches, mut tags) = (Vec::new(), Vec::new());
    for line in out.lines() {
        let f: Vec<&str> = line.split(SEP).collect();
        if f.len() < 5 {
            continue;
        }
        let (refname, upstream, tracking) = (f[0], f[1], f[2]);
        if let Some(t) = refname.strip_prefix("refs/tags/") {
            tags.push(t.to_string());
            continue;
        }
        let (name, remote) = match refname.strip_prefix("refs/heads/") {
            Some(n) => (n, false),
            None => match refname.strip_prefix("refs/remotes/") {
                Some(n) => (n, true),
                None => continue,
            },
        };
        // `origin/HEAD` points at a branch; it isn't one.
        if remote && name.ends_with("/HEAD") {
            continue;
        }
        let (ahead, behind) = track(tracking);
        branches.push(BranchRef {
            name: name.to_string(),
            remote,
            upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
            ahead,
            behind,
            commit: f[3].to_string(),
            time: f[4].trim().parse().unwrap_or(0),
        });
    }
    branches.sort_by(|a, b| (a.remote, &a.name).cmp(&(b.remote, &b.name)));
    Ok((branches, tags))
}

/// The operation stopped part way in the repository whose git folder is
/// `git_dir`, if any, from gix's view of it; and the branch it's on when
/// that's a rebase (`HEAD` is detached then; git keeps its name).
pub fn operation(
    state: Option<gix::state::InProgress>,
    git_dir: &Path,
) -> (Option<Operation>, Option<String>) {
    use gix::state::InProgress as P;
    let Some(state) = state else {
        return (None, None);
    };
    let op = match state {
        P::Rebase | P::RebaseInteractive | P::ApplyMailboxRebase => Operation::Rebase,
        P::Merge => Operation::Merge,
        P::CherryPick | P::CherryPickSequence => Operation::CherryPick,
        P::Revert | P::RevertSequence => Operation::Revert,
        P::ApplyMailbox => Operation::Am,
        P::Bisect => return (None, None),
    };
    let rebasing = ["rebase-merge/head-name", "rebase-apply/head-name"]
        .iter()
        .find_map(|f| std::fs::read_to_string(git_dir.join(f)).ok())
        .and_then(|s| s.trim().strip_prefix("refs/heads/").map(str::to_string));
    (
        Some(op),
        if op == Operation::Rebase {
            rebasing
        } else {
            None
        },
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::cli::git;

    #[test]
    fn tracking_counts_parse() {
        assert_eq!(track("ahead 2, behind 1"), (2, 1));
        assert_eq!(track("behind 4"), (0, 4));
        assert_eq!(track("gone"), (0, 0));
        assert_eq!(track(""), (0, 0));
        assert_eq!(Operation::Rebase.title(Some("main")), "Rebasing main");
        assert_eq!(
            Operation::Am.title(Some("main")),
            "Applying patches to main"
        );
        assert_eq!(Operation::Merge.title(None), "Merging");
    }

    /// Branches with their upstreams and counts, tags, and a rebase
    /// stopped on a conflict, from a real repository and its clone.
    #[test]
    fn reads_branches_tags_and_a_stopped_rebase() {
        let base = std::env::temp_dir().join(format!("oxide-refs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (up, dir) = (base.join("up"), base.join("work"));
        std::fs::create_dir_all(&up).unwrap();
        let g = |d: &Path, args: &[&str]| git(d, args).unwrap();
        g(&up, &["init", "-q", "-b", "main"]);
        g(&up, &["config", "user.email", "a@example.com"]);
        g(&up, &["config", "user.name", "A"]);
        std::fs::write(up.join("f.txt"), "one\n").unwrap();
        g(&up, &["add", "."]);
        g(&up, &["commit", "-qm", "one"]);
        g(&base, &["clone", "-q", "up", "work"]);
        g(&dir, &["config", "user.email", "a@example.com"]);
        g(&dir, &["config", "user.name", "A"]);
        // Upstream moves on; we commit locally: one behind, one ahead.
        std::fs::write(up.join("f.txt"), "two\n").unwrap();
        g(&up, &["commit", "-qam", "two"]);
        std::fs::write(dir.join("f.txt"), "mine\n").unwrap();
        g(&dir, &["commit", "-qam", "mine"]);
        g(&dir, &["fetch", "-q"]);
        g(&dir, &["tag", "v1.0"]);
        g(&dir, &["branch", "feat/x"]);
        let (branches, tags) = read(&dir).unwrap();
        let names: Vec<(&str, bool)> = branches
            .iter()
            .map(|b| (b.name.as_str(), b.remote))
            .collect();
        assert_eq!(
            names,
            [("feat/x", false), ("main", false), ("origin/main", true)],
            "origin/HEAD left out"
        );
        let main = &branches[1];
        assert_eq!(main.upstream.as_deref(), Some("origin/main"));
        assert_eq!((main.ahead, main.behind), (1, 1));
        assert!(main.time > 0 && main.commit.len() == 40);
        assert_eq!(tags, ["v1.0"]);
        // A rebase onto the upstream stops on the conflict.
        assert!(git(&dir, &["rebase", "origin/main"]).is_err());
        let repo = crate::Repo::discover(&dir).unwrap();
        let b = repo.branches().unwrap();
        assert_eq!(b.operation, Some(Operation::Rebase));
        assert_eq!(b.current, None, "detached while rebasing");
        assert_eq!(b.rebasing.as_deref(), Some("main"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
