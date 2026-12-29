//! Any change of the history rewritten, and tags.
//!
//! A change is given by its commit's id, as the log had it. Rewriting the
//! commit of that id once it has been rewritten already would leave two
//! versions of the change, and the current change's is rewritten by every
//! command that finds files edited. So each is found again by the change's
//! own id ([`Jj::live`]).

use std::path::PathBuf;

use oxide_vcs::{Moved, Place, Rewriting, Tags};

use crate::bookmarks::exact;
use crate::cli::{How, Said, json};
use crate::{Jj, named, union};

/// What a commit is now.
const NOW: &str = r#"json({"id"=>commit_id,"change"=>change_id,"hidden"=>hidden,"divergent"=>divergent,"now"=>current_working_copy})++"\n""#;

/// Whether `name` is a commit's whole id.
fn whole_id(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What's worth telling of what jj said: conflicts it made, or that there
/// was nothing to do.
fn told(said: &Said) -> String {
    const MADE: &str = "New conflicts appeared in ";
    let made = said.err.lines().find_map(|l| l.strip_prefix(MADE));
    let made = made.and_then(|l| l.split(' ').next());
    match made {
        Some("1") => "1 change has conflicts now".into(),
        Some(n) => format!("{n} changes have conflicts now"),
        None if said.err.lines().any(|l| l == "Nothing changed.") => "nothing to change".into(),
        None => String::new(),
    }
}

impl Jj {
    /// A name as a revset for a command that writes: a commit's id is the
    /// change it's of, as that is now.
    pub(crate) fn live(&self, name: &str) -> Result<String, String> {
        if !whole_id(name) {
            return Ok(named(name));
        }
        let ask = |rev: &str| -> Result<_, String> {
            let args = ["log", "--no-graph", "-r", rev, "-T", NOW];
            json(&self.run(How::Seen, &args)?)
        };
        let found = ask(name)?;
        let commit = found.first().ok_or("There's no such change")?;
        let change = commit["change"].as_str().unwrap_or_default();
        if commit["now"] == true {
            return Ok("@".into());
        }
        if commit["hidden"] != true {
            // Two commits have a divergent change's id.
            let one = commit["divergent"] != true;
            return Ok(if one { change } else { name }.to_string());
        }
        // Rewritten since: what it is now, if it's one commit.
        match ask(&format!("change_id({change})"))?.as_slice() {
            [now] if now["now"] == true => Ok("@".into()),
            [_] => Ok(change.to_string()),
            [] => Err("The change isn't in the history any more".into()),
            _ => Err("The change was rewritten in two ways at once: choose one of them".into()),
        }
    }

    fn all_live(&self, ids: &[String]) -> Result<String, String> {
        let live: Result<Vec<String>, String> = ids.iter().map(|id| self.live(id)).collect();
        Ok(union(&live?))
    }

    /// The options that say where changes go.
    fn place(&self, to: &Place) -> Result<[String; 2], String> {
        let option = match to {
            Place::On(_) => "--onto",
            Place::After(_) => "--insert-after",
            Place::Before(_) => "--insert-before",
        };
        Ok([option.into(), self.live(to.at())?])
    }

    fn rewrite(&self, args: &[&str]) -> Result<String, String> {
        Ok(told(&self.run(How::Write, args)?))
    }

    fn rewrite_files(&self, args: &[&str], files: &[PathBuf]) -> Result<String, String> {
        if files.is_empty() {
            return Err("No files are chosen".into());
        }
        Ok(told(&self.take(args, files, &[])?))
    }
}

impl Rewriting for Jj {
    fn reword(&self, id: &str, description: &str) -> Result<String, String> {
        let message = format!("--message={description}");
        self.rewrite(&["describe", "-r", &self.live(id)?, &message])
    }

    fn edit(&self, id: &str) -> Result<String, String> {
        self.rewrite(&["edit", "-r", &self.live(id)?])
    }

    fn start_on(&self, ids: &[String]) -> Result<String, String> {
        self.rewrite(&["new", &self.all_live(ids)?])
    }

    fn squash_into(&self, ids: &[String], into: &str, description: &str) -> Result<String, String> {
        let into = self.live(into)?;
        let from = format!("({}) ~ {into}", self.all_live(ids)?);
        let message = format!("--message={description}");
        self.rewrite(&["squash", "--from", &from, "--into", &into, &message])
    }

    fn rebase(&self, ids: &[String], moved: Moved, to: &Place) -> Result<String, String> {
        let what = match moved {
            Moved::Alone => "-r",
            Moved::WithLater => "-s",
            Moved::Line => "-b",
        };
        let [option, at] = self.place(to)?;
        self.rewrite(&["rebase", what, &self.all_live(ids)?, &option, &at])
    }

    fn duplicate(&self, ids: &[String], to: &Place) -> Result<String, String> {
        let [option, at] = self.place(to)?;
        self.rewrite(&["duplicate", &self.all_live(ids)?, &option, &at])
    }

    fn reverse(&self, ids: &[String]) -> Result<String, String> {
        let ids = self.all_live(ids)?;
        self.rewrite(&["revert", "-r", &ids, "--insert-before", "@"])
    }

    fn drop(&self, ids: &[String]) -> Result<String, String> {
        self.rewrite(&["abandon", &self.all_live(ids)?])
    }

    fn drop_files(&self, id: &str, files: &[PathBuf]) -> Result<String, String> {
        self.rewrite_files(&["restore", "--changes-in", &self.live(id)?], files)
    }

    fn extract_files(
        &self,
        id: &str,
        files: &[PathBuf],
        description: &str,
    ) -> Result<String, String> {
        let id = self.live(id)?;
        let message = format!("--message={description}");
        self.rewrite_files(
            &["split", "-r", &id, "--insert-before", &id, &message],
            files,
        )
    }

    /// The change stays, with its description, even with nothing left in
    /// it.
    fn move_files(&self, id: &str, files: &[PathBuf], into: &str) -> Result<String, String> {
        let (from, into) = (self.live(id)?, self.live(into)?);
        let args = ["squash", "--from", &from, "--into", &into];
        let keep = ["--use-destination-message", "--keep-emptied"];
        self.rewrite_files(&[&args[..], &keep].concat(), files)
    }
}

impl Tags for Jj {
    fn create(&self, name: &str, at: &str) -> Result<(), String> {
        self.run(
            How::Write,
            &["tag", "set", "-r", &self.live(at)?, "--", name],
        )?;
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.run(How::Write, &["tag", "delete", &exact(name)])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_worth_telling() {
        let said = |err: &str| {
            told(&Said {
                err: err.into(),
                ..Default::default()
            })
        };
        assert_eq!(said("Rebased 2 descendant commits.\n"), "");
        let made = "Rebased 1 commits.\nNew conflicts appeared in 1 commits:\n  x\n";
        assert_eq!(said(made), "1 change has conflicts now");
        let made = "New conflicts appeared in 12 commits:\n";
        assert_eq!(said(made), "12 changes have conflicts now");
        assert_eq!(
            said("Skipped rebase.\nNothing changed.\n"),
            "nothing to change"
        );
        assert!(whole_id(&"0f".repeat(20)) && !whole_id("main"));
    }
}
