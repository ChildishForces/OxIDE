//! Lore's locks. The server keeps them, a branch's own, by the path; it
//! refuses a lock another has, but not a push of the file, so they tell
//! people and don't stop them.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use oxide_vcs::locks::{Lock, Locks, Owner};

use crate::cli::{self, Events, code};
use crate::{Lore, lock};

/// Whom a server without sign-in says every lock is held by.
const UNKNOWN: &str = "<unknown>";
/// How long one subscription lasts. A server that starts again leaves
/// `lore` running but hearing nothing, and says nothing of it, so what's
/// shown can be this old (D-1798487333). If OxIDE is killed, its `lore` is gone by
/// then too.
const SUBSCRIBED: Duration = Duration::from_secs(60);
/// How long to wait before asking a server again that didn't answer, at
/// first and at most.
const WAIT: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(600);

/// A `lockFileQuery` event's path, owner and time.
fn held(events: &Events) -> Vec<(String, String, Option<i64>)> {
    let all = events.all("lockFileQuery").filter_map(|l| {
        let owner = l["owner"].as_str().unwrap_or(UNKNOWN);
        let since = l["lockedAt"].as_i64().filter(|t| *t > 0);
        let path = l["path"].as_str()?.to_string();
        Some((path, owner.to_string(), since.map(|t| t / 1000)))
    });
    all.collect()
}

impl Lore {
    /// The user's id on the server, and the names of `owners`, as many as
    /// it says. One without sign-in knows only what the clone calls the
    /// user.
    fn people(&self, owners: &[String]) -> Result<Option<String>, String> {
        let info = match self.run(&["auth", "info"]) {
            Ok(events) => events,
            Err(f) if f.code == code::NOT_SUPPORTED => return Ok(self.identity()),
            Err(f) => return Err(f.into()),
        };
        let me = info.first("authUserInfo").and_then(|i| i["id"].as_str());
        let me = me.map(str::to_string);
        let mut names = lock(&self.state).names.clone();
        let new = owners.iter().filter(|o| {
            Some(*o) != me.as_ref() && o.as_str() != UNKNOWN && !names.contains_key(*o)
        });
        let new: Vec<&str> = new.map(String::as_str).collect();
        if !new.is_empty() {
            let args = [&["auth", "info", "--"], &new[..]].concat();
            // Without the names, the ids are shown.
            let said = self.run(&args).unwrap_or_default();
            for i in said.all("authUserInfo") {
                if let (Some(id), Some(name)) = (i["id"].as_str(), i["name"].as_str())
                    && !name.is_empty()
                {
                    names.insert(id.to_string(), name.to_string());
                }
            }
            lock(&self.state).names = names;
        }
        Ok(me)
    }

    /// `why`, or who has one of `files`, if that's it.
    fn refused(&self, files: &[PathBuf], why: String, then: &str) -> String {
        let locks = self.list().unwrap_or_default();
        let theirs = locks.iter().find_map(|l| match &l.owner {
            Owner::Other(who) if files.contains(&l.path) => Some((&l.path, who)),
            _ => None,
        });
        match theirs {
            Some((path, who)) => {
                let name = path.strip_prefix(&self.root).unwrap_or(path);
                format!("{} is locked by {who}{then}", name.display())
            }
            None => why,
        }
    }
}

impl Locks for Lore {
    fn list(&self) -> Result<Vec<Lock>, String> {
        let branch = self.last()?.branch;
        if branch.is_empty() {
            return Ok(Vec::new());
        }
        let events = self.run(&["lock", "query", &format!("--branch={branch}")])?;
        let held = held(&events);
        if held.is_empty() {
            return Ok(Vec::new());
        }
        let mut owners: Vec<String> = held.iter().map(|h| h.1.clone()).collect();
        owners.sort();
        owners.dedup();
        let me = self.people(&owners)?;
        let names = lock(&self.state).names.clone();
        let locks = held.into_iter().map(|(path, owner, since)| Lock {
            path: cli::absolute(&self.root, &path),
            owner: match owner {
                o if o == UNKNOWN => Owner::Unknown,
                o if Some(&o) == me.as_ref() => Owner::Me,
                o => Owner::Other(names.get(&o).cloned().unwrap_or(o)),
            },
            since,
        });
        Ok(locks.collect())
    }

    fn lock(&self, files: &[PathBuf]) -> Result<(), String> {
        let paths = self.rels(files.iter())?;
        let done = cli::run_paths(&self.root, &["lock", "acquire"], &paths);
        done.map(|_| ()).map_err(|f| match f.code {
            code::NODE_NOT_FOUND => "Lore locks only files that have been committed".into(),
            _ => self.refused(files, f.into(), ""),
        })
    }

    fn unlock(&self, files: &[PathBuf]) -> Result<(), String> {
        let paths = self.rels(files.iter())?;
        // Forced: a file deleted since can be let go too. Whose lock it is
        // is still the server's to check.
        let done = cli::run_paths(&self.root, &["--force", "lock", "release"], &paths);
        let then = ", and the server lets only them or an administrator unlock it";
        done.map(|_| ())
            .map_err(|f| self.refused(files, f.into(), then))
    }

    fn watch(&self, changed: Box<dyn Fn() + Send>) -> Box<dyn Send> {
        Box::new(watch(&self.root, SUBSCRIBED, WAIT, changed))
    }
}

/// Subscribe for `lasts` at a time, and `wait` after one that failed.
pub(crate) fn watch(
    root: &Path,
    lasts: Duration,
    wait: Duration,
    changed: Box<dyn Fn() + Send>,
) -> Watch {
    let shared = Arc::new(Shared::default());
    let (root, watched) = (root.to_path_buf(), shared.clone());
    let thread = std::thread::Builder::new().name("lore-locks".into());
    // Without a thread to spare, locks are read when asked for.
    let _ = thread.spawn(move || watched.follow(&root, lasts, wait, &*changed));
    Watch(shared)
}

/// A subscription to the server's notifications; dropped, it ends.
pub(crate) struct Watch(Arc<Shared>);

impl Drop for Watch {
    fn drop(&mut self) {
        let mut now = lock(&self.0.now);
        now.stopped = true;
        if let Some(child) = &mut now.child {
            let _ = child.kill();
        }
        self.0.wake.notify_all();
    }
}

#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    wake: Condvar,
}

#[derive(Default)]
struct Now {
    stopped: bool,
    child: Option<Child>,
}

impl Shared {
    /// Subscribe again and again, until stopped.
    fn follow(&self, root: &Path, lasts: Duration, first: Duration, changed: &dyn Fn()) {
        let mut wait = first;
        loop {
            let began = Instant::now();
            let heard = self.subscribe(root, lasts, changed);
            if heard && began.elapsed() > first {
                // It lasted; straight on with the next.
                wait = first;
                continue;
            }
            let now = lock(&self.now);
            let sleep = self.wake.wait_timeout_while(now, wait, |n| !n.stopped);
            let (now, _) = sleep.unwrap_or_else(|e| e.into_inner());
            if now.stopped {
                return;
            }
            wait = (wait * 2).min(LONGEST);
        }
    }

    /// One subscription, to its end. Whether the server took it.
    fn subscribe(&self, root: &Path, lasts: Duration, changed: &dyn Fn()) -> bool {
        let output = {
            let mut now = lock(&self.now);
            if now.stopped {
                return false;
            }
            let seconds = lasts.as_secs().to_string();
            let mut command = cli::command(root, &["notification", "subscribe", &seconds]);
            command.stdout(Stdio::piped()).stderr(Stdio::null());
            let Ok(mut child) = command.spawn() else {
                return false;
            };
            let output = child.stdout.take();
            now.child = Some(child);
            output
        };
        let mut heard = false;
        for line in output
            .map(BufReader::new)
            .into_iter()
            .flat_map(|o| o.lines())
        {
            let Ok(line) = line else {
                break;
            };
            let events = Events::parse(&line);
            let is = |name| events.first(name).is_some();
            if is("notificationSubscribed") {
                heard = true;
                // Whatever changed while there was none.
                changed();
            } else if is("notificationResourceLocked") || is("notificationResourceUnlocked") {
                changed();
            }
        }
        if let Some(mut child) = lock(&self.now).child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_are_read_from_a_query() {
        let events = Events::parse(concat!(
            r#"{"tagName":"lockFileQueryBegin","data":{"count":2}}"#,
            "\n",
            r#"{"tagName":"lockFileQuery","data":{"branch":"e7","path":"maps/a.umap","owner":"ann","lockedAt":1798469575936}}"#,
            "\n",
            r#"{"tagName":"lockFileQuery","data":{"branch":"e7","path":"b.png","owner":"<unknown>","lockedAt":0}}"#,
        ));
        let expected = [
            ("maps/a.umap".into(), "ann".into(), Some(1_798_469_575)),
            ("b.png".into(), UNKNOWN.into(), None),
        ];
        assert_eq!(held(&events), expected);
    }
}
