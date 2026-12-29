//! Sharing commits with a server: fetching, updating and pushing
//! ([`Remote`]), and what the Push dialog and Update Project show.

use std::path::PathBuf;

use crate::{Commit, FileStatus};

/// Which tags a push sends too (IntelliJ's Push tags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagMode {
    All,
    /// Those on the commits pushed (Current Branch).
    Follow,
}

/// What pushing a branch would do.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PushInfo {
    /// The branch pushed (`None`: on no branch).
    pub branch: Option<String>,
    /// The remotes, by name, and the one pushed to.
    pub remotes: Vec<String>,
    pub remote: Option<String>,
    /// The branch pushed to there (the upstream's, else the same name).
    pub target: String,
    /// The branch has an upstream (else pushing sets it, as IntelliJ's
    /// "New" target does).
    pub has_upstream: bool,
    /// The target exists at the remote (as last fetched).
    pub target_exists: bool,
    /// The commits pushed, newest first.
    pub commits: Vec<Commit>,
    /// There are more than those: only the newest are read.
    pub more: bool,
    /// The remote's commits the branch hasn't (as last fetched): a push
    /// would be rejected.
    pub diverged: usize,
    /// The repository has a hook that runs before a push (the Run Git
    /// hooks option).
    pub pre_push_hook: bool,
}

/// A push, as the dialog's choices say.
#[derive(Clone, Debug, PartialEq)]
pub struct PushRequest {
    pub remote: String,
    pub branch: String,
    pub target: String,
    /// Set the upstream (a branch without one, IntelliJ's "New").
    pub set_upstream: bool,
    /// Replace the remote's commits: `true` only if they're those last
    /// fetched (Git's lease), `false` whatever they are.
    pub force: Option<bool>,
    pub tags: Option<TagMode>,
    /// Skip the hooks (Run Git hooks off).
    pub no_verify: bool,
}

/// Why a push failed.
#[derive(Clone, Debug, PartialEq)]
pub enum PushError {
    /// The remote has commits the branch hasn't: IntelliJ's Push Rejected.
    Rejected(String),
    Other(String),
}

/// How an update brings in what arrived, where there are commits on both
/// sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateMethod {
    #[default]
    Merge,
    Rebase,
}

/// How to update (Update Project's dialog).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateOptions {
    pub method: UpdateMethod,
    /// Shelve local changes in this folder meanwhile, rather than keep them
    /// the system's own way (Git's stash).
    pub shelf: Option<PathBuf>,
}

/// What Update Project did (S15): the current revision before and after,
/// and the commits and files that arrived (none: it was up to date).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Updated {
    pub branch: String,
    pub before: String,
    pub after: String,
    /// Newest first.
    pub commits: Vec<Commit>,
    pub files: Vec<FileStatus>,
    /// Submodules updated, if there are any.
    pub submodules: bool,
}

/// A server's side of a repository ([`Repository::remote`]). Everything
/// here may take as long as the network does.
///
/// [`Repository::remote`]: crate::Repository::remote
pub trait Remote {
    /// The servers set up, by name, and their addresses.
    fn addresses(&self) -> Result<Vec<(String, String)>, String>;

    /// The one way it brings in the server's commits, whatever's asked for;
    /// `None`: either. A constant, as is [`forces`](Self::forces): asked on
    /// the UI thread.
    fn only_method(&self) -> Option<UpdateMethod> {
        Some(UpdateMethod::Merge)
    }

    /// Whether a push can replace the server's commits, and send tags.
    fn forces(&self) -> bool {
        false
    }

    /// Ask the remotes what's new. The working files stay as they are.
    fn fetch(&self) -> Result<String, String>;

    /// Files with changes here, not committed, that the upstream's new
    /// commits change too (as last fetched): absolute.
    fn incoming_conflicts(&self) -> Vec<PathBuf>;

    /// Bring in the upstream's commits, local changes kept around it.
    fn update(&self, options: &UpdateOptions) -> Result<Updated, String>;

    /// Bring in the upstream's commits, the way the repository is set up
    /// to (`git pull`).
    fn pull(&self) -> Result<String, String>;

    /// Move a branch that isn't current on to its upstream; an error if it
    /// has commits of its own.
    fn update_branch(&self, name: &str) -> Result<String, String>;

    /// What pushing `branch` (`None`: the current one) to `remote`'s
    /// `target` would send (`None`s: the upstream's, or the first choice
    /// of the system's).
    fn outgoing(
        &self,
        branch: Option<&str>,
        remote: Option<&str>,
        target: Option<&str>,
    ) -> Result<PushInfo, String>;

    /// Push. What was done, in a line.
    fn push(&self, request: &PushRequest) -> Result<String, PushError>;

    /// Push the current branch where it goes, its upstream set the first
    /// time.
    fn push_current(&self) -> Result<String, String>;

    /// After a rejection: bring in the target's commits, then push again.
    fn update_and_push(
        &self,
        request: &PushRequest,
        method: UpdateMethod,
    ) -> Result<String, PushError>;

    /// Delete a branch (`origin/x`) at its remote.
    fn delete_branch(&self, remote_branch: &str) -> Result<String, String>;
}
