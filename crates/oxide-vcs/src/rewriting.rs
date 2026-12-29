//! Any change of the history rewritten ([`Repository::rewriting`]), not
//! only the current one, in a system whose changes stay themselves as they
//! are (ADR 0028). Those after a rewritten one are put on it again, so
//! nothing ever stops part way: what conflicts keeps its conflict.
//!
//! Changes are named by what the log has for them ([`Commit::id`]), even
//! one they had before something else rewrote them.
//!
//! [`Repository::rewriting`]: crate::Repository::rewriting
//! [`Commit::id`]: crate::Commit::id

use std::path::PathBuf;

/// What the log says of a commit that's a change ([`Commit::change`]).
///
/// [`Commit::change`]: crate::Commit::change
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogChange {
    /// Stays the same while the change is rewritten.
    pub id: String,
    /// The working files are in it.
    pub current: bool,
    /// The system won't rewrite it: others may have it already.
    pub fixed: bool,
    /// It has files in conflict.
    pub conflict: bool,
    /// It changes no file. A merge's isn't said.
    pub empty: bool,
    /// Another commit has the same id: it was rewritten in two ways at
    /// once.
    pub divergent: bool,
}

impl LogChange {
    /// Its id, short enough to show.
    pub fn short_id(&self) -> &str {
        self.id.get(..8).unwrap_or(&self.id)
    }
}

/// What a rebase takes along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Moved {
    /// The changes named: those after them are put on what's before them.
    #[default]
    Alone,
    /// Those after them too.
    WithLater,
    /// All that the destination hasn't of the lines they're on.
    Line,
}

/// Where changes go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// On this one, beside what's there.
    On(String),
    /// Between this one and those after it.
    After(String),
    /// Between this one and what it's on.
    Before(String),
}

impl Place {
    /// The change it's about.
    pub fn at(&self) -> &str {
        match self {
            Place::On(id) | Place::After(id) | Place::Before(id) => id,
        }
    }
}

/// Changes to the history. Each answers with what's worth telling, such as
/// conflicts it made; nothing, usually. Never called on the UI thread.
pub trait Rewriting {
    /// Give a change this description.
    fn reword(&self, id: &str, description: &str) -> Result<String, String>;

    /// Go back to a change: the working files become its, and what's done
    /// to them is done to it.
    fn edit(&self, id: &str) -> Result<String, String>;

    /// Start a new, empty change on these, and go to it: on several, it's a
    /// merge.
    fn start_on(&self, ids: &[String]) -> Result<String, String>;

    /// Move all that's in `ids` into `into`, which gets this description.
    fn squash_into(&self, ids: &[String], into: &str, description: &str) -> Result<String, String>;

    fn rebase(&self, ids: &[String], moved: Moved, to: &Place) -> Result<String, String>;

    /// Copy changes there (Git's cherry-pick, onto any change).
    fn duplicate(&self, ids: &[String], to: &Place) -> Result<String, String>;

    /// Undo changes with new ones, before the current one.
    fn reverse(&self, ids: &[String]) -> Result<String, String>;

    /// Take changes out of the history.
    fn drop(&self, ids: &[String]) -> Result<String, String>;

    /// Take a change's changes to some files (absolute) out of it.
    fn drop_files(&self, id: &str, files: &[PathBuf]) -> Result<String, String>;

    /// Make a change's changes to some files (absolute) one of their own,
    /// before it.
    fn extract_files(
        &self,
        id: &str,
        files: &[PathBuf],
        description: &str,
    ) -> Result<String, String>;

    /// Move a change's changes to some files (absolute) into another.
    fn move_files(&self, id: &str, files: &[PathBuf], into: &str) -> Result<String, String>;
}

/// Names for commits that stay where they're put
/// ([`Repository::tags`](crate::Repository::tags)).
pub trait Tags {
    /// `at`: a branch, tag or revision.
    fn create(&self, name: &str, at: &str) -> Result<(), String>;

    /// Here only: a server's stays.
    fn delete(&self, name: &str) -> Result<(), String>;
}
