//! Lore's branches. Making one switches to it, one is deleted by archiving
//! it, and there's a branch at the server with the same name, or none: no
//! upstream to choose.

use oxide_vcs::{
    BranchOps, BranchRef, Branches, Checkout, DeletedBranch, LocalChanges, NewBranch, Operation,
    Repository, Revision, Target,
};

use crate::cli::{self, Events, code};
use crate::{Lore, SERVER, cant, graph, lock};

/// A branch, here or at the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub id: String,
    /// The revision it's at; `None` before the first.
    pub tip: Option<String>,
}

pub fn listed(events: &Events) -> Vec<Branch> {
    let entries = events.all("branchListEntry");
    let entries = entries.filter(|b| b["archived"] != true);
    let mut out: Vec<Branch> = entries
        .filter_map(|b| {
            Some(Branch {
                name: b["name"].as_str()?.to_string(),
                id: b["id"].as_str()?.to_string(),
                tip: cli::id(&b["latest"]),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

impl Lore {
    /// The branches here.
    pub(crate) fn local(&self) -> Result<Vec<Branch>, String> {
        Ok(listed(&self.run(&["--offline", "branch", "list"])?))
    }

    fn local_branch(&self, name: &str) -> Result<Branch, String> {
        let found = self.local()?.into_iter().find(|b| b.name == name);
        found.ok_or_else(|| format!("There's no branch called {name}"))
    }

    /// The server's branch of that name, as last asked.
    pub(crate) fn on_server(&self, name: &str) -> Option<Branch> {
        let state = lock(&self.state);
        state.server.iter().find(|b| b.name == name).cloned()
    }

    /// How many commits `a` has that `b` hasn't.
    pub(crate) fn ahead(&self, a: &Branch, b: &Branch) -> Result<usize, String> {
        let tips = |b: &Branch| Vec::from_iter(b.tip.clone());
        Ok(self.commits(&tips(a), &tips(b), usize::MAX)?.len())
    }

    /// Switch to a branch, or to a revision of it.
    fn switch(
        &self,
        name: &str,
        revision: Option<&str>,
        changes: LocalChanges,
    ) -> Result<Checkout, String> {
        let mut args = vec!["branch", "switch"];
        match changes {
            LocalChanges::Refuse => {}
            LocalChanges::Discard => args.push("--reset"),
            LocalChanges::Carry => return Err(cant("carry local changes to another branch")),
        }
        args.extend(["--", name]);
        args.extend(revision);
        in_the_way(self.run(&args))
    }
}

/// A switch or sync that local changes kept from being made.
fn in_the_way(result: Result<Events, cli::Failure>) -> Result<Checkout, String> {
    match result {
        Ok(_) => Ok(Checkout::Done),
        Err(f) if f.code == code::LOCAL_CHANGES && !f.files.is_empty() => {
            Ok(Checkout::WouldOverwrite(f.files))
        }
        Err(f) => Err(f.into()),
    }
}

impl BranchOps for Lore {
    fn list(&self) -> Result<Branches, String> {
        let seen = self.last()?;
        let local = self.local()?;
        let server = lock(&self.state).server.clone();
        let tips: Vec<String> = local
            .iter()
            .chain(&server)
            .filter_map(|b| b.tip.clone())
            .collect();
        let times = self.named(&tips)?;
        let time = |tip: &str| times.iter().find(|c| c.id == tip).map_or(0, |c| c.time);
        let mut refs = Vec::new();
        for branch in &local {
            let upstream = server.iter().find(|b| b.name == branch.name);
            let (ahead, behind) = match upstream {
                Some(up) if up.tip != branch.tip => {
                    (self.ahead(branch, up)?, self.ahead(up, branch)?)
                }
                _ => (0, 0),
            };
            let commit = branch.tip.clone().unwrap_or_default();
            refs.push(BranchRef {
                name: branch.name.clone(),
                remote: false,
                upstream: upstream.map(|b| format!("{SERVER}/{}", b.name)),
                ahead: ahead as u32,
                behind: behind as u32,
                time: time(&commit),
                commit,
            });
        }
        for branch in &server {
            let commit = branch.tip.clone().unwrap_or_default();
            refs.push(BranchRef {
                name: format!("{SERVER}/{}", branch.name),
                remote: true,
                time: time(&commit),
                commit,
                ..Default::default()
            });
        }
        Ok(Branches {
            current: Some(seen.branch).filter(|b| !b.is_empty()),
            local: local.into_iter().map(|b| b.name).collect(),
            remote: server
                .iter()
                .map(|b| format!("{SERVER}/{}", b.name))
                .collect(),
            refs,
            tags: Vec::new(),
            head_commit: seen.current,
            operation: seen.merging.then_some(Operation::Merge),
            rebasing: None,
        })
    }

    fn checkout(&self, target: Target, changes: LocalChanges) -> Result<Checkout, String> {
        match target {
            Target::Local(name) => self.write(|| self.switch(name, None, changes)),
            // The branch here of the server's name, made if there's none,
            // and moved on if it has nothing of its own.
            Target::Remote(name) => {
                let name = oxide_vcs::local_name(name);
                let here = self.local()?.into_iter().find(|b| b.name == name);
                let behind = match (&here, self.on_server(name)) {
                    (Some(here), Some(there)) => {
                        here.tip != there.tip && self.ahead(here, &there)? == 0
                    }
                    _ => false,
                };
                self.write(|| {
                    let done = self.switch(name, None, changes)?;
                    if done != Checkout::Done || !behind {
                        return Ok(done);
                    }
                    in_the_way(self.run(&["sync"]))
                })
            }
            Target::Detached(name) => {
                let id = self.resolve(name)?;
                let mut args = vec!["sync"];
                match changes {
                    LocalChanges::Refuse => {}
                    LocalChanges::Discard => args.push("--reset"),
                    LocalChanges::Carry => {
                        return Err(cant("carry local changes to another revision"));
                    }
                }
                args.push(&id);
                self.write(|| in_the_way(self.run(&args)))
            }
        }
    }

    fn checkout_dropping_local(&self, _remote_branch: &str) -> Result<Checkout, String> {
        Err(cant("drop a branch's own commits"))
    }

    fn create(&self, branch: &NewBranch) -> Result<String, String> {
        let name = branch.name.as_str();
        if branch.overwrite && self.local()?.iter().any(|b| b.name == name) {
            return Err(cant("replace a branch with a new one"));
        }
        let seen = self.last()?;
        let from = match &branch.from {
            Some(from) => Some(self.resolve(from)?),
            None => None,
        };
        // Lore makes one from the current revision.
        let elsewhere = from.filter(|id| Some(id) != seen.current.as_ref());
        if elsewhere.is_some() && !branch.checkout {
            return Err(
                "Lore makes a branch from the current revision: check the new branch out to make it from another"
                    .into(),
            );
        }
        self.write(|| {
            if let Some(id) = &elsewhere {
                self.run(&["sync", id])?;
            }
            let made = self.run(&["branch", "create", "--", name]);
            if made.is_err() && elsewhere.is_some() {
                let _ = self.switch(&seen.branch, seen.current.as_deref(), LocalChanges::Refuse);
            }
            made?;
            if !branch.checkout {
                self.switch(&seen.branch, seen.current.as_deref(), LocalChanges::Refuse)?
                    .done()?;
            }
            Ok(format!("Created branch {name}"))
        })
    }

    fn renames(&self) -> bool {
        false
    }

    fn rename(&self, _from: &str, _to: &str, _unset_upstream: bool) -> Result<(), String> {
        Err(cant("rename a branch"))
    }

    /// Archived here alone: the server's stays.
    fn delete(&self, name: &str) -> Result<DeletedBranch, String> {
        let branch = self.local_branch(name)?;
        let server = lock(&self.state).server.clone();
        let upstream = server.iter().find(|b| b.name == name);
        let upstream = upstream.map(|b| format!("{SERVER}/{}", b.name));
        let others = self.local()?.into_iter().filter(|b| b.name != name);
        let kept: Vec<String> = others.chain(server).filter_map(|b| b.tip).collect();
        let own = self.commits(&Vec::from_iter(branch.tip.clone()), &kept, 1)?;
        self.write(|| self.run(&["--offline", "branch", "archive", "--", name]))?;
        lock(&self.state)
            .archived
            .insert(name.to_string(), branch.id);
        Ok(DeletedBranch {
            name: name.to_string(),
            tip: branch.tip.unwrap_or_default(),
            unmerged: !own.is_empty(),
            upstream,
        })
    }

    fn restore(&self, branch: &DeletedBranch) -> Result<(), String> {
        let id = lock(&self.state).archived.get(&branch.name).cloned();
        let id = id.ok_or_else(|| format!("{} can't be restored any more", branch.name))?;
        let seen = self.last()?;
        self.write(|| {
            // With its id it comes back as it was, and is switched to;
            // unless the server still has it: then by switching to it, at
            // the server's revision.
            let made = self.run(&["branch", "create", "--id", &id, "--", &branch.name]);
            match made {
                Err(f) if f.code == code::BRANCH_EXISTS => {
                    self.run(&["branch", "switch", "--", &branch.name])?;
                }
                made => {
                    made?;
                }
            }
            self.switch(&seen.branch, seen.current.as_deref(), LocalChanges::Refuse)?
                .done()?;
            if self.local_branch(&branch.name)?.tip.as_ref() != Some(&branch.tip) {
                let args = ["branch", "reset", "--branch", &branch.name, &branch.tip];
                self.run(&args)?;
            }
            Ok(())
        })
    }
}

impl Lore {
    /// The server's branches asked for again, and what's new in them read.
    pub(crate) fn ask_server(&self) -> Result<Vec<Branch>, String> {
        let mut server = listed(&self.run(&["branch", "list", "--remote"])?);
        // The list is a second or so behind a push; one branch's isn't.
        let here = self.local()?;
        let now = graph::at_once(&here, |b| self.run(&["branch", "info", "--", &b.name]));
        for (branch, info) in here.into_iter().zip(now) {
            let info = info?;
            let tip = info.first("branchInfo");
            let Some(tip) = tip.and_then(|i| cli::id(&i["latestRemote"])) else {
                continue;
            };
            server.retain(|b| b.name != branch.name);
            server.push(Branch {
                tip: Some(tip),
                ..branch
            });
        }
        server.sort_by(|a, b| a.name.cmp(&b.name));
        let tips: Vec<String> = server.iter().filter_map(|b| b.tip.clone()).collect();
        self.named(&tips)?;
        lock(&self.state).server = server.clone();
        Ok(server)
    }

    /// The current branch, and the server's of its name.
    pub(crate) fn both(&self) -> Result<(Branch, Option<Branch>), String> {
        let name = self.last()?.branch;
        let mut here = self.local_branch(&name)?;
        // Where the files are: an older revision may be checked out.
        here.tip = self.id_at(&Revision::Current)?;
        let there = self.on_server(&name);
        Ok((here, there))
    }
}
