//! The history (D-1798458746): commits, branches and tags, searches, and the
//! files commits changed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::dates::{date_of, when};
use crate::{FileStatus, LogChange, Repository, StatusKind};

/// A commit in the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    /// Its full id.
    pub id: String,
    /// Its parents' ids, the one it was committed on first.
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since the epoch, and the author's UTC offset (seconds).
    pub time: i64,
    pub offset: i32,
    /// The message's first line.
    pub summary: String,
    pub message: String,
    /// What it is as a change, in a system that rewrites them
    /// ([`Repository::rewriting`](crate::Repository::rewriting)).
    pub change: Option<LogChange>,
}

impl Commit {
    pub fn short(&self) -> &str {
        &self.id[..self.id.len().min(8)]
    }

    /// The id to show for it: a change's own, which stays when it's
    /// rewritten, else the start of the commit's.
    pub fn shown_id(&self) -> &str {
        match &self.change {
            Some(change) => change.short_id(),
            None => self.short(),
        }
    }

    /// When, as IntelliJ's log shows it, in the author's time zone:
    /// `Today 14:02`, `Yesterday 09:30`, else `22/11/2026` (`now` is the
    /// current time, seconds since the epoch).
    pub fn when(&self, now: i64) -> String {
        when(self.time, self.offset, now)
    }

    /// The day, `22/11/2026` (or as the date format says, S19), in the
    /// author's time zone.
    pub fn date(&self) -> String {
        date_of(self.time, self.offset)
    }
}

/// A branch or tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub commit: String,
    pub kind: RefKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

/// What the log is searched for (D-312): the whole history, not just
/// what's loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LogQuery {
    /// In a commit's message (any case), or the start of its id.
    pub text: String,
    /// The commits these branches reach (else every branch's; D-436).
    pub branches: Vec<String>,
    /// Authors' names, any of them (D-436).
    pub users: Vec<String>,
    /// The user the system commits as, as an author too: the User
    /// filter's "me" (D-436).
    pub me: bool,
    pub since: Option<When>,
    pub until: Option<When>,
    /// Commits touching any of these (relative to the repository).
    pub paths: Vec<String>,
    /// `text` is a regular expression (an extended one), and matches case
    /// as typed (else any case) (D-428).
    pub regex: bool,
    pub match_case: bool,
}

/// A time a search is bound by. Not a moment: the same search asked again
/// is equal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum When {
    /// Seconds before the search.
    Ago(u64),
    /// A local date and time, `2026-11-01 00:00:00`.
    Local(String),
}

/// A merge commit's files (S24): those it changed against every parent
/// (its resolutions), and, for each parent, all it changed against it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeFiles {
    pub merged: Vec<FileStatus>,
    /// Each parent's id, and the files.
    pub parents: Vec<(String, Vec<FileStatus>)>,
}

/// Merge `id`'s files against its `parents`.
pub fn merge_files(
    repo: &dyn Repository,
    id: &str,
    parents: &[String],
) -> Result<MergeFiles, String> {
    let mut each = Vec::new();
    for parent in parents {
        each.push((parent.clone(), repo.files_between(parent, id)?));
    }
    // In every parent's list: added (or deleted) if it was against each.
    let mut merged: BTreeMap<PathBuf, (usize, StatusKind)> = BTreeMap::new();
    for file in each.iter().flat_map(|(_, files)| files) {
        let (count, kind) = merged.entry(file.path.clone()).or_insert((0, file.kind));
        *count += 1;
        if *kind != file.kind {
            *kind = StatusKind::Modified;
        }
    }
    let merged = merged
        .into_iter()
        .filter(|(_, (count, _))| *count == parents.len())
        .map(|(path, (_, kind))| FileStatus { path, kind })
        .collect();
    Ok(MergeFiles {
        merged,
        parents: each,
    })
}

/// A file in several commits' changes combined (S24, IntelliJ's for a
/// multi-selection in the log): its status overall, and the two versions
/// compared: `commit`'s (the newest selected commit that changed it)
/// against `parent` (the version before the oldest that did).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombinedFile {
    pub kind: StatusKind,
    pub path: PathBuf,
    pub commit: String,
    pub parent: Option<String>,
}

/// Several commits' changes combined: each file once, from before the
/// oldest of `commits` that changed it to the newest that did. `commits`
/// are (id, first parent), newest first, as the log lists them; a file
/// added and then deleted among them is left out.
pub fn combined_files(
    repo: &dyn Repository,
    commits: &[(String, Option<String>)],
) -> Result<Vec<CombinedFile>, String> {
    // Per file: its first status, and its last with its versions.
    let mut by_path: BTreeMap<PathBuf, (StatusKind, CombinedFile)> = BTreeMap::new();
    for (id, parent) in commits.iter().rev() {
        for FileStatus { path, kind } in repo.commit_files(id)? {
            let e = by_path.entry(path.clone()).or_insert_with(|| {
                let file = CombinedFile {
                    kind,
                    path,
                    commit: id.clone(),
                    parent: parent.clone(),
                };
                (kind, file)
            });
            e.1.kind = kind;
            e.1.commit = id.clone();
        }
    }
    Ok(by_path
        .into_values()
        .filter_map(|(first, mut f)| {
            f.kind = match (first, f.kind) {
                (StatusKind::Added, StatusKind::Deleted) => return None,
                (StatusKind::Added, _) => StatusKind::Added,
                (_, StatusKind::Deleted) => StatusKind::Deleted,
                _ => StatusKind::Modified,
            };
            Some(f)
        })
        .collect())
}

/// [`Repository::commit_text`](crate::Repository::commit_text) from the
/// commit found and its changes as a patch.
pub(crate) fn commit_text(
    found: Vec<Commit>,
    patch: impl FnOnce(&Commit) -> Result<String, String>,
) -> Result<String, String> {
    let commit = found.into_iter().next().ok_or("No such commit")?;
    let patch = patch(&commit)?;
    let message: Vec<String> = commit
        .message
        .lines()
        .map(|l| format!("    {l}").trim_end().to_string())
        .collect();
    Ok(format!(
        "commit {}\nAuthor: {} <{}>\nDate:   {}\n\n{}\n\n{patch}",
        commit.id,
        commit.author,
        commit.email,
        crate::time_as("d MMM yyyy HH:mm:ss", commit.time, commit.offset),
        message.join("\n"),
    ))
}
