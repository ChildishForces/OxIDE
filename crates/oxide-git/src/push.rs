//! Pushing as IntelliJ's Push dialog does (D-650): what a push of the
//! current branch would send and where (`PushInfo`), the push itself
//! with its options (`push`: a target branch, upstream, force with lease,
//! tags, hooks), a rejection told apart from other failures, and
//! protected branches (`is_protected`, and GitHub's rules through `gh`).

use std::path::Path;
use std::process::Command;

use crate::cli::git;

/// IntelliJ's Push tags modes (`GitPushTagMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagMode {
    /// All (`--tags`).
    All,
    /// Current Branch (`--follow-tags`).
    Follow,
}

impl TagMode {
    pub fn argument(self) -> &'static str {
        match self {
            TagMode::All => "--tags",
            TagMode::Follow => "--follow-tags",
        }
    }
}

/// What pushing the current branch would do.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PushInfo {
    /// The current branch (none: a detached `HEAD`).
    pub branch: Option<String>,
    /// The remotes, by name, and the one pushed to.
    pub remotes: Vec<String>,
    pub remote: Option<String>,
    /// The branch pushed to there (the upstream's, else the same name).
    pub target: String,
    /// The branch has an upstream (else pushing sets it, as IntelliJ's
    /// "New" target does).
    pub has_upstream: bool,
    /// The target exists at the remote (as last fetched).
    pub target_exists: bool,
    /// The commits pushed, newest first.
    pub commits: Vec<crate::Commit>,
    /// The remote's commits the branch hasn't (as last fetched): a push
    /// would be rejected.
    pub diverged: usize,
    /// The repository has a `pre-push` hook (the Run Git hooks option).
    pub pre_push_hook: bool,
}

/// What pushing `local` (`None`: the current branch) to `remote`'s
/// `target` would send (`None`: the upstream's, or `origin`/the first
/// remote with the branch's own name).
pub fn info(
    root: &Path,
    local: Option<&str>,
    remote: Option<&str>,
    target: Option<&str>,
) -> Result<PushInfo, String> {
    let branch = match local {
        Some(b) => Some(b.to_string()),
        None => git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
            .filter(|b| !b.is_empty()),
    };
    let head = branch
        .as_ref()
        .map_or("HEAD".to_string(), |b| format!("refs/heads/{b}"));
    let remotes: Vec<String> = git(root, &["remote"])?
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect();
    let upstream = branch.as_ref().and_then(|b| {
        let r = git(root, &["config", "--get", &format!("branch.{b}.remote")]).ok()?;
        let m = git(root, &["config", "--get", &format!("branch.{b}.merge")]).ok()?;
        Some((r, m.trim_start_matches("refs/heads/").to_string()))
    });
    let remote = remote
        .map(str::to_string)
        .or_else(|| upstream.as_ref().map(|u| u.0.clone()))
        .or_else(|| remotes.iter().find(|r| *r == "origin").cloned())
        .or_else(|| remotes.first().cloned());
    let target = target
        .map(str::to_string)
        .or_else(|| {
            upstream
                .as_ref()
                .filter(|u| Some(&u.0) == remote.as_ref())
                .map(|u| u.1.clone())
        })
        .or_else(|| branch.clone())
        .unwrap_or_default();
    let has_upstream = upstream.is_some();
    let mut out = PushInfo {
        branch: branch.clone(),
        remotes,
        remote: remote.clone(),
        target: target.clone(),
        has_upstream,
        pre_push_hook: hooks_dir(root).is_some_and(|d| d.join("pre-push").is_file()),
        ..Default::default()
    };
    let Some(remote) = remote else {
        return Ok(out);
    };
    let tracking = format!("refs/remotes/{remote}/{target}");
    out.target_exists = git(root, &["rev-parse", "--verify", "--quiet", &tracking]).is_ok();
    out.commits = if out.target_exists {
        crate::cli::log_range(root, &format!("{tracking}..{head}"), 1000)?
    } else {
        // A new branch: what no remote branch has.
        outgoing_new(root, &head)?
    };
    if out.target_exists {
        out.diverged = git(
            root,
            &["rev-list", "--count", &format!("{head}..{tracking}")],
        )
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    }
    Ok(out)
}

/// The commits of a branch no remote has (`HEAD --not --remotes`).
fn outgoing_new(root: &Path, head: &str) -> Result<Vec<crate::Commit>, String> {
    let all = crate::cli::log_range(root, head, 1000)?;
    let not: std::collections::HashSet<String> =
        git(root, &["rev-list", head, "--not", "--remotes"])?
            .lines()
            .map(str::to_string)
            .collect();
    Ok(all.into_iter().filter(|c| not.contains(&c.id)).collect())
}

/// The repository's hooks folder (`core.hooksPath`, else `.git/hooks`).
fn hooks_dir(root: &Path) -> Option<std::path::PathBuf> {
    if let Ok(p) = git(root, &["config", "--get", "core.hooksPath"])
        && !p.is_empty()
    {
        let p = std::path::PathBuf::from(p);
        return Some(if p.is_absolute() { p } else { root.join(p) });
    }
    let d = git(root, &["rev-parse", "--git-path", "hooks"]).ok()?;
    let d = std::path::PathBuf::from(d);
    Some(if d.is_absolute() { d } else { root.join(d) })
}

/// A push of the current branch, as the dialog's choices say.
#[derive(Clone, Debug, PartialEq)]
pub struct PushRequest {
    pub remote: String,
    pub branch: String,
    pub target: String,
    /// Set the upstream (a branch without one, IntelliJ's "New").
    pub set_upstream: bool,
    /// Force, with `--force-with-lease` (IntelliJ's default) or `--force`.
    pub force: Option<bool>,
    pub tags: Option<TagMode>,
    /// Skip the hooks (Run Git hooks off: `--no-verify`).
    pub no_verify: bool,
}

/// Why a push failed.
#[derive(Clone, Debug, PartialEq)]
pub enum PushError {
    /// The remote has commits the branch hasn't (`[rejected]`, fetch
    /// first or non-fast-forward): IntelliJ's Push Rejected.
    Rejected(String),
    Other(String),
}

/// The arguments `push` runs `git` with.
pub fn push_args(r: &PushRequest) -> Vec<String> {
    let mut a = vec!["push".to_string(), "--porcelain".to_string()];
    match r.force {
        Some(true) => a.push("--force-with-lease".into()),
        Some(false) => a.push("--force".into()),
        None => {}
    }
    if r.set_upstream {
        a.push("--set-upstream".into());
    }
    if let Some(t) = r.tags {
        a.push(t.argument().into());
    }
    if r.no_verify {
        a.push("--no-verify".into());
    }
    a.push(r.remote.clone());
    a.push(format!("refs/heads/{}:refs/heads/{}", r.branch, r.target));
    a
}

/// Push as `r` asks. A rejection (the remote moved on) is told apart.
pub fn push(root: &Path, r: &PushRequest) -> Result<String, PushError> {
    let args = push_args(r);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match git(root, &args) {
        Ok(out) => Ok(summary(&out, r)),
        Err(e) if rejected(&e) => Err(PushError::Rejected(e)),
        Err(e) => Err(PushError::Other(e)),
    }
}

/// Whether git's output says the push was rejected for lack of the
/// remote's commits (not a hook's or the server's refusal).
pub fn rejected(out: &str) -> bool {
    out.lines().any(|l| {
        (l.starts_with('!') || l.contains("[rejected]"))
            && (l.contains("fetch first")
                || l.contains("non-fast-forward")
                || l.contains("stale info"))
    }) || out.contains("Updates were rejected because")
}

/// What a push did, for the notice: IntelliJ's "Pushed N commits to
/// origin/main" or "Force pushed main to origin/main".
fn summary(out: &str, r: &PushRequest) -> String {
    let to = format!("{}/{}", r.remote, r.target);
    if out.lines().any(|l| l.starts_with('='))
        && !out
            .lines()
            .any(|l| l.starts_with(' ') || l.starts_with('+') || l.starts_with('*'))
    {
        return "Everything is up to date".into();
    }
    if r.force.is_some() {
        format!("Force pushed {} to {to}", r.branch)
    } else {
        format!("Pushed {} to {to}", r.branch)
    }
}

/// Whether `branch` (a remote branch's name, without its remote) is
/// protected by `patterns` (IntelliJ's: each a whole-name regular
/// expression; an invalid one is skipped).
pub fn is_protected(branch: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        let p = p.trim();
        !p.is_empty()
            && regex::Regex::new(&format!("^(?:{p})$")).is_ok_and(|re| re.is_match(branch))
    })
}

/// The protected branch patterns a setting holds: comma- or
/// semicolon-separated, IntelliJ's field's way.
pub fn patterns(setting: &str) -> Vec<String> {
    setting
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// GitHub's protected branches for `remote`'s repository (IntelliJ's
/// "Load branch protection rules from GitHub", `GitProtectedBranchProvider`),
/// through `gh api`; none without `gh`, a sign-in, a GitHub remote or the
/// network.
pub fn github_protected(root: &Path, remote: &str) -> Vec<String> {
    let Ok(url) = git(root, &["remote", "get-url", remote]) else {
        return Vec::new();
    };
    let Some(repo) = github_repo(&url) else {
        return Vec::new();
    };
    let endpoint = format!("repos/{repo}/branches?protected=true&per_page=100");
    for gh in ["gh", "/opt/homebrew/bin/gh", "/usr/local/bin/gh"] {
        let Ok(out) = Command::new(gh)
            .args(["api", &endpoint, "--jq", ".[].name"])
            .env("GH_PROMPT_DISABLED", "1")
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            return Vec::new();
        }
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| regex::escape(l.trim()))
            .filter(|l| !l.is_empty())
            .collect();
    }
    Vec::new()
}

/// `owner/name` of a GitHub remote's URL (https or ssh).
pub fn github_repo(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty()).then(|| format!("{owner}/{name}"))
}

/// Define remote (IntelliJ's link when there's none): `git remote add`.
pub fn add_remote(root: &Path, name: &str, url: &str) -> Result<String, String> {
    git(root, &["remote", "add", name, url])
}

/// After a rejection, update the branch from its target (IntelliJ's
/// Merge or Rebase in Push Rejected), then push again.
pub fn update_and_push(root: &Path, r: &PushRequest, rebase: bool) -> Result<String, PushError> {
    let fetched = git(root, &["fetch", &r.remote, &r.target]);
    if let Err(e) = fetched {
        return Err(PushError::Other(e));
    }
    let upstream = format!("{}/{}", r.remote, r.target);
    let update = if rebase {
        git(root, &["rebase", &upstream])
    } else {
        git(root, &["merge", "--no-edit", &upstream])
    };
    if let Err(e) = update {
        return Err(PushError::Other(e));
    }
    push(root, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A clone of a bare remote with one pushed commit.
    fn repos(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "oxide-push-{tag}-{:?}",
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let (remote, a, b) = (base.join("remote.git"), base.join("a"), base.join("b"));
        std::fs::create_dir_all(&remote).unwrap();
        run(&remote, &["init", "-q", "--bare", "-b", "main"]);
        run(&base, &["clone", "-q", remote.to_str().unwrap(), "a"]);
        run(&a, &["checkout", "-q", "-b", "main"]);
        std::fs::write(a.join("f"), "1\n").unwrap();
        run(&a, &["add", "f"]);
        run(&a, &["commit", "-q", "-m", "first"]);
        run(&a, &["push", "-q", "-u", "origin", "main"]);
        run(&base, &["clone", "-q", remote.to_str().unwrap(), "b"]);
        (base, a, b)
    }

    fn req(info: &PushInfo) -> PushRequest {
        PushRequest {
            remote: info.remote.clone().unwrap(),
            branch: info.branch.clone().unwrap(),
            target: info.target.clone(),
            set_upstream: !info.has_upstream,
            force: None,
            tags: None,
            no_verify: false,
        }
    }

    /// The outgoing commits and the target; a push; a rejection once the
    /// remote moved on; force with lease after fetching replaces it.
    #[test]
    fn pushes_reports_rejection_and_forces_with_lease() {
        let (base, a, b) = repos("main");
        std::fs::write(a.join("f"), "2\n").unwrap();
        run(&a, &["commit", "-q", "-am", "second"]);
        let i = info(&a, None, None, None).unwrap();
        assert_eq!(
            (
                i.branch.as_deref(),
                i.remote.as_deref(),
                i.target.as_str(),
                i.has_upstream,
                i.target_exists
            ),
            (Some("main"), Some("origin"), "main", true, true)
        );
        assert_eq!(
            i.commits
                .iter()
                .map(|c| c.summary.as_str())
                .collect::<Vec<_>>(),
            ["second"]
        );
        assert_eq!(push(&a, &req(&i)), Ok("Pushed main to origin/main".into()));
        // b moves the remote on; a's push is rejected.
        run(&b, &["pull", "-q", "--ff-only"]);
        std::fs::write(b.join("g"), "x\n").unwrap();
        run(&b, &["add", "g"]);
        run(&b, &["commit", "-q", "-m", "theirs"]);
        run(&b, &["push", "-q"]);
        std::fs::write(a.join("f"), "3\n").unwrap();
        run(&a, &["commit", "-q", "-am", "third"]);
        let i = info(&a, None, None, None).unwrap();
        assert!(matches!(push(&a, &req(&i)), Err(PushError::Rejected(_))));
        // Fetched, the dialog sees the divergence; force with lease wins.
        run(&a, &["fetch", "-q"]);
        let i = info(&a, None, None, None).unwrap();
        assert_eq!(i.diverged, 1);
        let mut r = req(&i);
        r.force = Some(true);
        assert_eq!(push(&a, &r), Ok("Force pushed main to origin/main".into()));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Merge after a rejection, then the push goes through.
    #[test]
    fn rejected_push_updates_then_pushes() {
        let (base, a, b) = repos("upd");
        std::fs::write(b.join("g"), "x\n").unwrap();
        run(&b, &["add", "g"]);
        run(&b, &["commit", "-q", "-m", "theirs"]);
        run(&b, &["push", "-q"]);
        std::fs::write(a.join("f"), "2\n").unwrap();
        run(&a, &["commit", "-q", "-am", "mine"]);
        let i = info(&a, None, None, None).unwrap();
        let r = req(&i);
        assert!(matches!(push(&a, &r), Err(PushError::Rejected(_))));
        assert_eq!(
            update_and_push(&a, &r, true),
            Ok("Pushed main to origin/main".into())
        );
        assert!(a.join("g").is_file(), "rebased onto theirs");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A new branch: no upstream, every commit no remote has, and the
    /// push sets the upstream.
    #[test]
    fn a_new_branch_sets_its_upstream() {
        let (base, a, _) = repos("new");
        run(&a, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(a.join("h"), "x\n").unwrap();
        run(&a, &["add", "h"]);
        run(&a, &["commit", "-q", "-m", "feat"]);
        let i = info(&a, None, None, None).unwrap();
        assert_eq!(
            (i.target.as_str(), i.has_upstream, i.target_exists),
            ("feature", false, false)
        );
        assert_eq!(
            i.commits
                .iter()
                .map(|c| c.summary.as_str())
                .collect::<Vec<_>>(),
            ["feat"]
        );
        let r = req(&i);
        assert!(r.set_upstream);
        push(&a, &r).unwrap();
        let i = info(&a, None, None, None).unwrap();
        assert!(i.has_upstream && i.commits.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn protected_branches_and_github_remotes() {
        let p = patterns("master, main; release/.*");
        assert!(is_protected("main", &p) && is_protected("release/1.0", &p));
        assert!(!is_protected("main2", &p) && !is_protected("feature", &p));
        assert!(
            !is_protected("x", &patterns("[")),
            "an invalid pattern is skipped"
        );
        assert_eq!(
            github_repo("git@github.com:o/r.git").as_deref(),
            Some("o/r")
        );
        assert_eq!(
            github_repo("https://github.com/o/r").as_deref(),
            Some("o/r")
        );
        assert_eq!(github_repo("https://gitlab.com/o/r"), None);
        let r = PushRequest {
            remote: "origin".into(),
            branch: "main".into(),
            target: "main".into(),
            set_upstream: false,
            force: Some(true),
            tags: Some(TagMode::Follow),
            no_verify: true,
        };
        assert_eq!(
            push_args(&r),
            [
                "push",
                "--porcelain",
                "--force-with-lease",
                "--follow-tags",
                "--no-verify",
                "origin",
                "refs/heads/main:refs/heads/main"
            ]
        );
    }
}
