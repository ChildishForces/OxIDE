//! Lore's merges. It leaves each side beside a conflicted file:
//! `x.txt~base`, `~mine` and `~theirs`, without those of a side that
//! deleted it.
//!
//! `lore branch merge resolve mine` and `theirs` aren't used: after a
//! `sync` they mean the other side (0.16.0), and would keep the server's
//! file where yours was asked for. The side is written from those files,
//! and the file marked resolved.
//!
//! `lore branch merge abort` puts back every file Lore has marked as
//! changed, not only the merge's: new files marked by a scan are deleted,
//! and local changes the merge had nothing to do with are lost (0.16.0).
//! OxIDE scans all the time, so those are kept aside meanwhile ([`Aside`]).

use std::path::{Path, PathBuf};

use oxide_vcs::merge::{Conflict, Conflicted, Merging, Resolution, Sides};
use oxide_vcs::{Operation, StatusKind};

use crate::remote::CONFLICTS;
use crate::{Lore, cli, lock};

/// What Lore left beside a conflicted file.
struct Beside {
    base: Option<Vec<u8>>,
    mine: Option<Vec<u8>>,
    theirs: Option<Vec<u8>>,
}

impl Beside {
    fn read(path: &Path) -> Beside {
        let side = |name: &str| {
            let mut file = path.as_os_str().to_owned();
            file.push(format!("~{name}"));
            std::fs::read(PathBuf::from(file)).ok()
        };
        Beside {
            base: side("base"),
            mine: side("mine"),
            theirs: side("theirs"),
        }
    }

    /// Whether each side deleted it: yours, theirs. A file they deleted
    /// leaves only its base, yours being the one on disk.
    fn deleted(&self) -> (bool, bool) {
        match (&self.mine, &self.theirs) {
            (None, Some(_)) => (true, false),
            (None, None) => (false, true),
            _ => (false, false),
        }
    }
}

/// A side to merge as text; `None`: it's binary, as Git tells.
fn text(bytes: &[u8]) -> Option<String> {
    let (text, _) = oxide_text::decode(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// Files the user has changed beside a merge, while it's given up.
struct Aside {
    /// Where the copies are, in `.lore`.
    folder: PathBuf,
    /// Each file, and its copy; none for one the user deleted.
    files: Vec<(PathBuf, Option<PathBuf>)>,
}

/// Copy a file or a link, as itself, making its folder.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    #[cfg(unix)]
    if from.is_symlink() {
        if to.symlink_metadata().is_ok() {
            std::fs::remove_file(to)?;
        }
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
    }
    std::fs::copy(from, to).map(|_| ())
}

impl Aside {
    fn keep(root: &Path, paths: Vec<String>) -> Result<Aside, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let name = format!("oxide-aside-{}", now.unwrap_or_default().as_nanos());
        let mut aside = Aside {
            folder: root.join(crate::FOLDER).join(name),
            files: Vec::new(),
        };
        for (i, rel) in paths.iter().enumerate() {
            let path = cli::absolute(root, rel);
            let kept = path.symlink_metadata().is_ok();
            let kept = kept.then(|| aside.folder.join(i.to_string()));
            if let Some(kept) = &kept
                && let Err(e) = copy(&path, kept)
            {
                let _ = std::fs::remove_dir_all(&aside.folder);
                return Err(format!(
                    "Nothing was given up: {rel} can't be kept safe meanwhile: {e}"
                ));
            }
            aside.files.push((path, kept));
        }
        Ok(aside)
    }

    /// Put them back as they were. The copies go only if all were.
    fn put_back(self) -> Result<(), String> {
        let mut failed = Vec::new();
        for (path, kept) in &self.files {
            let done = match kept {
                Some(kept) => copy(kept, path),
                None if path.symlink_metadata().is_ok() => std::fs::remove_file(path),
                None => Ok(()),
            };
            if let Err(e) = done {
                failed.push(format!("{}: {e}", path.display()));
            }
        }
        if failed.is_empty() {
            let _ = std::fs::remove_dir_all(&self.folder);
            return Ok(());
        }
        Err(format!(
            "Some of your files couldn't be put back; copies are in {}:\n{}",
            self.folder.display(),
            failed.join("\n")
        ))
    }
}

impl Lore {
    /// The files giving the merge up would put back or delete that aren't
    /// the merge's: Lore says which, with a dry run.
    fn beside_the_merge(&self) -> Result<Vec<String>, String> {
        let merged = self.look()?.files.into_iter().filter(|f| f.merged);
        let merged: Vec<String> = merged.map(|f| f.path).collect();
        let events = self.run(&["branch", "merge", "abort", "--dry-run"])?;
        let files = events.0.iter().filter(|e| {
            e["tagName"] == "revisionSyncFile" && e["data"]["flagFile"].as_u64() != Some(0)
        });
        let paths = files.filter_map(|e| e["data"]["path"].as_str());
        let paths = paths.filter(|p| !merged.iter().any(|m| m == p));
        Ok(paths.map(str::to_string).collect())
    }

    /// The conflicts left, by path from the root.
    fn unresolved(&self) -> Result<Vec<String>, String> {
        let files = self.last()?.files.into_iter();
        let files = files.filter(|f| f.kind == StatusKind::Conflicted);
        Ok(files.map(|f| f.path).collect())
    }

    fn in_conflict(&self, path: &Path) -> Result<String, String> {
        let rel = self.rel(path)?;
        let plain = rel.trim_start_matches("./");
        match self.unresolved()?.iter().any(|p| p == plain) {
            true => Ok(rel),
            false => Err(format!("{plain} isn't in conflict")),
        }
    }
}

impl Merging for Lore {
    fn stopped(&self) -> Option<Operation> {
        let state = lock(&self.state);
        let merging = state.last.as_ref().is_some_and(|s| s.merging);
        merging.then_some(Operation::Merge)
    }

    fn heading(&self) -> String {
        match self.last() {
            Ok(seen) => format!("Merging into branch {}", seen.branch),
            Err(_) => "Merging".into(),
        }
    }

    fn says_conflicts(&self, said: &str) -> bool {
        said.contains(CONFLICTS)
    }

    fn conflicted(&self) -> Result<Vec<Conflicted>, String> {
        let files = self.unresolved()?.into_iter().map(|rel| {
            let path = cli::absolute(&self.root, &rel);
            let beside = Beside::read(&path);
            // A file both added has an empty base.
            let changed = match beside.base.as_deref() {
                None | Some([]) => StatusKind::Added,
                _ => StatusKind::Modified,
            };
            let kind = |deleted| match deleted {
                true => StatusKind::Deleted,
                // One deleted it, so there was one to change.
                false if beside.deleted() != (false, false) => StatusKind::Modified,
                false => changed,
            };
            let (ours, theirs) = beside.deleted();
            Conflicted {
                ours: kind(ours),
                theirs: kind(theirs),
                names: None,
                path,
            }
        });
        Ok(files.collect())
    }

    fn conflict(&self, path: &Path) -> Result<Conflict, String> {
        self.in_conflict(path)?;
        let beside = Beside::read(path);
        Ok(match beside.deleted() {
            (true, _) => match beside.theirs.as_deref().and_then(text) {
                Some(theirs) => Conflict::DeletedByUs { theirs },
                None => Conflict::Binary,
            },
            (_, true) => match std::fs::read(path).ok().as_deref().and_then(text) {
                Some(ours) => Conflict::DeletedByThem { ours },
                None => Conflict::Binary,
            },
            _ => {
                let side = |bytes: &Option<Vec<u8>>| text(bytes.as_deref().unwrap_or_default());
                let sides = (side(&beside.base), side(&beside.mine), side(&beside.theirs));
                match sides {
                    (Some(base), Some(ours), Some(theirs)) => {
                        Conflict::Text(Sides { base, ours, theirs })
                    }
                    _ => Conflict::Binary,
                }
            }
        })
    }

    fn settle(&self, path: &Path, how: Resolution) -> Result<(), String> {
        self.in_conflict(path)?;
        let beside = Beside::read(path);
        let deleted = beside.deleted();
        let side = match how {
            Resolution::Delete => None,
            Resolution::Ours if deleted.0 => None,
            Resolution::Theirs if deleted.1 => None,
            // As it is on disk.
            Resolution::Ours if deleted.1 => return self.mark_resolved(path),
            Resolution::Ours => Some(beside.mine),
            Resolution::Theirs => Some(beside.theirs),
        };
        match side {
            Some(bytes) => {
                let bytes = bytes.ok_or("Lore didn't leave that version of the file")?;
                std::fs::write(path, bytes).map_err(|e| e.to_string())?;
            }
            None if path.exists() => std::fs::remove_file(path).map_err(|e| e.to_string())?,
            None => {}
        }
        self.mark_resolved(path)
    }

    fn mark_resolved(&self, path: &Path) -> Result<(), String> {
        let rel = self.in_conflict(path)?;
        self.write(|| self.run(&["branch", "merge", "resolve", "--", &rel]))?;
        // It says it worked with a path it passed over.
        match self.in_conflict(path) {
            Ok(_) => Err(format!("Lore didn't take {rel} as resolved")),
            Err(_) => Ok(()),
        }
    }

    fn resume(&self, _operation: Operation) -> Result<String, String> {
        let seen = self.last()?;
        if !seen.merging {
            return Err("No merge is under way".into());
        }
        let message = format!("Merge into {}", seen.branch);
        self.write(|| {
            let seen = self.look()?;
            self.commit_only(&seen, &[], &message)
        })?;
        Ok("Merged".into())
    }

    fn abort(&self, _operation: Operation) -> Result<String, String> {
        self.write(|| {
            let aside = Aside::keep(&self.root, self.beside_the_merge()?)?;
            let done = self.run(&["branch", "merge", "abort"]);
            aside.put_back()?;
            done.map_err(String::from)
        })?;
        Ok("Merge aborted".into())
    }
}
