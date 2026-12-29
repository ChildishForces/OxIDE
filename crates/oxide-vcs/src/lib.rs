//! Version control, whichever system a project uses (ADR 0027): what the
//! workbench's shared windows ask of one, and the types they show.
//!
//! A system's crate (`oxide-git`) implements [`Repository`]. What only one
//! system does stays in its crate.
//!
//! Everything here blocks: call it off the UI thread.

mod annotate;
mod branches;
mod dates;
mod diff;
mod graph;
mod history;
mod hosting;
pub mod locks;
pub mod merge;
mod operations;
mod patches;
mod remote;
mod remotes;
mod rewriting;
mod working;

use std::ops::Range;
use std::path::{Path, PathBuf};

pub use annotate::{Annotations, Blame, BlameLine, BlameOptions, LineCommits, Movements};
pub use branches::{
    BranchOps, BranchRef, Branches, Checkout, DeletedBranch, LocalChanges, NewBranch, Operation,
    Target, local_name,
};
pub use dates::{date_of, pretty_dates, set_date_format, time_as, when};
pub use diff::{
    LineChange, LineChangeKind, char_changes, line_changes, unified_text, word_changes,
};
pub use graph::{GraphRow, graph};
pub use history::{
    CombinedFile, Commit, LogQuery, MergeFiles, Ref, RefKind, When, combined_files, merge_files,
};
pub use hosting::{Hosting, PullRequest, describe_pull_request};
pub use operations::{Logged, Operations};
pub use patches::Patches;
pub use remote::{
    PushError, PushInfo, PushRequest, Remote, TagMode, UpdateMethod, UpdateOptions, Updated,
};
pub use remotes::{RemoteAddress, Remotes, check_remote, unreachable_remote};
pub use rewriting::{LogChange, Moved, Place, Rewriting, Tags};
pub use working::{Change, Parent, Part, WorkingChange};

/// A changed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatus {
    /// Absolute.
    pub path: PathBuf,
    pub kind: StatusKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StatusKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
    /// Ignored (S15: the Commit window's Ignored Files, when shown).
    Ignored,
}

impl StatusKind {
    /// Its letter in a list of changes.
    pub fn letter(self) -> char {
        match self {
            StatusKind::Modified => 'M',
            StatusKind::Added => 'A',
            StatusKind::Deleted => 'D',
            StatusKind::Renamed => 'R',
            StatusKind::Untracked => '?',
            StatusKind::Conflicted => 'U',
            StatusKind::Ignored => '!',
        }
    }
}

/// What may have changed since the last status. A system that looks at the
/// disk itself needn't read it; one that has to be told what changed does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Anything: on opening, and after an operation.
    Everything,
    /// These files and folders (absolute), as the file watcher saw.
    Paths(Vec<PathBuf>),
}

impl Changed {
    /// Both changes as one.
    pub fn and(self, other: Changed) -> Changed {
        match (self, other) {
            (Changed::Paths(mut a), Changed::Paths(b)) => {
                a.extend(b);
                a.sort();
                a.dedup();
                Changed::Paths(a)
            }
            _ => Changed::Everything,
        }
    }
}

/// A repository's state, read at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The revision the working files are compared with ([`Revision::Current`]),
    /// or `None` before the first.
    pub current: Option<String>,
    /// Changed and untracked files, sorted by path.
    pub files: Vec<FileStatus>,
}

/// A revision to read a file at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Revision {
    /// The one the working files are compared with (Git's `HEAD`; the change
    /// before the current one, with a [`WorkingChange`]).
    Current,
    /// By its id, or another name the system has for it: a branch, a tag.
    Id(String),
}

/// A file at a revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// With `\n` line ends, as the editor keeps it.
    Text(String),
    /// It isn't in that revision.
    Missing,
    Binary,
    /// Larger than asked for: its size in bytes.
    TooLarge(u64),
}

impl Content {
    pub fn into_text(self) -> Option<String> {
        match self {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// How to make a commit. The default is a plain one, which every system
/// can make; one asked for something it can't do fails and says so,
/// rather than leave it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommitOptions {
    /// Replace the current revision instead of adding one.
    pub amend: bool,
    /// With `amend`, the commit to amend (S24), when not the current one:
    /// the changes committed, then folded into it with the message.
    pub amend_target: Option<String>,
    pub signoff: bool,
    /// Another author: `Name <email>`.
    pub author: Option<String>,
    /// Skip the hooks (Run Git hooks off).
    pub no_verify: bool,
}

/// A commit made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// What the system said.
    pub said: String,
    /// The id of the revision its changes are against; `None` for the
    /// first.
    pub before: Option<String>,
}

/// A file's state in the staging area ([`Index`]): what's staged (the
/// index against the current revision), what isn't (the working file
/// against the index), or untracked or unmerged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageEntry {
    /// Absolute.
    pub path: PathBuf,
    pub staged: Option<StatusKind>,
    pub unstaged: Option<StatusKind>,
    pub untracked: bool,
    pub unmerged: bool,
}

/// No limit on a file's size ([`Repository::content`]).
pub const NO_LIMIT: u64 = u64::MAX;

/// A version control system: how its repositories are recognized, before
/// one is opened. `is_root` and `is_state` only look at names and what's
/// there: they're for folders that may not be trusted too.
pub trait System: Sync {
    /// Its name, as the user knows it: "Git".
    fn name(&self) -> &'static str;

    /// How working in it differs from the others, in a line, for whoever
    /// has to choose one.
    fn about(&self) -> &'static str {
        ""
    }

    /// The folder a repository keeps itself in (`.git`): never shown,
    /// searched or watched as the project's files.
    fn folder(&self) -> &'static str;

    /// The repository `path` is in: the nearest, from it up.
    fn find(&self, path: &Path) -> Option<std::sync::Arc<dyn Repository>>;

    /// The repositories inside `project`, itself left out: their folders.
    fn inside(&self, project: &Path) -> Vec<PathBuf>;

    /// Whether `dir` is a repository's own folder.
    fn is_root(&self, dir: &Path) -> bool;

    /// Whether `path` is where the repository at `root` keeps its state
    /// (what's checked out, its branches): when it changes, the repository
    /// is read again.
    fn is_state(&self, root: &Path, path: &Path) -> bool;
}

/// A repository the project's files are in, read from any thread.
pub trait Repository: Send + Sync {
    /// Its system's name ([`System::name`]).
    fn system(&self) -> &'static str;

    /// The working files' folder (canonical).
    fn root(&self) -> &Path;

    /// What differs from the current revision. `changed` is all that may
    /// have since the last call.
    fn status(&self, changed: &Changed) -> Result<Status, String>;

    /// `path` (absolute) at a revision. A file over `limit` bytes is
    /// [`Content::TooLarge`], found without fetching it.
    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String>;

    /// Commit `files` (absolute) as they are on disk, and nothing else,
    /// whatever is staged. None, amending: only the message changes.
    fn commit(
        &self,
        files: &[PathBuf],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String>;

    /// Put files back as they are in the current revision. An added file
    /// isn't one any more, but stays on disk.
    fn revert(&self, files: &[FileStatus]) -> Result<(), String>;

    /// Every branch's commits, newest first, at most `limit`.
    fn log(&self, limit: usize) -> Result<Vec<Commit>, String>;

    /// The commits `query` finds in the whole history, newest first, at
    /// most `limit`. What the system can't search by is an error.
    fn search(&self, query: &LogQuery, limit: usize) -> Result<Vec<Commit>, String>;

    /// Branches and tags and the commits they're at.
    fn refs(&self) -> Result<Vec<Ref>, String>;

    /// The files a commit changed against the one it was committed on
    /// (all of them, for the first): added, deleted or modified. A renamed
    /// file is one deleted and one added.
    fn commit_files(&self, id: &str) -> Result<Vec<FileStatus>, String>;

    /// The files that differ between two commits, as
    /// [`commit_files`](Self::commit_files) gives them.
    fn files_between(&self, old: &str, new: &str) -> Result<Vec<FileStatus>, String>;

    /// The commits that changed a file or folder (absolute), newest first,
    /// each with the path it had there: a file is followed through its
    /// renames, if the system can.
    fn file_history(&self, path: &Path) -> Result<Vec<(Commit, PathBuf)>, String>;

    /// The commits `to` has, newest first, at most `limit`; with `without`,
    /// only those that one hasn't.
    fn log_of(
        &self,
        to: &Revision,
        without: Option<&Revision>,
        limit: usize,
    ) -> Result<Vec<Commit>, String>;

    /// The id of the commit a name (a branch, a tag, the start of an id)
    /// stands for.
    fn resolve(&self, name: &str) -> Result<String, String>;

    /// The files on disk that differ from a revision, under `scope` (a
    /// file or folder, absolute) if given. Untracked files aren't listed.
    fn changed_since(&self, at: &Revision, scope: Option<&Path>)
    -> Result<Vec<FileStatus>, String>;

    /// A commit as text: who made it and when, its message, and what it
    /// changed as a patch.
    fn commit_text(&self, id: &str) -> Result<String, String> {
        history::commit_text(self.log_of(&Revision::Id(id.into()), None, 1)?, |commit| {
            let files = self.commit_files(&commit.id)?;
            let mut patch = String::new();
            for file in files {
                // Missing (added, deleted), or an error: no text.
                let read = |at: &str| {
                    let at = Revision::Id(at.to_string());
                    self.content(&file.path, &at, NO_LIMIT).ok()
                };
                let old = commit.parents.first().and_then(|p| read(p));
                let new = read(&commit.id);
                let binary = [&old, &new]
                    .into_iter()
                    .any(|c| matches!(c, Some(Content::Binary)));
                let old = old.and_then(Content::into_text);
                let new = new.and_then(Content::into_text);
                let rel = file.path.strip_prefix(self.root()).unwrap_or(&file.path);
                let rel = rel.to_string_lossy();
                if binary {
                    patch.push_str(&format!("Binary file {rel} changed\n"));
                } else {
                    patch.push_str(&unified_text(&rel, old.as_deref(), new.as_deref()));
                }
            }
            Ok(patch)
        })
    }

    /// The files the current revision's commits of the last `seconds`
    /// changed: absolute, sorted.
    fn changed_lately(&self, seconds: i64) -> Result<Vec<PathBuf>, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut files = Vec::new();
        for commit in self.log_of(&Revision::Current, None, 1000)? {
            if commit.time < now - seconds {
                break;
            }
            let changed = self.commit_files(&commit.id)?;
            files.extend(changed.into_iter().map(|f| f.path));
        }
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// When each of the newest `limit` commits was committed, by its id: a
    /// system that keeps only when it was written answers with that.
    fn commit_times(&self, limit: usize) -> Result<Vec<(String, i64)>, String> {
        let log = self.log(limit)?;
        Ok(log.into_iter().map(|c| (c.id, c.time)).collect())
    }

    /// The files and folders left out of version control, absolute; a
    /// folder that's ignored whole once, as itself. None, for a system
    /// that can't list them.
    fn ignored(&self) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }

    /// The email address the user's own commits have, if it's known.
    fn user_email(&self) -> Option<String> {
        None
    }

    /// Its branches, if the system has them.
    fn branches(&self) -> Option<&dyn BranchOps> {
        None
    }

    /// Operations that stop on conflicts, if the system has them.
    fn merging(&self) -> Option<&dyn merge::Merging> {
        None
    }

    /// The server its commits are shared through, if there can be one. A
    /// repository with none set up still answers.
    fn remote(&self) -> Option<&dyn Remote> {
        None
    }

    /// Setting up those servers, if there can be several, by name.
    fn remotes(&self) -> Option<&dyn Remotes> {
        None
    }

    /// Making patches of its changes and applying them, if the system can.
    fn patches(&self) -> Option<&dyn Patches> {
        None
    }

    /// The history of some of a file's lines, if the system can.
    fn line_history(&self) -> Option<&dyn LineHistory> {
        None
    }

    /// Who changed each line of a file, if the system can.
    fn annotations(&self) -> Option<&dyn Annotations> {
        None
    }

    /// Committing part of a file's changes, if the system can.
    fn partial(&self) -> Option<&dyn PartialCommits> {
        None
    }

    /// The staging area, if the system has one that keeps the text staged.
    fn index(&self) -> Option<&dyn Index> {
        None
    }

    /// Files held for one person at a time, if the system has that.
    fn locks(&self) -> Option<&dyn locks::Locks> {
        None
    }

    /// The change the working files are part of, if the system works that
    /// way.
    fn working_change(&self) -> Option<&dyn WorkingChange> {
        None
    }

    /// Rewriting any change of the history, if the system works that way.
    /// Its commits say what they are as changes ([`Commit::change`]).
    fn rewriting(&self) -> Option<&dyn Rewriting> {
        None
    }

    /// What GitHub's and GitLab's features ask, if its commits are Git's.
    fn hosting(&self) -> Option<&dyn Hosting> {
        None
    }

    /// What was done to it, and undoing that, if the system keeps a record.
    fn operations(&self) -> Option<&dyn Operations> {
        None
    }

    /// Making and deleting tags, if the system can.
    fn tags(&self) -> Option<&dyn Tags> {
        None
    }
}

/// Some lines' history ([`Repository::line_history`]).
pub trait LineHistory {
    /// The commits that changed `lines` (0-based) of `path` as it is in the
    /// current revision, newest first.
    fn commits(&self, path: &Path, lines: Range<usize>) -> Result<Vec<Commit>, String>;
}

/// Commits of files whose text isn't what's on disk
/// ([`Repository::partial`]).
pub trait PartialCommits {
    /// Commit `whole` as on disk and each of `parts` as given (its bytes),
    /// and nothing else. The working files aren't touched.
    fn commit_parts(
        &self,
        whole: &[PathBuf],
        parts: &[(PathBuf, Vec<u8>)],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String>;
}

/// A staging area: each file's text for the next commit, apart from the
/// disk's ([`Repository::index`]).
pub trait Index {
    /// Every changed file's staged and unstaged state.
    fn status(&self) -> Result<Vec<StageEntry>, String>;

    /// A file's staged text, with `\n` line ends; `None` if it isn't in the
    /// index or isn't text.
    fn text(&self, path: &Path) -> Option<String>;

    /// Stage `bytes` as the file's content.
    fn set(&self, path: &Path, bytes: &[u8]) -> Result<(), String>;

    /// Stage files as they are on disk, deletions too.
    fn stage(&self, paths: &[PathBuf]) -> Result<(), String>;

    /// Stage every change; with `tracked_only`, not new files.
    fn stage_all(&self, tracked_only: bool) -> Result<(), String>;

    /// Put files' staged state back to the current revision's.
    fn unstage(&self, paths: &[PathBuf]) -> Result<(), String>;

    /// Commit what's staged; with `all`, every tracked change instead.
    fn commit(
        &self,
        message: &str,
        options: &CommitOptions,
        all: bool,
    ) -> Result<Committed, String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_add_up() {
        let paths = |ps: &[&str]| Changed::Paths(ps.iter().map(PathBuf::from).collect());
        assert_eq!(
            paths(&["/b", "/a"]).and(paths(&["/b", "/c"])),
            paths(&["/a", "/b", "/c"])
        );
        assert_eq!(paths(&["/a"]).and(Changed::Everything), Changed::Everything);
        assert_eq!(Changed::Everything.and(paths(&["/a"])), Changed::Everything);
    }
}
