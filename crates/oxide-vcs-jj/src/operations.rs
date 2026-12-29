//! jj's operation log, and undoing.
//!
//! `jj undo` isn't used. jj records the files as they are, as an operation
//! of its own, whenever a command finds them edited, so the last operation
//! is often the user's typing, and undoing that puts the files back. Here
//! those aren't told of, and the ones after what's undone are kept.

use std::path::{Path, PathBuf};

use oxide_vcs::{Logged, Operations};
use serde_json::Value;

use crate::cli::{self, How, json};
use crate::merging::Folder;
use crate::{Jj, moment};

const OPERATION: &str = r#"json({"id"=>id,"text"=>description,"time"=>time.end().format("%s %z"),"snapshot"=>snapshot,"root"=>root,"parents"=>parents.map(|p| p.id()),"args"=>attributes})++"\n""#;
/// The most looked through.
const MANY: &str = "2000";
const RESTORED: &str = "restore to operation ";
/// What isn't undone. Going back past one leaves the server's bookmarks as
/// they are: the server still has what was pushed, and a remote's name and
/// address aren't on record, so they'd be some other remote's.
const STAY: [&str; 4] = [
    PUSH,
    "add git remote ",
    "remove git remote ",
    "rename git remote ",
];
const PUSH: &str = "push ";
/// All that `jj op diff` says changed when only the server's bookmarks did.
const SERVERS: [&str; 3] = [
    "Changed commits:",
    "Changed remote bookmarks:",
    "Changed remote tags:",
];

/// An operation, those that take in edits too.
struct Entry {
    id: String,
    text: String,
    parents: Vec<String>,
    edits: bool,
    logged: Logged,
}

impl Entry {
    /// Undoing takes it back, or goes past it to do so.
    fn taken(&self) -> bool {
        !self.edits && !self.logged.stays
    }

    /// It may only be about the server's bookmarks.
    fn of_server(&self) -> bool {
        ["fetch from git remote", "track remote", "untrack remote"]
            .iter()
            .any(|w| self.text.starts_with(w))
    }
}

/// `text` with its long ids cut to eight characters, and a capital.
fn readable(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.lines().next().unwrap_or("").split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let id = word.len() >= 32 && word.bytes().all(|b| b.is_ascii_hexdigit());
        let word = if id { &word[..8] } else { word };
        match (i, word.chars().next()) {
            (0, Some(first)) => {
                out.extend(first.to_uppercase());
                out.push_str(&word[first.len_utf8()..]);
            }
            _ => out.push_str(word),
        }
    }
    out
}

/// The command line as it'd be typed, without what OxIDE always adds.
fn command(args: &str) -> String {
    let line = args.trim().strip_prefix("args: ").unwrap_or("").to_string();
    let ours = " --no-pager '--color=never' --config 'ui.log-word-wrap=false'";
    let words: Vec<&str> = line.split_whitespace().collect();
    words.join(" ").replacen(ours, "", 1)
}

fn entry(v: &Value) -> Entry {
    let text = |name: &str| v[name].as_str().unwrap_or("").to_string();
    let (time, offset) = moment(&text("time"));
    let parents = v["parents"].as_array().into_iter().flatten();
    let what = text("text");
    Entry {
        id: text("id"),
        parents: parents
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        edits: v["snapshot"] == true,
        logged: Logged {
            id: text("id"),
            what: readable(&what),
            command: command(&text("args")),
            time,
            offset,
            undo: what.contains(RESTORED),
            first: v["root"] == true || what.starts_with("add workspace "),
            stays: STAY.iter().any(|w| what.starts_with(w)),
        },
        text: what,
    }
}

/// The newest that hasn't been taken back. `empty`: whether nothing's left
/// of one to take back once the server's bookmarks stay as they are.
fn last(all: &[Entry], empty: impl Fn(&Entry) -> bool) -> Option<&Entry> {
    let mut at = 0;
    loop {
        at += all[at..].iter().position(Entry::taken)?;
        let entry = &all[at];
        if all[..at].iter().any(|e| e.logged.stays) && entry.of_server() && empty(entry) {
            at += 1;
            continue;
        }
        let Some((_, to)) = entry.text.split_once(RESTORED) else {
            return Some(entry).filter(|e| !e.logged.first);
        };
        // Always further back.
        let to = all.iter().position(|e| e.id == to.trim())?;
        at = to.max(at + 1);
    }
}

/// What a restore took back, rather than the id of the operation it went
/// to: `after` are the operations before it, newest first.
fn restored(text: &str, after: &[Entry]) -> Option<String> {
    let (_, to) = text.split_once(RESTORED)?;
    let real: Vec<&Entry> = after.iter().filter(|e| e.taken()).collect();
    let until = after.iter().position(|e| e.id == to.trim())?;
    let undone: Vec<&Entry> = after[..until].iter().filter(|e| e.taken()).collect();
    let first = undone.last()?;
    let what = restored(&first.text, &after[until..]).unwrap_or_else(|| first.logged.what.clone());
    Some(match real.first()?.id == first.id {
        true => format!("Undo: {what}"),
        false => format!("Go back to before: {what}"),
    })
}

/// The files edited since, set aside while the repository goes back.
struct Aside {
    folder: Folder,
    files: Vec<PathBuf>,
}

impl Aside {
    fn new(files: Vec<PathBuf>) -> Result<Aside, String> {
        let folder = Folder::new()?;
        for (i, file) in files.iter().enumerate() {
            let found = std::fs::symlink_metadata(file);
            match found {
                Ok(m) if !m.is_file() => {
                    return Err(format!(
                        "{} was edited since and isn't a plain file",
                        file.display()
                    ));
                }
                // With who may do what with it.
                Ok(_) => std::fs::copy(file, folder.path().join(i.to_string()))
                    .map_err(|e| format!("Can't copy {}: {e}", file.display()))?,
                Err(_) => continue, // deleted since
            };
        }
        Ok(Aside { folder, files })
    }

    fn put_back(&self) -> Result<(), String> {
        for (i, file) in self.files.iter().enumerate() {
            let kept = self.folder.path().join(i.to_string());
            let done = if kept.exists() {
                std::fs::create_dir_all(file.parent().unwrap_or(file))
                    .and_then(|()| std::fs::copy(&kept, file).map(|_| ()))
            } else if file.exists() {
                std::fs::remove_file(file)
            } else {
                Ok(())
            };
            done.map_err(|e| format!("Can't put your edits back in {}: {e}", file.display()))?;
        }
        Ok(())
    }
}

impl Jj {
    fn entries(&self, limit: &str) -> Result<Vec<Entry>, String> {
        let args = ["op", "log", "--no-graph", "-n", limit, "-T", OPERATION];
        Ok(json(&self.run(How::Seen, &args)?)?
            .iter()
            .map(entry)
            .collect())
    }

    /// The commit the files were of, right after the operation `id`.
    fn files_at(&self, id: &str) -> Result<String, String> {
        let at = ["log", "--no-graph", "-r", "@", "-T", "commit_id"];
        let args: Vec<&str> = ["--at-operation", id].into_iter().chain(at).collect();
        let said = self.run(How::Seen, &args)?;
        Ok(String::from_utf8_lossy(&said.out).trim().to_string())
    }

    fn changed_between(&self, from: &str, to: &str) -> Result<Vec<PathBuf>, String> {
        if from == to {
            return Ok(Vec::new());
        }
        let files = self.between(How::Seen, from, to, None)?;
        Ok(files.into_iter().map(|f| f.path).collect())
    }

    /// Whether an operation changed nothing but the server's bookmarks here.
    fn only_servers(&self, id: &str) -> Result<bool, String> {
        let said = self.run(How::Seen, &["op", "diff", "--operation", id])?;
        let text = String::from_utf8_lossy(&said.out).into_owned();
        let mut changed = text.lines().filter(|l| l.starts_with("Changed "));
        Ok(changed.all(|l| SERVERS.contains(&l)))
    }

    fn shown(&self, path: &Path) -> String {
        cli::relative(&self.root, path).unwrap_or_else(|| path.display().to_string())
    }
}

impl Operations for Jj {
    fn list(&self, limit: usize) -> Result<Vec<Logged>, String> {
        let all = self.entries(MANY)?;
        let real = all.iter().enumerate().filter(|(_, e)| !e.edits);
        let each = real.take(limit).map(|(i, e)| {
            let mut logged = e.logged.clone();
            if let Some(what) = restored(&e.text, &all[i + 1..]) {
                logged.what = what;
            }
            logged
        });
        Ok(each.collect())
    }

    fn last(&self) -> Result<Option<Logged>, String> {
        let empty = |e: &Entry| self.only_servers(&e.id).unwrap_or(false);
        Ok(last(&self.entries(MANY)?, empty).map(|e| e.logged.clone()))
    }

    fn undo(&self, id: &str, later: bool) -> Result<(), String> {
        // The files as they are, on record first: nothing can be lost.
        self.run(How::Write, &["status"])?;
        let all = self.entries(MANY)?;
        let at = all.iter().position(|e| e.id == id && !e.edits);
        let at = at.ok_or("The operation isn't in the operation log")?;
        let undone: Vec<&Entry> = all[..=at].iter().filter(|e| !e.edits).collect();
        if all[at].logged.stays {
            return Err(match all[at].text.starts_with(PUSH) {
                true => "What was pushed stays on the server, so there's nothing to undo",
                false => "A remote's address isn't on record. Change it in Manage Remotes instead",
            }
            .into());
        }
        if undone.iter().filter(|e| e.taken()).count() > 1 && !later {
            return Err("There have been other operations since".into());
        }
        if all[at].logged.first {
            return Err("There was no repository before it".into());
        }
        let [before] = &all[at].parents[..] else {
            return Err("Two operations at the same time came before it".into());
        };
        let then = self.files_at(before)?;
        let after = self.files_at(&undone[0].id)?;
        let now = self.files_at("@")?;
        let edited = self.changed_between(&after, &now)?;
        let changed = self.changed_between(&then, &after)?;
        // The same as it was before: undoing an undo, say.
        let differ = self.changed_between(&then, &now)?;
        let both: Vec<String> = edited
            .iter()
            .filter(|f| changed.contains(f) && differ.contains(f))
            .map(|f| self.shown(f))
            .collect();
        if !both.is_empty() {
            return Err(format!(
                "You've edited what it changed since: {}. Undoing would lose that",
                both.join(", ")
            ));
        }
        let aside = Aside::new(edited)?;
        let mut args = vec!["op", "restore", before];
        if undone.iter().any(|e| e.logged.stays) {
            args.push("--what=repo");
        }
        self.run(How::Write, &args)?;
        aside.put_back()?;
        // jj records nothing if nothing changed.
        match self.entries("1")?.first().map(|e| &e.id) == all.first().map(|e| &e.id) {
            true => Err("There's nothing left of it to undo".into()),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_are_readable() {
        let id = "829d7cef13eec147c799d3d23fbfc2042f92b141";
        assert_eq!(
            readable(&format!("rebase commit {id} and descendants")),
            "Rebase commit 829d7cef and descendants"
        );
        assert_eq!(readable(""), "");
        let args = "args: jj --no-pager '--color=never' --config 'ui.log-word-wrap=false' \
                    describe '--message=A\n\nB'\n";
        assert_eq!(command(args), "jj describe '--message=A B'");
        assert_eq!(command("args: jj new x"), "jj new x");
        assert_eq!(command(""), "");
    }

    #[test]
    fn a_restore_says_what_it_took_back() {
        let make = |id: &str, text: &str, edits: bool| {
            entry(&serde_json::json!({ "id": id, "text": text, "snapshot": edits }))
        };
        let log = vec![
            make("6", "restore to operation 4", false),
            make("5", "restore to operation 2", false),
            make("4", "snapshot working copy", true),
            make("3", "abandon commit x", false),
            make("2", "snapshot working copy", true),
            make("1", "describe commit x", false),
            make("0", "", false),
        ];
        let of = |i: usize| restored(&log[i].text, &log[i + 1..]);
        assert_eq!(of(1).as_deref(), Some("Undo: Abandon commit x"));
        assert_eq!(of(0).as_deref(), Some("Undo: Undo: Abandon commit x"));
        assert_eq!(of(3), None);
        let far = restored("restore to operation 0", &log[2..]);
        assert_eq!(far.as_deref(), Some("Go back to before: Describe commit x"));
        assert_eq!(restored("restore to operation 9", &log), None);
        assert!(log[1].logged.undo && !log[3].logged.undo);

        // Undoing again and again: past the undos, and what they undid.
        let next = |log: &[Entry]| last(log, |_| true).map(|e| e.id.clone());
        assert_eq!(next(&log[3..]).as_deref(), Some("3"));
        assert_eq!(next(&log[1..]).as_deref(), Some("1"));
        assert_eq!(
            next(&log).as_deref(),
            Some("3"),
            "done again by undoing the undo"
        );
        assert_eq!(next(&[]), None);

        // Past a push, and a fetch before it that only told of the server.
        let log = vec![
            make("4", "push bookmark main to git remote origin", false),
            make("3", "fetch from git remote(s) origin", false),
            make("2", "describe commit x", false),
            make("1", "fetch from git remote(s) origin", false),
            make("0", "", false),
        ];
        assert!(log[0].logged.stays && !log[0].logged.undoable());
        let next = |log: &[Entry], empty| last(log, |_| empty).map(|e| e.id.clone());
        assert_eq!(next(&log, true).as_deref(), Some("2"));
        assert_eq!(next(&log, false).as_deref(), Some("3"));
        assert_eq!(next(&log[1..], true).as_deref(), Some("3"), "no push");
    }
}
