//! jj's bookmarks, as the branches the workbench shows. None is current in
//! jj, and none moves as changes are made: the one called current here is
//! on the current change, or on the one before it.

use oxide_vcs::{
    BranchOps, BranchRef, Branches, Checkout, DeletedBranch, LocalChanges, NewBranch, Ref, RefKind,
    Target, local_name,
};

use crate::cli::{How, json, quoted};
use crate::{BEFORE, Jj, id, union};

/// What jj calls Git's own branches in a repository that's Git's too.
const GIT: &str = "git";

/// A bookmark or tag, with how far a server's is from the one here.
const LISTED: &str = r#"json({"name"=>name,"remote"=>remote,"at"=>added_targets.map(|c| c.commit_id()),"tracked"=>tracked,"conflict"=>conflict})++"\t"++if(tracked,tracking_ahead_count.lower()++" "++tracking_behind_count.lower())++"\t"++if(present && !conflict,normal_target.author().timestamp().format("%s"))++"\n""#;

/// A bookmark, here or at a server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bookmark {
    pub name: String,
    /// The server's name; `None`: it's here.
    pub remote: Option<String>,
    /// Where it is: several places if it was moved here and there.
    pub at: Vec<String>,
    /// The one here follows it.
    pub tracked: bool,
    /// The commits it has that the one here hasn't, and the other way.
    pub ahead: u32,
    pub behind: u32,
    pub time: i64,
}

impl Bookmark {
    fn tip(&self) -> String {
        self.at.first().cloned().unwrap_or_default()
    }

    /// Where it was put here, as a revset: one moved here and at `server`
    /// since is in both places.
    pub fn own(&self, server: Option<&Bookmark>) -> String {
        let theirs = server.map(|b| b.at.as_slice()).unwrap_or_default();
        let mut own = self.at.clone();
        if own.len() > 1 {
            own.retain(|id| !theirs.contains(id));
        }
        union(&own)
    }

    /// As the workbench writes it.
    pub fn full(&self) -> String {
        match &self.remote {
            Some(remote) => format!("{remote}/{}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Exactly this bookmark or tag, as a pattern.
pub(crate) fn exact(name: &str) -> String {
    format!("exact:{}", quoted(name))
}

/// A server's bookmark, as a revset.
pub(crate) fn at_remote(name: &str, remote: &str) -> String {
    format!("{}@{}", quoted(name), quoted(remote))
}

impl Jj {
    fn listed(&self, what: &str) -> Result<Vec<Bookmark>, String> {
        let said = self.run(How::Seen, &[what, "list", "--all-remotes", "-T", LISTED])?;
        let text = String::from_utf8_lossy(&said.out).into_owned();
        let mut out = Vec::new();
        for line in text.lines() {
            let mut fields = line.split('\t');
            let first = fields.next().unwrap_or("").as_bytes().to_vec();
            let first = json(&crate::cli::Said {
                out: first,
                ..Default::default()
            })?;
            let Some(first) = first.first() else { continue };
            let counts = fields.next().unwrap_or("").split_once(' ');
            let count = |n: Option<&str>| n.and_then(|n| n.parse().ok()).unwrap_or(0);
            let remote = first["remote"].as_str().map(str::to_string);
            if remote.as_deref() == Some(GIT) {
                continue;
            }
            let at: Vec<String> = first["at"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(id)
                .collect();
            // One deleted here and not yet at the server is still listed.
            if at.is_empty() {
                continue;
            }
            out.push(Bookmark {
                name: first["name"].as_str().unwrap_or("").to_string(),
                remote,
                at,
                tracked: first["tracked"] == true,
                ahead: count(counts.map(|c| c.0)),
                behind: count(counts.map(|c| c.1)),
                time: fields.next().and_then(|t| t.parse().ok()).unwrap_or(0),
            });
        }
        Ok(out)
    }

    pub(crate) fn bookmarks(&self) -> Result<Vec<Bookmark>, String> {
        self.listed("bookmark")
    }

    pub(crate) fn all_refs(&self) -> Result<Vec<Ref>, String> {
        let bookmarks = self.bookmarks()?.into_iter().map(|b| Ref {
            name: b.full(),
            commit: b.tip(),
            kind: match b.remote {
                Some(_) => RefKind::Remote,
                None => RefKind::Local,
            },
        });
        let mut out: Vec<Ref> = bookmarks.collect();
        let tags = self.listed("tag")?.into_iter();
        out.extend(tags.filter(|t| t.remote.is_none()).map(|t| Ref {
            commit: t.tip(),
            name: t.name,
            kind: RefKind::Tag,
        }));
        Ok(out)
    }

    /// The bookmark on the current change, else on the one before it.
    pub(crate) fn current_bookmark(&self, all: &[Bookmark]) -> Result<Option<String>, String> {
        let now = self.ids("@")?;
        let on = |ids: &[String]| {
            let mut here = all.iter().filter(|b| b.remote.is_none());
            let found = here.find(|b| b.at.iter().any(|at| ids.contains(at)));
            found.map(|b| b.name.clone())
        };
        match on(&now) {
            Some(name) => Ok(Some(name)),
            None => Ok(on(&self.ids(BEFORE)?)),
        }
    }

    fn local(&self, name: &str) -> Result<Bookmark, String> {
        let mut all = self.bookmarks()?.into_iter();
        let found = all.find(|b| b.remote.is_none() && b.name == name);
        found.ok_or_else(|| format!("There's no bookmark called {name}"))
    }

    /// Start a change on `revset`. The current one keeps its files; if it
    /// was empty and had no description, jj drops it.
    fn start_from(&self, revset: &str) -> Result<Checkout, String> {
        self.run(How::Write, &["new", revset])?;
        Ok(Checkout::Done)
    }

    /// Put a bookmark somewhere, made if there's none.
    pub(crate) fn put(&self, name: &str, revset: &str) -> Result<(), String> {
        let at = ["bookmark", "set", "--allow-backwards", "-r", revset];
        self.run(How::Write, &[&at[..], &["--", name]].concat())?;
        Ok(())
    }

    fn track(&self, name: &str, remote: &str, on: bool) -> Result<(), String> {
        let word = if on { "track" } else { "untrack" };
        let remote = format!("--remote={}", exact(remote));
        self.run(How::Write, &["bookmark", word, &remote, &exact(name)])?;
        Ok(())
    }
}

/// `origin/feat/x` as the server and the bookmark.
pub(crate) fn split(remote_branch: &str) -> Result<(&str, &str), String> {
    let split = remote_branch.split_once('/');
    split.ok_or_else(|| format!("{remote_branch} doesn't name a server's bookmark"))
}

impl BranchOps for Jj {
    fn list(&self) -> Result<Branches, String> {
        let all = self.bookmarks()?;
        let current = self.current_bookmark(&all)?;
        let head_commit = self.before()?;
        let mut out = Branches {
            current,
            head_commit,
            ..Default::default()
        };
        for b in &all {
            let follows = |r: &&Bookmark| r.remote.is_some() && r.tracked && r.name == b.name;
            let upstream = match b.remote {
                Some(_) => None,
                None => all.iter().find(follows),
            };
            // Counted from the server's side; not at all by jj for one
            // moved here and there.
            let (ahead, behind) = match upstream {
                Some(up) if b.at.len() > 1 => {
                    let (here, there) = (b.own(upstream), union(&up.at));
                    let count = |set: String| self.ids(&set).map(|ids| ids.len() as u32);
                    (
                        count(format!("({there})..({here})"))?,
                        count(format!("({here})..({there})"))?,
                    )
                }
                Some(up) => (up.behind, up.ahead),
                None => (0, 0),
            };
            out.refs.push(BranchRef {
                name: b.full(),
                remote: b.remote.is_some(),
                upstream: upstream.map(Bookmark::full),
                ahead,
                behind,
                commit: b.tip(),
                time: b.time,
            });
            match b.remote {
                Some(_) => out.remote.push(b.full()),
                None => out.local.push(b.name.clone()),
            }
        }
        let tags = self.listed("tag")?.into_iter();
        let tags = tags.filter(|t| t.remote.is_none());
        out.tags = tags.map(|t| t.name).collect();
        Ok(out)
    }

    /// A new change on it: local changes stay in the change they're in, so
    /// nothing is ever in the way.
    fn checkout(&self, target: Target, _changes: LocalChanges) -> Result<Checkout, String> {
        match target {
            Target::Local(name) => self.start_from(&quoted(name)),
            Target::Detached(name) => self.start_from(&self.live(name)?),
            Target::Remote(full) => {
                let (remote, name) = split(full)?;
                let all = self.bookmarks()?;
                let here = all.iter().find(|b| b.remote.is_none() && b.name == name);
                let there = at_remote(name, remote);
                if here.is_some() {
                    let own = format!("{there}..bookmarks({})", exact(name));
                    if !self.ids(&own)?.is_empty() {
                        return Ok(Checkout::LocalAhead {
                            local: name.to_string(),
                        });
                    }
                    self.put(name, &there)?;
                }
                let tracked = all
                    .iter()
                    .any(|b| b.name == name && b.remote.as_deref() == Some(remote) && b.tracked);
                if !tracked {
                    self.track(name, remote, true)?;
                }
                self.start_from(&quoted(name))
            }
        }
    }

    fn checkout_dropping_local(&self, remote_branch: &str) -> Result<Checkout, String> {
        let (remote, name) = split(remote_branch)?;
        self.put(name, &at_remote(name, remote))?;
        self.start_from(&quoted(local_name(remote_branch)))
    }

    /// With no place given: on the current change if anything's in it, so
    /// that it goes along, else on the one before.
    fn create(&self, branch: &NewBranch) -> Result<String, String> {
        let name = branch.name.as_str();
        let at = match &branch.from {
            Some(from) => self.live(from)?,
            None => {
                self.run(How::Write, &["status"])?;
                format!("coalesce(@ ~ empty(), @ & description(regex:\".\"), {BEFORE}, @)")
            }
        };
        if branch.overwrite {
            self.put(name, &at)?;
        } else {
            self.run(How::Write, &["bookmark", "create", "-r", &at, "--", name])?;
        }
        if branch.checkout && branch.from.is_some() {
            self.start_from(&quoted(name))?;
        }
        Ok(format!("Created bookmark {name}"))
    }

    fn rename(&self, from: &str, to: &str, unset_upstream: bool) -> Result<(), String> {
        let all = self.bookmarks()?;
        let followed = all.iter().filter(|b| b.name == from && b.tracked);
        let followed: Vec<String> = followed.filter_map(|b| b.remote.clone()).collect();
        self.run(How::Write, &["bookmark", "rename", "--", from, to])?;
        // jj goes on following the server's of the old name, to delete it
        // there with the next push: only if that's wanted.
        if unset_upstream {
            for remote in followed {
                self.track(from, &remote, false)?;
            }
        }
        Ok(())
    }

    /// Here alone: jj would delete the server's too at the next push, so
    /// it stops following that first.
    fn delete(&self, name: &str) -> Result<DeletedBranch, String> {
        let bookmark = self.local(name)?;
        let all = self.bookmarks()?;
        let followed: Vec<&Bookmark> = all
            .iter()
            .filter(|b| b.name == name && b.remote.is_some() && b.tracked)
            .collect();
        let kept: Vec<String> = all
            .iter()
            .filter(|b| b.remote.is_some() || b.name != name)
            .flat_map(|b| b.at.clone())
            .chain(["@".to_string()])
            .collect();
        let own = format!("({})..({})", kept.join("|"), bookmark.at.join("|"));
        let unmerged = !self.ids(&own)?.is_empty();
        for b in &followed {
            self.track(name, b.remote.as_deref().unwrap_or_default(), false)?;
        }
        self.run(How::Write, &["bookmark", "delete", &exact(name)])?;
        Ok(DeletedBranch {
            name: name.to_string(),
            tip: bookmark.tip(),
            unmerged,
            upstream: followed.first().map(|b| b.full()),
        })
    }

    fn restore(&self, branch: &DeletedBranch) -> Result<(), String> {
        let at = ["bookmark", "create", "-r", &branch.tip, "--", &branch.name];
        self.run(How::Write, &at)?;
        match &branch.upstream {
            Some(upstream) => self.track(&branch.name, split(upstream)?.0, true),
            None => Ok(()),
        }
    }
}
