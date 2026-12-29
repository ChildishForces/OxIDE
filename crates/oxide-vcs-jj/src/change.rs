//! The current change: described, finished, split and squashed.
//!
//! For some of a file's lines jj runs a program on a folder with the text
//! each file will have, to be changed: here a plain copy over it of the
//! texts wanted ([`Texts`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_vcs::{Change, CommitOptions, Committed, Parent, Part, PartialCommits, WorkingChange};

use crate::cli::{How, Said, file, json};
use crate::{BEFORE, Jj, cant};

/// The change's id and description, and what it's on.
const CHANGE: &str = r#"json({"id"=>change_id,"text"=>description,"parents"=>parents.map(|c| json({"id"=>c.commit_id(),"text"=>c.description(),"fixed"=>c.immutable()}))})++"\n""#;

/// jj ends a description with a line end, and an empty one with none.
fn description(text: &serde_json::Value) -> String {
    text.as_str().unwrap_or("").trim_end().to_string()
}

/// Texts for jj to take in place of the disk's, in a folder of their own,
/// gone with this.
struct Texts {
    dir: PathBuf,
    args: Vec<String>,
}

impl Drop for Texts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Texts {
    /// `None` without any: jj needs no program for whole files.
    fn new(files: &[(String, &[u8])]) -> Result<Option<Texts>, String> {
        if files.is_empty() {
            return Ok(None);
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("oxide-jj-{}-{n}", std::process::id()));
        let mut texts = Texts {
            dir,
            args: Vec::new(),
        };
        let write = |path: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap_or(path))?;
            std::fs::write(path, bytes)
        };
        std::fs::create_dir(&texts.dir).map_err(|e| e.to_string())?;
        for (rel, bytes) in files {
            write(&crate::cli::absolute(&texts.dir, rel), bytes).map_err(|e| e.to_string())?;
        }
        let from = texts.dir.to_str();
        let from = from.ok_or("The temporary folder's name isn't text")?;
        let (program, args) = platform::copy(from);
        let list = serde_json::to_string(&args).map_err(|e| e.to_string())?;
        texts.args = vec![
            "--tool=oxide".into(),
            format!("--config=merge-tools.oxide.program={program:?}"),
            format!("--config=merge-tools.oxide.edit-args={list}"),
        ];
        Ok(Some(texts))
    }
}

mod platform {
    /// The program that copies all that's in `from` over jj's folder, and
    /// its arguments.
    #[cfg(not(windows))]
    pub fn copy(from: &str) -> (&'static str, Vec<String>) {
        let args = ["-R", &format!("{from}/."), "$right"];
        ("cp", args.map(str::to_string).to_vec())
    }

    #[cfg(windows)]
    pub fn copy(from: &str) -> (&'static str, Vec<String>) {
        let args = [from, "$right", "/E", "/I", "/Y", "/Q", "/H", "/R"];
        ("xcopy", args.map(str::to_string).to_vec())
    }
}

impl Jj {
    /// Run `jj args…` on these files, and these with only the text given.
    pub(crate) fn take(
        &self,
        args: &[&str],
        whole: &[PathBuf],
        parts: &[(PathBuf, Vec<u8>)],
    ) -> Result<Said, String> {
        let mut sets = Vec::new();
        for path in whole {
            sets.push(file(&self.rel(path)?));
        }
        let mut texts = Vec::new();
        for (path, bytes) in parts {
            let rel = self.rel(path)?;
            sets.push(file(&rel));
            texts.push((rel, bytes.as_slice()));
        }
        let texts = Texts::new(&texts)?;
        let mut line = args.to_vec();
        line.extend(texts.iter().map(|_| "--interactive"));
        let tool = texts.iter().flat_map(|t| &t.args);
        line.extend(tool.map(String::as_str));
        line.push("--");
        line.extend(sets.iter().map(String::as_str));
        Ok(self.run(How::Write, &line)?)
    }

    /// A file of the change `rev` made this.
    pub(crate) fn rewrite_file(&self, rev: &str, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let rel = self.rel(path)?;
        let file = file(&rel);
        let texts = Texts::new(&[(rel, bytes)])?;
        // Against nothing: against the change before, a file that's the same
        // in both, a conflict that came down from there, isn't taken.
        let mut line = vec!["diffedit", "--from=root()", "--to", rev];
        line.extend(texts.iter().flat_map(|t| &t.args).map(String::as_str));
        line.extend(["--", &file]);
        self.run(How::Write, &line)?;
        Ok(())
    }

    /// What's given becomes a change before the current one, which stays
    /// the change it is.
    pub(crate) fn split(
        &self,
        whole: &[PathBuf],
        parts: &[(PathBuf, Vec<u8>)],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        if options.amend || options.amend_target.is_some() {
            return Err("Jujutsu has no commit to amend: squash into the change before".into());
        }
        if options.signoff {
            return Err(cant("sign off a change"));
        }
        if options.author.is_some() {
            return Err(cant("make a change as another author"));
        }
        if whole.is_empty() && parts.is_empty() {
            return Err("There's nothing to split off".into());
        }
        let before = self.before()?;
        let message_arg = format!("--message={message}");
        self.take(&["split", "--insert-before=@", &message_arg], whole, parts)?;
        let made = self.before()?.unwrap_or_default();
        let first = message.lines().next().unwrap_or("");
        Ok(Committed {
            said: format!("[{}] {first}", &made[..made.len().min(8)]),
            before,
        })
    }
}

impl PartialCommits for Jj {
    fn commit_parts(
        &self,
        whole: &[PathBuf],
        parts: &[(PathBuf, Vec<u8>)],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        self.split(whole, parts, message, options)
    }
}

impl WorkingChange for Jj {
    fn current(&self) -> Result<Change, String> {
        let args = ["log", "--no-graph", "-r", "@", "-T", CHANGE];
        let found = json(&self.run(How::Seen, &args)?)?;
        let change = found.first().ok_or("Jujutsu has no current change here")?;
        let parents = change["parents"].as_array().into_iter().flatten();
        let parents = parents.filter_map(|p| {
            let p: serde_json::Value = serde_json::from_str(p.as_str()?).ok()?;
            Some(Parent {
                id: crate::id(&p["id"])?,
                description: description(&p["text"]),
                fixed: p["fixed"] == true,
            })
        });
        Ok(Change {
            id: change["id"].as_str().unwrap_or("").to_string(),
            description: description(&change["text"]),
            parents: parents.collect(),
        })
    }

    fn describe(&self, description: &str) -> Result<(), String> {
        let message = format!("--message={description}");
        self.run(How::Write, &["describe", &message])?;
        Ok(())
    }

    fn start_new(&self, description: &str) -> Result<(), String> {
        let message = format!("--message={description}");
        self.run(How::Write, &["commit", &message])?;
        Ok(())
    }

    fn squash(&self, part: Option<&Part>, description: &str) -> Result<(), String> {
        let message = format!("--message={description}");
        match part {
            None => {
                self.run(How::Write, &["squash", &message])?;
                Ok(())
            }
            Some(part) if part.whole.is_empty() && part.texts.is_empty() => {
                Err("There's nothing to squash".into())
            }
            Some(part) => {
                self.take(&["squash", &message], &part.whole, &part.texts)?;
                Ok(())
            }
        }
    }
}

impl Jj {
    /// The commit id of the change before the current one; `None` for the
    /// first.
    pub(crate) fn before(&self) -> Result<Option<String>, String> {
        Ok(self.ids(BEFORE)?.into_iter().next())
    }
}
