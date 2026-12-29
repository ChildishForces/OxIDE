//! The Git servers a repository's bookmarks are shared through. jj moves a
//! bookmark it follows as it fetches, and never merges: an update puts the
//! changes made here on top of the server's.

use std::path::PathBuf;

use oxide_vcs::{
    PushError, PushInfo, PushRequest, Remote, TagMode, UpdateMethod, UpdateOptions, Updated,
};

use crate::Jj;
use crate::bookmarks::{Bookmark, at_remote, exact, split};
use crate::cli::{Failure, How};

const REJECTED: &str = "The server's bookmark has commits yours hasn't";
/// Commits an update lists.
const LISTED: usize = 1000;

impl Jj {
    /// The server used when none is named: jj's own setting, then `origin`.
    pub(crate) fn default_remote(&self, all: &[String]) -> Option<String> {
        let set = self.setting("git.push").filter(|r| all.contains(r));
        let origin = || all.iter().find(|r| *r == "origin").cloned();
        set.or_else(origin).or_else(|| all.first().cloned())
    }

    /// The server's bookmark the changes here belong on: the current
    /// one's, else the main one.
    fn upstream(&self) -> Result<(String, String), String> {
        let all = self.bookmarks()?;
        if let Some(name) = self.current_bookmark(&all)? {
            let follows = |b: &&Bookmark| b.name == name && b.tracked;
            if let Some(remote) = all.iter().find(follows).and_then(|b| b.remote.clone()) {
                return Ok((at_remote(&name, &remote), format!("{remote}/{name}")));
            }
        }
        let main = self.ids("trunk() ~ root()")?;
        let main = main.first();
        let on = |b: &&Bookmark| b.remote.is_some() && Some(&b.at[0]) == main;
        match all.iter().find(on) {
            Some(b) => {
                let remote = b.remote.as_deref().unwrap_or_default();
                Ok((at_remote(&b.name, remote), b.full()))
            }
            None => Err("There's no server's bookmark to update from".into()),
        }
    }

    /// The changes made here, on top of `onto`.
    pub(crate) fn rebase_onto(&self, onto: &str) -> Result<(), Failure> {
        self.run(How::Write, &["rebase", "--branch=@", "--onto", onto])?;
        Ok(())
    }
}

/// A push that failed, told apart.
fn refused(f: Failure) -> PushError {
    match f.moved_on() {
        true => PushError::Rejected(f.0),
        false => PushError::Other(f.0),
    }
}

impl Remote for Jj {
    fn only_method(&self) -> Option<UpdateMethod> {
        Some(UpdateMethod::Rebase)
    }

    fn forces(&self) -> bool {
        true
    }

    fn addresses(&self) -> Result<Vec<(String, String)>, String> {
        let said = self.run(How::Seen, &["git", "remote", "list"])?;
        let text = String::from_utf8_lossy(&said.out).into_owned();
        let each = text.lines().filter_map(|l| l.split_once(' '));
        Ok(each.map(|(n, u)| (n.to_string(), u.to_string())).collect())
    }

    fn fetch(&self) -> Result<String, String> {
        let said = self.run(How::Write, &["git", "fetch", "--all-remotes"])?;
        Ok(said.err.trim().to_string())
    }

    /// None is in the way: a conflict stays in the change until it's
    /// settled.
    fn incoming_conflicts(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Whichever `method` is asked for, the changes here are rebased, and
    /// what's on disk is one of them: nothing to shelve.
    fn update(&self, _options: &UpdateOptions) -> Result<Updated, String> {
        let before = self.before()?;
        self.fetch()?;
        let (onto, name) = self.upstream()?;
        let commits = self.commits(&format!("::({onto}) ~ ::@"), LISTED)?;
        let old = self.ids(&format!("heads(::@ & ::({onto}))"))?;
        let mut updated = Updated {
            branch: name,
            before: before.clone().unwrap_or_default(),
            after: before.unwrap_or_default(),
            ..Default::default()
        };
        if commits.is_empty() {
            return Ok(updated);
        }
        let from = old.first().map_or("root()", String::as_str);
        updated.files = self.between(How::Seen, from, &onto, None)?;
        updated.commits = commits;
        self.rebase_onto(&onto)?;
        updated.after = self.before()?.unwrap_or_default();
        Ok(updated)
    }

    fn pull(&self) -> Result<String, String> {
        let updated = self.update(&UpdateOptions::default())?;
        Ok(match updated.commits.len() {
            0 => "Already up to date".into(),
            n => format!("{n} commits brought in"),
        })
    }

    /// One that's followed moves with the fetch.
    fn update_branch(&self, name: &str) -> Result<String, String> {
        self.fetch()?;
        let all = self.bookmarks()?;
        let there = all.iter().find(|b| b.name == name && b.tracked);
        let there = there.and_then(|b| b.remote.as_deref());
        let there = there.ok_or_else(|| format!("{name} follows no server's bookmark"))?;
        let own = format!("{}..bookmarks({})", at_remote(name, there), exact(name));
        match self.ids(&own)?.is_empty() {
            true => Ok(format!("{name} is up to date")),
            false => Err(format!(
                "{name} has commits the server hasn't: check it out to update it"
            )),
        }
    }

    fn outgoing(
        &self,
        branch: Option<&str>,
        remote: Option<&str>,
        target: Option<&str>,
    ) -> Result<PushInfo, String> {
        let all = self.bookmarks()?;
        let remotes: Vec<String> = self.addresses()?.into_iter().map(|(n, _)| n).collect();
        let branch = match branch {
            Some(b) => Some(b.to_string()),
            None => self.current_bookmark(&all)?,
        };
        let Some(name) = branch else {
            return Ok(PushInfo {
                remote: self.default_remote(&remotes),
                remotes,
                ..Default::default()
            });
        };
        let there = |b: &&Bookmark| b.name == name && b.remote.is_some();
        let followed = all.iter().filter(there).find(|b| b.tracked);
        let remote = match remote {
            Some(r) => Some(r.to_string()),
            None => followed
                .and_then(|b| b.remote.clone())
                .or_else(|| self.default_remote(&remotes)),
        };
        let here = all.iter().find(|b| b.name == name && b.remote.is_none());
        let here = here.ok_or_else(|| format!("There's no bookmark called {name}"))?;
        let server = all.iter().filter(there).find(|b| b.remote == remote);
        let here = here.own(server);
        let exists = server.is_some();
        let (commits, diverged) = match (&remote, exists) {
            (Some(remote), true) => {
                let there = at_remote(&name, remote);
                let commits = self.commits(&format!("{there}..{here}"), usize::MAX)?;
                (commits, self.ids(&format!("{here}..{there}"))?.len())
            }
            (Some(remote), false) => {
                let theirs = format!("remote_bookmarks(remote={})", exact(remote));
                let commits = self.commits(&format!("({theirs})..{here}"), usize::MAX)?;
                (commits, 0)
            }
            (None, _) => (Vec::new(), 0),
        };
        Ok(PushInfo {
            target: target.unwrap_or(&name).to_string(),
            has_upstream: followed.is_some_and(|b| b.remote == remote),
            target_exists: exists,
            branch: Some(name),
            remotes,
            remote,
            commits,
            diverged,
            pre_push_hook: false,
        })
    }

    /// jj replaces the server's commits without being asked to when a
    /// change was rewritten since: only with `force`. It's never blind: the
    /// server's has to be where it was last seen.
    fn push(&self, request: &PushRequest) -> Result<String, PushError> {
        let other = |e: String| PushError::Other(e);
        let PushRequest { branch, remote, .. } = request;
        if request.target != *branch {
            return Err(other(crate::cant(
                "push a bookmark under another name: rename it",
            )));
        }
        let info = self
            .outgoing(Some(branch), Some(remote), None)
            .map_err(other)?;
        if request.force.is_none() && info.diverged > 0 {
            return Err(PushError::Rejected(REJECTED.into()));
        }
        // Moved here and there since: ours, then.
        if request.force.is_some() && info.diverged > 0 {
            let all = self.bookmarks().map_err(other)?;
            let of = |r: Option<&str>| {
                all.iter()
                    .find(|b| b.name == *branch && b.remote.as_deref() == r)
            };
            if let Some(here) = of(None).filter(|b| b.at.len() > 1) {
                self.put(branch, &here.own(of(Some(remote))))
                    .map_err(other)?;
            }
        }
        let mut args = vec![
            "git".to_string(),
            "push".into(),
            format!("--remote={remote}"),
            format!("--bookmark={}", exact(branch)),
        ];
        match request.tags {
            None => {}
            Some(TagMode::All) => args.push("--tag=*".into()),
            Some(TagMode::Follow) => {
                let sent: Vec<&str> = info.commits.iter().map(|c| c.id.as_str()).collect();
                let tags = self.all_refs().map_err(other)?.into_iter();
                let tags = tags.filter(|r| r.kind == oxide_vcs::RefKind::Tag);
                let tags = tags.filter(|r| sent.contains(&r.commit.as_str()));
                args.extend(tags.map(|t| format!("--tag={}", exact(&t.name))));
            }
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run(How::Write, &args).map_err(refused)?;
        Ok(match info.commits.len() {
            0 => format!("{branch} is up to date"),
            1 => format!("Pushed 1 commit to {remote}/{branch}"),
            n => format!("Pushed {n} commits to {remote}/{branch}"),
        })
    }

    fn push_current(&self) -> Result<String, String> {
        let info = self.outgoing(None, None, None)?;
        let branch = info.branch.ok_or(
            "No bookmark is on the current change or the one before it: create one to push",
        )?;
        let remote = info.remote.ok_or("There's no server to push to")?;
        let request = PushRequest {
            remote,
            target: branch.clone(),
            branch,
            set_upstream: true,
            force: None,
            tags: None,
            no_verify: false,
        };
        self.push(&request).map_err(|e| match e {
            PushError::Rejected(e) | PushError::Other(e) => e,
        })
    }

    fn update_and_push(
        &self,
        request: &PushRequest,
        _method: UpdateMethod,
    ) -> Result<String, PushError> {
        self.fetch().map_err(PushError::Other)?;
        let PushRequest { branch, remote, .. } = request;
        let there = at_remote(branch, remote);
        // The changes the bookmark is on top of, and those on it.
        let own = format!("roots({there}..bookmarks({}))", exact(branch));
        let own = self.ids(&own).map_err(PushError::Other)?;
        if !own.is_empty() {
            let mut args = vec!["rebase", "--onto", &there];
            args.extend(own.iter().flat_map(|id| ["--source", id]));
            self.run(How::Write, &args).map_err(refused)?;
        }
        self.push(request)
    }

    /// At the server alone. jj deletes one there by deleting the one here,
    /// so that's put back after.
    fn delete_branch(&self, remote_branch: &str) -> Result<String, String> {
        let (remote, name) = split(remote_branch)?;
        let all = self.bookmarks()?;
        let here = all.iter().find(|b| b.remote.is_none() && b.name == name);
        let there = all
            .iter()
            .find(|b| b.remote.as_deref() == Some(remote) && b.name == name);
        let there = there.ok_or_else(|| format!("There's no {remote_branch}"))?;
        let on = format!("--remote={}", exact(remote));
        if !there.tracked {
            self.run(How::Write, &["bookmark", "track", &on, &exact(name)])?;
        }
        self.run(How::Write, &["bookmark", "delete", &exact(name)])?;
        let (at, which) = (format!("--remote={remote}"), exact(name));
        let push = ["git", "push", &at, "--bookmark", &which];
        let pushed = self.run(How::Write, &push);
        if let Some(here) = here {
            let back = ["bookmark", "set", "--allow-backwards", "-r", &here.at[0]];
            self.run(How::Write, &[&back[..], &["--", name]].concat())?;
        }
        pushed?;
        Ok(format!("Deleted {remote_branch}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_a_push_failed() {
        let moved = Failure("Warning: … unexpectedly moved on the remote:".into());
        assert!(matches!(refused(moved), PushError::Rejected(_)));
        let other = Failure("Won't push commit 1 since it has no description".into());
        assert!(matches!(refused(other), PushError::Other(_)));
    }
}
