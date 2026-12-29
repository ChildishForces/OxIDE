//! What GitHub's and GitLab's features ask of a repository (ADR 0028). jj
//! keeps its commits in a Git repository, its own or the one beside it,
//! and fetches only branches: a pull request's head is fetched into it
//! with `git`.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxide_vcs::{
    BranchOps, Checkout, Commit, CommitOptions, Hosting, LocalChanges, NewBranch, PullRequest,
    PushError, PushRequest, Remote, Repository, Target,
};

use crate::Jj;
use crate::bookmarks::{Bookmark, at_remote, exact};
use crate::cli::{How, quoted};

/// The changes with something to push: those with a description.
const DESCRIBED: &str = "::@ ~ root() ~ description(exact:\"\")";
/// The bookmark made to share a repository that has none.
const MAIN: &str = "main";

/// Where a pull request's commits are kept: beside jj's own refs, which
/// aren't changed, so fetching them isn't an operation.
fn kept(pr: &PullRequest, which: &str) -> String {
    format!("refs/oxide/pull/{}/{which}", pr.number)
}

/// What a command printed, or why it failed.
pub(crate) fn said(command: &mut Command) -> Result<String, String> {
    let out = command
        .output()
        .map_err(|e| format!("Can't run git: {e}"))?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

impl Jj {
    /// `git`, in the Git repository jj keeps the commits in.
    pub(crate) fn git_command(&self) -> Result<Command, String> {
        let said = self.run(How::Seen, &["git", "root"])?;
        let store = String::from_utf8_lossy(&said.out).trim().to_string();
        let program = self.setting("git.executable-path");
        let mut command = Command::new(program.as_deref().unwrap_or("git"));
        command
            .args(["--no-optional-locks", "--no-pager", "--git-dir", &store])
            .current_dir(self.root())
            .env("GIT_TERMINAL_PROMPT", "0");
        Ok(command)
    }

    /// `git args…` there.
    pub(crate) fn git(&self, args: &[&str]) -> Result<String, String> {
        said(self.git_command()?.args(args))
    }

    /// Fetch these from `remote`, and nothing else: not where jj would
    /// take the server's bookmarks in from.
    fn fetch_refs(&self, remote: &str, refs: &[&str]) -> Result<(), String> {
        let quiet = ["fetch", "--quiet", "--refmap=", "--no-tags"];
        let quiet = [&quiet[..], &["--no-write-fetch-head", remote]].concat();
        self.git(&[&quiet[..], refs].concat()).map(drop)
    }

    /// A pull request's head, fetched: where it's kept.
    fn fetch_head(&self, remote: &str, pr: &PullRequest) -> Result<String, String> {
        let head = kept(pr, "head");
        self.fetch_refs(remote, &[&format!("+pull/{}/head:{head}", pr.number)])?;
        Ok(head)
    }

    fn fetch_branch(&self, remote: &str, branch: &str) -> Result<(), String> {
        let (from, which) = (
            format!("--remote={}", exact(remote)),
            format!("--branch={}", exact(branch)),
        );
        self.run(How::Write, &["git", "fetch", &from, &which])?;
        Ok(())
    }

    pub(crate) fn remote_names(&self) -> Result<Vec<String>, String> {
        let all = oxide_vcs::Remotes::list(self)?.into_iter();
        Ok(all.map(|r| r.name).collect())
    }

    fn add_remote(&self, name: &str, url: &str) -> Result<(), String> {
        self.run(How::Write, &["git", "remote", "add", "--", name, url])?;
        Ok(())
    }

    fn send(&self, remote: &str, branch: &str) -> Result<(), String> {
        let request = PushRequest {
            remote: remote.into(),
            branch: branch.into(),
            target: branch.into(),
            set_upstream: true,
            force: None,
            tags: None,
            no_verify: false,
        };
        self.push(&request).map(drop).map_err(|e| match e {
            PushError::Rejected(e) | PushError::Other(e) => e,
        })
    }

    /// Its bookmark here, fetched, and not checked out.
    fn fetch_pull_request(&self, remote: &str, pr: &PullRequest) -> Result<String, String> {
        if !pr.fork {
            self.fetch_branch(remote, &pr.branch)?;
            return Ok(pr.branch.clone());
        }
        let name = format!("pr/{}-{}", pr.number, pr.branch);
        let head = self.fetch_head(remote, pr)?;
        // Git's side as jj's is, to see what was made here.
        self.run(How::Write, &["git", "export"])?;
        let here = format!("refs/heads/{name}");
        let has = |a: &str, b: &str| self.git(&["merge-base", "--is-ancestor", b, a]).is_ok();
        if self
            .git(&["rev-parse", "--verify", "--quiet", &here])
            .is_ok()
        {
            if has(&here, &head) {
                return Ok(name);
            }
            if !has(&head, &here) {
                return Err(format!(
                    "{name} has changes the pull request hasn't, or it was rewritten there: \
                     rename or delete {name} to check it out anew"
                ));
            }
        }
        self.git(&["update-ref", &here, &head])?;
        self.run(How::Write, &["git", "import"])?;
        Ok(name)
    }
}

impl Hosting for Jj {
    fn remote_in_use(&self) -> Option<String> {
        let all = self.bookmarks().ok()?;
        let current = self.current_bookmark(&all).ok()?;
        let followed = |b: &&Bookmark| b.tracked && Some(&b.name) == current.as_ref();
        let followed = all.iter().filter(followed).find_map(|b| b.remote.clone());
        followed.or_else(|| self.default_remote(&self.remote_names().ok()?))
    }

    fn newest_pushed(&self) -> Option<String> {
        let pushed = self.ids("heads(::@ & ::remote_bookmarks()) ~ root()");
        let pushed = pushed.ok()?.into_iter().next();
        pushed.or_else(|| self.before().ok()?)
    }

    fn branches_at(&self, remote: &str) -> Vec<String> {
        let all = self.bookmarks().unwrap_or_default().into_iter();
        let there = all.filter(|b| b.remote.as_deref() == Some(remote));
        there.map(|b| b.name).collect()
    }

    fn proposed(&self, remote: &str, base: &str, branch: &str) -> Result<Vec<Commit>, String> {
        let own = format!("{}..bookmarks({})", at_remote(base, remote), exact(branch));
        self.commits(&own, usize::MAX)
    }

    fn ensure_pushed(&self, remote: &str, branch: &str) -> Result<(), String> {
        let info = self.outgoing(Some(branch), Some(remote), None)?;
        if info.target_exists && info.commits.is_empty() && info.diverged == 0 {
            return Ok(());
        }
        self.send(remote, branch)
    }

    fn compared(
        &self,
        remote: &str,
        pr: &PullRequest,
        file: &str,
    ) -> Result<(String, String), String> {
        let (head, base) = (self.fetch_head(remote, pr)?, kept(pr, "base"));
        self.fetch_refs(remote, &[&format!("+refs/heads/{}:{base}", pr.base)])?;
        let left = match self.git(&["merge-base", &base, &head]) {
            Ok(id) => id.trim().to_string(),
            Err(_) => pr.base_commit.clone(),
        };
        let text = |at: &str| {
            let of = format!("{at}:{file}");
            self.git(&["show", &of]).unwrap_or_default()
        };
        Ok((text(&left), text(&head)))
    }

    fn check_out(
        &self,
        remote: &str,
        pr: &PullRequest,
        beside: bool,
    ) -> Result<(String, Option<PathBuf>), String> {
        let name = self.fetch_pull_request(remote, pr)?;
        if beside {
            let at = match pr.fork {
                true => quoted(&name),
                false => at_remote(&name, remote),
            };
            let of = self.root().file_name().unwrap_or_default();
            let folder = format!("{}-pr-{}", of.to_string_lossy(), pr.number);
            let folder = self.root().parent().unwrap_or(Path::new("/")).join(folder);
            let (called, to) = (format!("pr-{}", pr.number), folder.to_string_lossy());
            let add = ["workspace", "add", "--name", &called, "-r", &at, "--", &to];
            self.run(How::Write, &add)?;
            return Ok((name, Some(folder)));
        }
        let full = format!("{remote}/{name}");
        let target = match pr.fork {
            true => Target::Local(&name),
            false => Target::Remote(&full),
        };
        let done = self.checkout(target, LocalChanges::default())?;
        // What was made here on it stays, on top of the old one.
        if let Checkout::LocalAhead { local } = done {
            self.checkout(Target::Local(&local), LocalChanges::default())?;
        }
        Ok((name, None))
    }

    /// jj drops one it follows with the fetch, unless it was changed here.
    fn deleted_there(&self, remote: &str, _branch: &str, _current: bool) {
        let from = format!("--remote={}", exact(remote));
        let _ = self.run(How::Write, &["git", "fetch", &from]);
    }

    fn sync_fork(&self, url: &str, branch: &str) -> Result<String, String> {
        const ORIGINAL: &str = "upstream";
        if !self.remote_names()?.iter().any(|r| r == ORIGINAL) {
            self.add_remote(ORIGINAL, url)?;
        }
        self.fetch_branch(ORIGINAL, branch)?;
        let there = at_remote(branch, ORIGINAL);
        self.rebase_onto(&there)?;
        // The fork's own, if nothing's been made on it.
        let all = self.bookmarks()?;
        let here = all.iter().any(|b| b.remote.is_none() && b.name == branch);
        let own = format!("{there}..bookmarks({})", exact(branch));
        if here && self.ids(&own)?.is_empty() {
            self.put(branch, &there)?;
        }
        Ok(format!("Synced with {ORIGINAL}/{branch}"))
    }

    fn uncommitted(&self) -> Option<Vec<String>> {
        if !self.ids(DESCRIBED).ok()?.is_empty() {
            return None;
        }
        let files = self.status(&oxide_vcs::Changed::Everything).ok()?.files;
        let files = files.iter().filter_map(|f| self.rel(&f.path).ok());
        Some(files.collect())
    }

    fn first_commit(&self, files: &[String], message: &str) -> Result<(), String> {
        let files: Vec<PathBuf> = files.iter().map(|f| self.root().join(f)).collect();
        self.commit(&files, message, &CommitOptions::default())
            .map(drop)
    }

    /// The current bookmark; with none, `main`, made on the newest change
    /// that has a description.
    fn share(&self, name: &str, url: &str) -> Result<(), String> {
        let all = self.bookmarks()?;
        let branch = match self.current_bookmark(&all)? {
            Some(branch) => branch,
            None => {
                let here = |b: &Bookmark| b.remote.is_none() && b.name == MAIN;
                if !all.iter().any(here) {
                    let newest = self.ids(&format!("heads({DESCRIBED})"))?;
                    self.create(&NewBranch {
                        name: MAIN.into(),
                        from: Some(newest.first().ok_or("There's no change to share")?.clone()),
                        ..Default::default()
                    })?;
                }
                MAIN.into()
            }
        };
        self.add_remote(name, url)?;
        self.send(name, &branch)
    }
}
