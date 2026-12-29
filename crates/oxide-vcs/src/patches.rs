//! Changes as patch files ([`Patches`]).

use std::path::PathBuf;

/// Making patches of a repository's changes, and applying any
/// ([`Repository::patches`]): Git's format, binary files too.
///
/// [`Repository::patches`]: crate::Repository::patches
pub trait Patches {
    /// What these commits changed together, the oldest first.
    fn of_commits(&self, ids: &[String]) -> Result<String, String>;

    /// The changes not committed (in a system with a current change, that
    /// change's) to `files` (absolute; none: to every file), new ones too.
    fn of_changes(&self, files: &[PathBuf]) -> Result<String, String>;

    /// Apply a patch to the files on disk, merging where it doesn't fit as
    /// it is; what doesn't merge is marked in the files. What there is to
    /// say of it.
    fn apply(&self, patch: &str) -> Result<String, String>;
}
