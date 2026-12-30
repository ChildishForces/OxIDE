//! Lore's server. A clone has one, which keeps the branches of its own by
//! name; there's no fetch, only asking what's there.

use std::path::PathBuf;

use oxide_vcs::{
    PushError, PushInfo, PushRequest, Remote, Repository, StatusKind, UpdateMethod, UpdateOptions,
    Updated,
};

use crate::cli::{self, code};
use crate::{Lore, SERVER, cant, given, lock};

/// What an update that stopped on conflicts says.
pub const CONFLICTS: &str = "The merge has conflicts to resolve";

const NO_REBASE: &str = "Lore merges the server's commits: it can't rebase onto them";

/// The most outgoing commits read.
const LISTED: usize = 1000;

impl Lore {
    /// Bring in the server's revisions of the current branch.
    fn sync(&self) -> Result<(), String> {
        self.write(|| {
            let changed = self.last()?.files.into_iter();
            let changed = changed.filter(|f| !f.staged && f.from.is_none());
            let changed: Vec<String> = changed.map(|f| given(&f.path)).collect();
            let events = self.run(&["sync"])?;
            // A merge forgets what was marked as changed.
            cli::run_paths(
                &self.root,
                &["--offline", "dirty", "--check-dirty"],
                &changed,
            )?;
            // Without a server it goes to the latest revision it knows, and
            // says it worked.
            let target = events.first("revisionSyncTarget");
            if target.is_some_and(|t| t["remoteAvailable"] == 0) {
                return Err("Lore's server can't be reached".into());
            }
            // It says it worked with conflicts, too.
            let conflicts = events.all("branchMergeConflictFile");
            let files: Vec<&str> = conflicts.filter_map(|f| f["path"].as_str()).collect();
            match files.is_empty() {
                true => Ok(()),
                false => Err(format!("{CONFLICTS}: {}", files.join(", "))),
            }
        })
    }
}

impl Remote for Lore {
    fn addresses(&self) -> Result<Vec<(String, String)>, String> {
        let url = self.setting("remote_url");
        Ok(url.map(|u| (SERVER.to_string(), u)).into_iter().collect())
    }

    fn fetch(&self) -> Result<String, String> {
        let branches = self.ask_server()?.len();
        Ok(format!("The server has {branches} branches"))
    }

    fn incoming_conflicts(&self) -> Vec<PathBuf> {
        let find = || -> Result<Vec<PathBuf>, String> {
            let (here, there) = self.both()?;
            let tips = there.and_then(|b| b.tip);
            let new = self.commits(&Vec::from_iter(tips), &Vec::from_iter(here.tip), 1000)?;
            let mut out = Vec::new();
            for file in self.last()?.files {
                if file.kind == StatusKind::Untracked {
                    continue;
                }
                let path = cli::absolute(&self.root, &file.path);
                for commit in &new {
                    if self
                        .commit_files(&commit.id)?
                        .iter()
                        .any(|f| f.path == path)
                    {
                        out.push(path);
                        break;
                    }
                }
            }
            Ok(out)
        };
        find().unwrap_or_default()
    }

    fn update(&self, options: &UpdateOptions) -> Result<Updated, String> {
        if options.method == UpdateMethod::Rebase {
            return Err(NO_REBASE.into());
        }
        if options.shelf.is_some() {
            return Err(cant("shelve local changes"));
        }
        let before = self.last()?;
        self.sync()?;
        self.ask_server()?;
        let after = self.last()?;
        let (old, new) = (before.current, after.current);
        let mut updated = Updated {
            branch: after.branch,
            before: old.clone().unwrap_or_default(),
            after: new.clone().unwrap_or_default(),
            ..Default::default()
        };
        if let Some(new) = new.filter(|new| Some(new) != old.as_ref()) {
            updated.commits = self.commits(
                std::slice::from_ref(&new),
                &Vec::from_iter(old.clone()),
                1000,
            )?;
            updated.files = match &old {
                Some(old) => self.files_between(old, &new)?,
                None => Vec::new(),
            };
        }
        Ok(updated)
    }

    fn pull(&self) -> Result<String, String> {
        let updated = self.update(&UpdateOptions::default())?;
        Ok(match updated.commits.len() {
            0 => "Already up to date".into(),
            n => format!("{n} commits brought in"),
        })
    }

    fn update_branch(&self, name: &str) -> Result<String, String> {
        if self.last()?.branch == name {
            return self.pull();
        }
        self.ask_server()?;
        let here = self.local()?.into_iter().find(|b| b.name == name);
        let here = here.ok_or_else(|| format!("There's no branch called {name}"))?;
        let there = self.on_server(name);
        let there = there.ok_or_else(|| format!("The server has no branch called {name}"))?;
        let Some(tip) = there.tip.clone().filter(|_| here.tip != there.tip) else {
            return Ok(format!("{name} is up to date"));
        };
        if self.ahead(&here, &there)? > 0 {
            return Err(format!(
                "{name} has commits the server hasn't: check it out to update it"
            ));
        }
        self.write(|| self.run(&["branch", "reset", "--branch", name, &tip]))?;
        Ok(format!("{name} moved on to {}", &tip[..tip.len().min(8)]))
    }

    fn outgoing(
        &self,
        branch: Option<&str>,
        _remote: Option<&str>,
        target: Option<&str>,
    ) -> Result<PushInfo, String> {
        // What was last heard, if the server can't be asked.
        let _ = self.ask_server();
        let name = match branch {
            Some(name) => name.to_string(),
            None => self.last()?.branch,
        };
        if target.is_some_and(|t| t != name) {
            return Err(OWN_NAME.into());
        }
        let here = self.local()?.into_iter().find(|b| b.name == name);
        let here = here.ok_or_else(|| format!("There's no branch called {name}"))?;
        let there = self.on_server(&name);
        // A branch new to the server: what no other there has.
        let known: Vec<String> = match &there {
            Some(b) => b.tip.clone().into_iter().collect(),
            None => {
                let server = lock(&self.state).server.clone();
                server.into_iter().filter_map(|b| b.tip).collect()
            }
        };
        let diverged = match &there {
            Some(there) => self.ahead(there, &here)?,
            None => 0,
        };
        let has_server = !self.addresses()?.is_empty();
        // One over what's listed, to know whether there are more.
        let mut commits = self.commits(&Vec::from_iter(here.tip), &known, LISTED + 1)?;
        let more = commits.len() > LISTED;
        commits.truncate(LISTED);
        Ok(PushInfo {
            commits,
            more,
            branch: Some(name.clone()),
            remotes: has_server.then(|| SERVER.to_string()).into_iter().collect(),
            remote: has_server.then(|| SERVER.to_string()),
            target: name,
            has_upstream: there.is_some(),
            target_exists: there.is_some(),
            diverged,
            pre_push_hook: false,
        })
    }

    fn push(&self, request: &PushRequest) -> Result<String, PushError> {
        if request.force.is_some() {
            return Err(PushError::Other(cant("replace the server's commits")));
        }
        if request.tags.is_some() {
            return Err(PushError::Other(cant("push tags: it has none")));
        }
        if request.target != request.branch {
            return Err(PushError::Other(OWN_NAME.into()));
        }
        let name = request.branch.as_str();
        self.write(|| self.run(&["push", "--", name]))
            .map_err(|f| match f.code {
                code::MOVED_ON => PushError::Rejected(f.message),
                _ => PushError::Other(f.into()),
            })?;
        let _ = self.ask_server();
        Ok(format!("Pushed {name} to {SERVER}/{name}"))
    }

    fn push_current(&self) -> Result<String, String> {
        let name = self.last()?.branch;
        self.push(&request(&name)).map_err(|e| match e {
            PushError::Rejected(m) | PushError::Other(m) => m,
        })
    }

    fn update_and_push(
        &self,
        request: &PushRequest,
        method: UpdateMethod,
    ) -> Result<String, PushError> {
        if self.last().map_err(PushError::Other)?.branch != request.branch {
            return Err(PushError::Other(format!(
                "Check {} out to update it",
                request.branch
            )));
        }
        let options = UpdateOptions {
            method,
            shelf: None,
        };
        self.update(&options).map_err(PushError::Other)?;
        self.push(request)
    }

    /// Lore archives a branch here along with the server's: with one here,
    /// it's left to the user.
    fn delete_branch(&self, remote_branch: &str) -> Result<String, String> {
        let name = oxide_vcs::local_name(remote_branch);
        if self.local()?.iter().any(|b| b.name == name) {
            return Err(format!(
                "Lore would delete the local {name} too: delete that first"
            ));
        }
        self.write(|| self.run(&["branch", "archive", "--remote", "--", name]))?;
        // The server goes on listing it for a second or so.
        lock(&self.state).server.retain(|b| b.name != name);
        Ok(format!("Deleted {SERVER}/{name}"))
    }
}

const OWN_NAME: &str = "Lore pushes a branch to the server's of the same name";

pub(crate) fn request(name: &str) -> PushRequest {
    PushRequest {
        remote: SERVER.into(),
        branch: name.into(),
        target: name.into(),
        set_upstream: false,
        force: None,
        tags: None,
        no_verify: false,
    }
}
