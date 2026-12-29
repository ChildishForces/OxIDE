//! Patches, by `git`: `jj diff --git` leaves binary files out, and jj has
//! nothing to apply one with. Its commits are Git's, so `git` can compare
//! them, and a patch is applied through an index of the current change's
//! files, made for that and thrown away.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use oxide_vcs::{Patches, Repository};

use crate::cli::{How, file, json};
use crate::merging::Folder;
use crate::{FOLDER, Jj};

/// What's before the first commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const SIDES: &str = r#"json({"id"=>commit_id,"conflict"=>conflict,"parents"=>parents.map(|p| if(p.root(),"",p.commit_id()))})++"\n""#;

/// Whether a path in a patch is in jj's own folder. Git keeps patches out
/// of `.git` itself, whatever a disk takes for the same name.
fn in_jjs(path: &str) -> bool {
    Path::new(path).components().any(|c| {
        let Component::Normal(name) = c else {
            return true; // out of the repository
        };
        let plain: String = name
            .to_string_lossy()
            .chars()
            .filter(char::is_ascii)
            .collect();
        let plain = plain.split(':').next().unwrap_or("");
        plain
            .trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case(FOLDER)
    })
}

/// A commit, and those before it ("": there's nothing before it).
struct Side {
    /// As it was asked for: jj doesn't know the current change's id until
    /// something's done to it.
    rev: String,
    how: How,
    id: String,
    parents: Vec<String>,
}

impl Jj {
    /// The current change is read as it is on disk.
    fn side(&self, how: How, rev: &str) -> Result<Side, String> {
        let said = self.run(how, &["log", "--no-graph", "-r", rev, "-T", SIDES])?;
        let found = json(&said)?;
        let one = found.first().ok_or("There's no such change")?;
        if one["conflict"] == true {
            return Err("It has files in conflict: settle them first".into());
        }
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let parents = one["parents"].as_array().into_iter().flatten();
        Ok(Side {
            rev: rev.to_string(),
            how,
            id: text(&one["id"]),
            parents: parents.map(text).collect(),
        })
    }

    /// From before `oldest` to `newest`, in these files (none: in all).
    fn patch(&self, oldest: &Side, newest: &Side, files: &[String]) -> Result<String, String> {
        // What a merge changed itself, as jj shows it: against its parents
        // merged, which is no commit.
        if oldest.parents.len() > 1 && oldest.id == newest.id {
            let mut args = vec!["diff", "--git", "-r", &oldest.rev];
            let files: Vec<String> = files.iter().map(|f| file(f)).collect();
            args.push("--");
            args.extend(files.iter().map(String::as_str));
            let said = self.run(oldest.how, &args)?;
            let text = String::from_utf8_lossy(&said.out).into_owned();
            return match text.lines().any(|l| l.starts_with("Binary files ")) {
                true => Err("A merge's binary files can't be put in a patch".into()),
                false => Ok(text),
            };
        }
        let before = oldest.parents.first().filter(|p| !p.is_empty());
        let before = before.map_or(EMPTY_TREE, String::as_str);
        let mut args = vec!["--literal-pathspecs", "diff", "--binary", "--no-color"];
        // Whatever the user's settings say, one that can be applied.
        args.extend(["--no-ext-diff", "--no-textconv"]);
        args.extend(["--src-prefix=a/", "--dst-prefix=b/"]);
        args.extend([before, &newest.id, "--"]);
        args.extend(files.iter().map(String::as_str));
        self.git(&args)
    }
}

impl Patches for Jj {
    fn of_commits(&self, ids: &[String]) -> Result<String, String> {
        let (Some(oldest), Some(newest)) = (ids.first(), ids.last()) else {
            return Err("No commits".into());
        };
        let side = |id: &String| {
            let (rev, how) = self.at(&oxide_vcs::Revision::Id(id.clone()));
            self.side(how, &rev)
        };
        self.patch(&side(oldest)?, &side(newest)?, &[])
    }

    fn of_changes(&self, files: &[PathBuf]) -> Result<String, String> {
        let files: Vec<String> = files
            .iter()
            .map(|f| self.rel(f))
            .collect::<Result<_, _>>()?;
        let now = self.side(How::Fresh, "@")?;
        self.patch(&now, &now, &files)
    }

    fn apply(&self, patch: &str) -> Result<String, String> {
        if patch.trim().is_empty() {
            return Err("The patch is empty".into());
        }
        let now = self.side(How::Fresh, "@")?;
        let folder = Folder::new()?;
        let from = folder.path().join("patch");
        std::fs::write(&from, patch).map_err(|e| e.to_string())?;
        let from = from.to_string_lossy().into_owned();
        // With an index, only files of the change can be changed.
        let git = |args: &[&str]| -> Result<Command, String> {
            let mut command = self.git_command()?;
            command
                .arg("--work-tree")
                .arg(self.root())
                .args(args)
                .env("GIT_INDEX_FILE", folder.path().join("index"));
            Ok(command)
        };
        let run = |args: &[&str]| crate::hosting::said(&mut git(args)?);
        let listed = run(&["apply", "--numstat", "-z", &from])?;
        let mut paths = listed.split('\0').filter_map(|l| l.splitn(3, '\t').nth(2));
        if let Some(path) = paths.find(|p| in_jjs(p)) {
            return Err(format!(
                "The patch changes {path}, which isn't yours to change"
            ));
        }
        run(&["read-tree", &now.id])?;
        // It says which files aren't as they were, as an error.
        let _ = run(&["update-index", "-q", "--refresh"]);
        let whole = run(&["apply", "--index", "--whitespace=nowarn", &from]);
        if whole.is_ok() {
            return Ok(String::new());
        }
        let merged = run(&["apply", "--3way", "--whitespace=nowarn", &from]);
        let Err(why) = merged else {
            return Ok(String::new());
        };
        let left = run(&["diff", "--name-only", "--diff-filter=U", "-z"])?;
        let left: Vec<&str> = left.split('\0').filter(|f| !f.is_empty()).collect();
        match left.is_empty() {
            true => Err(whole.err().unwrap_or(why)),
            false => Ok(format!("with conflicts, marked in {}", left.join(", "))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jjs_own_folder_is_left_alone() {
        for path in [
            ".jj/repo/config.toml",
            "a/.JJ/x",
            ".jj",
            ".jj./x",
            ".j\u{200c}j/x",
            ".jj::$INDEX_ALLOCATION/x",
            "../x",
            "/etc/x",
        ] {
            assert!(in_jjs(path), "{path}");
        }
        for path in ["a.txt", ".jjignore", "a/jj/b", "src/b c.txt"] {
            assert!(!in_jjs(path), "{path}");
        }
    }
}
