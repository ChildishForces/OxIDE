//! Version control, whichever system a project uses (ADR 0027): what the
//! workbench's shared windows ask of one, and the types they show.
//!
//! A system's crate (`oxide-git`) implements [`Repository`]. What only one
//! system does stays in its crate.
//!
//! Everything here blocks: call it off the UI thread.

use std::path::{Path, PathBuf};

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
    /// The one the working files are compared with (Git's `HEAD`).
    Current,
    /// By its full id.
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

/// No limit on a file's size ([`Repository::content`]).
pub const NO_LIMIT: u64 = u64::MAX;

/// A repository the project's files are in, read from any thread.
pub trait Repository: Send + Sync {
    /// The working files' folder (canonical).
    fn root(&self) -> &Path;

    /// What differs from the current revision. `changed` is all that may
    /// have since the last call.
    fn status(&self, changed: &Changed) -> Result<Status, String>;

    /// `path` (absolute) at a revision. A file over `limit` bytes is
    /// [`Content::TooLarge`], found without fetching it.
    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String>;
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
