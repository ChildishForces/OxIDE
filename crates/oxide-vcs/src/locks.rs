//! Files held for one person at a time ([`Repository::locks`]): for those
//! that can't be merged, such as pictures and maps. Kept by the system's
//! server, so asking takes as long as it does.
//!
//! [`Repository::locks`]: crate::Repository::locks

use std::path::PathBuf;

/// Who holds a lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The user of this working copy.
    Me,
    /// Someone else, by the name the system shows.
    Other(String),
    /// The server doesn't say (it has no sign-in): it may be the user.
    Unknown,
}

/// A locked file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// The file, absolute.
    pub path: PathBuf,
    pub owner: Owner,
    /// When it was locked, in Unix seconds.
    pub since: Option<i64>,
}

/// What a system that locks files does. Never called on the UI thread.
pub trait Locks {
    /// The files locked, by anyone, as far as the current branch goes.
    fn list(&self) -> Result<Vec<Lock>, String>;

    /// Hold `files` for the user: all of them, or none and an error that
    /// says who has one. Those the user holds already are no error.
    fn lock(&self, files: &[PathBuf]) -> Result<(), String>;

    /// Let go of `files`. Another's lock is let go only if the server
    /// allows the user that; the system never does it in another's name.
    fn unlock(&self, files: &[PathBuf]) -> Result<(), String>;

    /// Hear of locks changing: `changed` is called, on a thread of the
    /// system's, whenever they may have, until what's returned is dropped.
    /// A server that can't be reached is tried again, ever less often.
    fn watch(&self, changed: Box<dyn Fn() + Send>) -> Box<dyn Send>;
}
