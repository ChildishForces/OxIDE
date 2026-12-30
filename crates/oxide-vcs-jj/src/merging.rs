//! Conflicts, which jj keeps in the changes that have them: nothing stops,
//! and any change's can be settled where they are, without the files on
//! disk going there. The changes after it are put on the result.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_vcs::merge::{Conflict, Conflicted, Merging, Resolution, Sides};
use oxide_vcs::{Operation, StatusKind};
use serde_json::Value;

use crate::cli::{self, How, json};
use crate::{Jj, cant};

/// A conflicted file: what each side has it as (nothing, if it hasn't).
const ENTRY: &str = r#"conflicted_files.map(|f| json({"path"=>f.path(),"sides"=>f.added_values().map(|v| if(v,v.file_type(),"")),"bases"=>f.removed_values().map(|v| if(v,v.file_type(),""))})++"\n").join("")"#;
/// Before each file's text, when several are printed.
const HEAD: &str = "oxide-jj-file ";
/// Each side whole, between markers that say what it's from.
const MARKED: &str = "ui.conflict-marker-style=snapshot";
const STOPS: &str = "Jujutsu has nothing to go on with: conflicts don't stop it";

/// The conflicts of one change.
pub(crate) struct Kept<'a> {
    jj: &'a Jj,
    /// Its commit's id, as the log had it, or `@`.
    at: String,
}

/// A side's name, from a marker's `kxyz 1a2b "What it says" (its part)`.
fn side(label: &str) -> String {
    match (label.find('"'), label.rfind('"')) {
        (Some(from), Some(to)) if from + 1 < to => {
            format!("\u{201c}{}\u{201d}", &label[from + 1..to])
        }
        _ => label.split(' ').next().unwrap_or("").to_string(),
    }
}

/// What the two sides are called, from a file's text with [`MARKED`].
fn names(text: &str) -> Option<[String; 2]> {
    let mut lines = text.lines();
    // Longer than any in the file.
    let first = lines.find(|l| l.starts_with("<<<<<<<"))?;
    let marker = "+".repeat(first.bytes().take_while(|b| *b == b'<').count()) + " ";
    let mut sides = lines
        .take_while(|l| !l.starts_with(">>>>>>>"))
        .filter_map(|l| l.strip_prefix(&marker).map(side));
    let both = [sides.next()?, sides.next()?];
    both.iter().all(|s| !s.is_empty()).then_some(both)
}

/// A folder of its own, gone with this.
pub(crate) struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    pub fn new() -> Result<Folder, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("oxide-jj-sides-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        Ok(Folder(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The file whose name starts so.
    fn read(&self, start: &str) -> Option<Vec<u8>> {
        let mut files = std::fs::read_dir(&self.0).ok()?.flatten();
        let file = files.find(|f| f.file_name().to_string_lossy().starts_with(start))?;
        std::fs::read(file.path()).ok()
    }
}

mod platform {
    /// The program that copies a conflict's sides to `to`, and its
    /// arguments.
    #[cfg(not(windows))]
    pub fn copy(to: &str) -> (&'static str, Vec<String>) {
        let args = ["$base", "$left", "$right", to];
        ("cp", args.map(str::to_string).to_vec())
    }

    /// `xcopy` takes one thing at a time: the folder they're in.
    #[cfg(windows)]
    pub fn copy(to: &str) -> (&'static str, Vec<String>) {
        let args = ["$base\\..", to, "/I", "/Y", "/Q", "/H", "/R"];
        ("xcopy", args.map(str::to_string).to_vec())
    }
}

/// A conflicted file, as jj has it.
struct Entry {
    path: PathBuf,
    rel: String,
    /// `"file"`, `"symlink"`…; empty for a side without it.
    sides: Vec<String>,
    /// Whether the sides began with the file.
    based: bool,
}

impl Entry {
    fn kind(&self, side: Option<&String>) -> StatusKind {
        match side.map(String::as_str) {
            None | Some("") => StatusKind::Deleted,
            Some(_) if self.based => StatusKind::Modified,
            Some(_) => StatusKind::Added,
        }
    }
}

impl<'a> Kept<'a> {
    pub fn new(jj: &'a Jj, at: &str) -> Kept<'a> {
        let at = at.to_string();
        Kept { jj, at }
    }

    /// The change as a revset, and how to read it: the current one as it
    /// is on disk.
    fn rev(&self) -> Result<(String, How), String> {
        let rev = match self.at.as_str() {
            "@" => "@".to_string(),
            at => self.jj.live(at)?,
        };
        let how = if rev == "@" { How::Fresh } else { How::Seen };
        Ok((rev, how))
    }

    fn entries(&self) -> Result<Vec<Entry>, String> {
        let (rev, how) = self.rev()?;
        let args = ["log", "--no-graph", "-r", &rev, "-T", ENTRY];
        let found = json(&self.jj.run(how, &args)?)?;
        let texts = |v: &Value| -> Vec<String> {
            let all = v.as_array().into_iter().flatten();
            all.map(|v| v.as_str().unwrap_or("").to_string()).collect()
        };
        let entry = |v: &Value| {
            let rel = v["path"].as_str()?.to_string();
            Some(Entry {
                path: cli::absolute(&self.jj.root, &rel),
                rel,
                sides: texts(&v["sides"]),
                based: texts(&v["bases"]).iter().any(|b| !b.is_empty()),
            })
        };
        Ok(found.iter().filter_map(entry).collect())
    }

    fn entry(&self, path: &Path) -> Result<Entry, String> {
        let mut all = self.entries()?.into_iter();
        let found = all.find(|e| e.path == path);
        found.ok_or_else(|| format!("{} isn't in conflict", path.display()))
    }

    /// The names of the sides of each of these files, by its path. They're
    /// a help: without them the files are listed all the same.
    fn named(&self, files: &[&str]) -> Vec<(String, [String; 2])> {
        let Ok((rev, how)) = self.rev() else {
            return Vec::new();
        };
        let head = format!(r#""\n{HEAD}"++path++"\n""#);
        let files: Vec<String> = files.iter().map(|f| cli::file(f)).collect();
        let args = [
            "file", "show", "--config", MARKED, "-r", &rev, "-T", &head, "--",
        ];
        let args: Vec<&str> = args.into_iter().chain(files.iter().map(|f| &**f)).collect();
        let Ok(said) = self.jj.run(how, &args) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&said.out);
        let head = format!("\n{HEAD}");
        let parts = text.split(&head).skip(1);
        let each = parts.filter_map(|p| {
            let (path, text) = p.split_once('\n')?;
            Some((path.to_string(), names(text)?))
        });
        each.collect()
    }

    /// The base, and each side, of a file two sides have changed. jj hands
    /// them to a program to merge; this one copies them, and as it merges
    /// nothing, jj changes nothing.
    fn texts(&self, rel: &str) -> Result<[Vec<u8>; 3], String> {
        let (rev, how) = self.rev()?;
        let to = Folder::new()?;
        let folder = to.0.to_str();
        let (program, args) =
            platform::copy(folder.ok_or("The temporary folder's name isn't text")?);
        let args = serde_json::to_string(&args).map_err(|e| e.to_string())?;
        let program = format!("merge-tools.oxide.program={program:?}");
        let args = format!("merge-tools.oxide.merge-args={args}");
        let file = cli::file(rel);
        let line = [
            "resolve",
            "-r",
            &rev,
            "--config",
            &program,
            "--config",
            &args,
            "--tool=oxide",
            "--",
            &file,
        ];
        let said = self.jj.run(how, &line);
        match ["base_", "left_", "right_"].map(|s| to.read(s)) {
            [Some(base), Some(left), Some(right)] => Ok([base, left, right]),
            _ => Err(said.map_or_else(
                |f| f.0,
                |_| "Jujutsu didn't give the conflict's sides".into(),
            )),
        }
    }

    fn summary(&self, rev: &str) -> Option<String> {
        let commits = self.jj.commits(rev, 1).ok()?;
        Some(commits.first()?.summary.clone())
    }
}

impl Merging for Kept<'_> {
    fn stopped(&self) -> Option<Operation> {
        None
    }

    fn stops(&self) -> bool {
        false
    }

    fn heading(&self) -> String {
        let Ok((rev, _)) = self.rev() else {
            return "The change isn't in the history any more".into();
        };
        let of = self.summary(&rev).unwrap_or_default();
        let mut out = format!("Conflicts in \u{201c}{of}\u{201d}");
        // One that came down from a change before is best settled there.
        let first = format!("roots(conflicts() & ::({rev}) & mutable()) ~ ({rev})");
        if let Some(first) = self.summary(&first) {
            out.push_str(&format!(
                ". \u{201c}{first}\u{201d}, before it, has conflicts too: settle those first, \
                 and these may go"
            ));
        }
        out
    }

    fn says_conflicts(&self, _said: &str) -> bool {
        false
    }

    fn conflicted(&self) -> Result<Vec<Conflicted>, String> {
        let entries = self.entries()?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let files: Vec<&str> = entries.iter().map(|e| e.rel.as_str()).collect();
        let names = self.named(&files);
        let mut out: Vec<Conflicted> = entries
            .iter()
            .map(|e| Conflicted {
                ours: e.kind(e.sides.first()),
                theirs: e.kind(e.sides.last()),
                names: names.iter().find(|n| n.0 == e.rel).map(|n| n.1.clone()),
                path: e.path.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn names(&self, path: &Path) -> Option<[String; 2]> {
        let rel = self.jj.rel(path).ok()?;
        Some(self.named(&[&rel]).pop()?.1)
    }

    fn conflict(&self, path: &Path) -> Result<Conflict, String> {
        let entry = self.entry(path)?;
        if entry.sides.len() > 2 {
            return Ok(Conflict::Many(entry.sides.len()));
        }
        if entry.sides.iter().any(|s| !s.is_empty() && s != "file") {
            return Ok(Conflict::Binary);
        }
        let [base, left, right] = self.texts(&entry.rel)?;
        let text = |bytes: &[u8]| oxide_text::decode(bytes).ok().map(|(text, _)| text);
        let (Some(base), Some(ours), Some(theirs)) = (text(&base), text(&left), text(&right))
        else {
            return Ok(Conflict::Binary);
        };
        let gone = |i: usize| entry.sides.get(i).is_none_or(String::is_empty);
        Ok(match (gone(0), gone(1)) {
            (true, _) => Conflict::DeletedByUs { theirs },
            (_, true) => Conflict::DeletedByThem { ours },
            _ => Conflict::Text(Sides { base, ours, theirs }),
        })
    }

    fn settle(&self, path: &Path, how: Resolution) -> Result<(), String> {
        let (rev, _) = self.rev()?;
        let file = cli::file(&self.jj.rel(path)?);
        let args = match how {
            Resolution::Ours => ["resolve", "-r", &rev, "--tool=:ours", "--", &file],
            Resolution::Theirs => ["resolve", "-r", &rev, "--tool=:theirs", "--", &file],
            // As the first commit of all has it: not.
            Resolution::Delete => ["restore", "--from=root()", "--into", &rev, "--", &file],
        };
        self.jj.run(How::Write, &args)?;
        Ok(())
    }

    /// Not with `resolve`, which takes an empty result for none, and only
    /// two sides.
    fn settle_with(&self, path: &Path, text: &str) -> Result<(), String> {
        let (rev, _) = self.rev()?;
        self.jj.rewrite_file(&rev, path, text.as_bytes())
    }

    /// jj sees that the markers are gone as it takes the files in.
    fn mark_resolved(&self, path: &Path) -> Result<(), String> {
        if self.rev()?.0 != "@" {
            return Err(cant("read a file of another change from the disk"));
        }
        self.jj.run(How::Write, &["status"])?;
        match self.entries()?.iter().any(|e| e.path == path) {
            true => Err(format!("{} still has conflict markers", path.display())),
            false => Ok(()),
        }
    }

    fn resume(&self, _operation: Operation) -> Result<String, String> {
        Err(STOPS.into())
    }

    fn abort(&self, _operation: Operation) -> Result<String, String> {
        Err(STOPS.into())
    }
}

/// The current change's.
impl Merging for Jj {
    fn stopped(&self) -> Option<Operation> {
        None
    }

    fn stops(&self) -> bool {
        false
    }

    fn heading(&self) -> String {
        Kept::new(self, "@").heading()
    }

    fn says_conflicts(&self, _said: &str) -> bool {
        false
    }

    fn conflicted(&self) -> Result<Vec<Conflicted>, String> {
        Kept::new(self, "@").conflicted()
    }

    fn names(&self, path: &Path) -> Option<[String; 2]> {
        Kept::new(self, "@").names(path)
    }

    fn conflict(&self, path: &Path) -> Result<Conflict, String> {
        Kept::new(self, "@").conflict(path)
    }

    fn settle(&self, path: &Path, how: Resolution) -> Result<(), String> {
        Kept::new(self, "@").settle(path, how)
    }

    fn settle_with(&self, path: &Path, text: &str) -> Result<(), String> {
        Kept::new(self, "@").settle_with(path, text)
    }

    fn mark_resolved(&self, path: &Path) -> Result<(), String> {
        Kept::new(self, "@").mark_resolved(path)
    }

    fn resume(&self, operation: Operation) -> Result<String, String> {
        Kept::new(self, "@").resume(operation)
    }

    fn abort(&self, operation: Operation) -> Result<String, String> {
        Kept::new(self, "@").abort(operation)
    }

    fn kept(&self, id: &str) -> Option<Box<dyn Merging + '_>> {
        Some(Box::new(Kept::new(self, id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_are_named() {
        let text = "a\n<<<<<<< conflict 1 of 1\n\
                    +++++++ kxyz 1a2b \"Say \"hi\"\" (rebase destination)\nA\n\
                    ------- mnop 3c4d \"base\" (parents of rebased revision)\nb\n\
                    +++++++ qrst 5e6f (rebased revision) (no terminating newline)\nB\n\
                    >>>>>>> conflict 1 of 1 ends\n";
        let want = ["\u{201c}Say \"hi\"\u{201d}", "qrst"].map(str::to_string);
        assert_eq!(names(text), Some(want));
        // A file with markers of its own: jj's are longer.
        let text = "<<<<<<<<< conflict 1 of 1\n+++++++ not one\n\
                    +++++++++ k 1 \"A\"\n--------- m 2 \"b\"\n+++++++++ n 3 \"B\"\n>>>>>>>>> ends\n";
        let want = ["\u{201c}A\u{201d}", "\u{201c}B\u{201d}"].map(str::to_string);
        assert_eq!(names(text), Some(want));
        assert_eq!(names("no conflict\n"), None);
        // Markers without names (made by an older jj).
        assert_eq!(names("<<<<<<< conflict 1 of 1\n+++++++ \nx\n"), None);
    }
}
