//! Branches as the title bar's widget, its popup and the log's side pane
//! show them, and what they do with them ([`BranchOps`]).

/// A branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchRef {
    /// `main`, or `origin/main` for a remote one.
    pub name: String,
    pub remote: bool,
    /// What it tracks (`origin/main`), if anything.
    pub upstream: Option<String>,
    /// Commits it has that its upstream hasn't, and the other way.
    pub ahead: u32,
    pub behind: u32,
    pub commit: String,
    /// Its commit's time (seconds since the epoch).
    pub time: i64,
}

/// An operation stopped part way through. A system has those it can stop
/// in: they're named as Git names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Rebase,
    Merge,
    CherryPick,
    Revert,
    /// Applying patches (`git am`).
    Am,
}

impl Operation {
    /// "Rebasing main", or "Rebasing" without a branch (OpenIDEA's
    /// `operationTitle`).
    pub fn title(self, head: Option<&str>) -> String {
        let (verb, to) = match self {
            Operation::Rebase => ("Rebasing", false),
            Operation::Merge => ("Merging", false),
            Operation::CherryPick => ("Cherry-picking", false),
            Operation::Revert => ("Reverting", false),
            Operation::Am => ("Applying patches", true),
        };
        match head {
            Some(h) if to => format!("{verb} to {h}"),
            Some(h) => format!("{verb} {h}"),
            None => verb.to_string(),
        }
    }

    /// Its name in messages: "rebase", "merge"…
    pub fn word(self) -> &'static str {
        match self {
            Operation::Rebase => "rebase",
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Am => "am",
        }
    }
}

/// A repository's branches, and where it is among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    /// The current branch's short name, or `None` when on none (Git's
    /// detached `HEAD`).
    pub current: Option<String>,
    pub local: Vec<String>,
    /// `origin/main` and so on.
    pub remote: Vec<String>,
    /// Every branch with its upstream and counts (D-317).
    pub refs: Vec<BranchRef>,
    pub tags: Vec<String>,
    /// The current revision (`None`: no commits yet).
    pub head_commit: Option<String>,
    /// An operation stopped part way, and the branch a rebase is on.
    pub operation: Option<Operation>,
    pub rebasing: Option<String>,
}

impl Branches {
    /// The current branch, with its upstream and counts.
    pub fn current_ref(&self) -> Option<&BranchRef> {
        let c = self.current.as_deref()?;
        self.refs.iter().find(|r| !r.remote && r.name == c)
    }

    /// What the title bar shows for the current revision (OpenIDEA's
    /// `headLabel`): the branch, else the first 8 characters of a detached
    /// commit, else "No commits".
    pub fn head_label(&self) -> String {
        match (&self.current, &self.head_commit) {
            (Some(b), _) => b.clone(),
            (None, Some(c)) => c.chars().take(8).collect(),
            (None, None) => "No commits".into(),
        }
    }
}

/// The local name a remote branch checks out as (`origin/feat/x` →
/// `feat/x`).
pub fn local_name(remote_branch: &str) -> &str {
    remote_branch
        .split_once('/')
        .map_or(remote_branch, |(_, b)| b)
}

/// What to check out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    Local(&'a str),
    /// `origin/x`: its local branch, made if there is none, or moved to it
    /// when it has nothing of its own.
    Remote(&'a str),
    /// A tag or revision, on no branch.
    Detached(&'a str),
}

/// What becomes of local changes a checkout would overwrite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalChanges {
    /// Nothing is done: [`Checkout::WouldOverwrite`].
    #[default]
    Refuse,
    /// Set aside, then put back (Smart Checkout).
    Carry,
    Discard,
}

/// How a checkout went, for the workbench to say or ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checkout {
    Done,
    /// Local changes would be overwritten: these files (Smart Checkout
    /// carries them over; Force discards them).
    WouldOverwrite(Vec<String>),
    /// A local branch of the remote one's name has commits the remote
    /// hasn't: rebase it, or drop them.
    LocalAhead {
        local: String,
    },
    /// A local branch of the same name tracks something else: make a new
    /// branch instead.
    TracksOther {
        local: String,
    },
}

impl Checkout {
    /// For a caller that doesn't ask: anything but done is an error.
    pub fn done(self) -> Result<(), String> {
        match self {
            Checkout::Done => Ok(()),
            Checkout::WouldOverwrite(files) => Err(format!(
                "Your local changes would be overwritten by checkout: {}",
                files.join(", ")
            )),
            Checkout::LocalAhead { local } => Err(format!(
                "Local branch '{local}' has commits that do not exist in the remote one"
            )),
            Checkout::TracksOther { local } => Err(format!(
                "Local branch '{local}' tracks another remote branch"
            )),
        }
    }
}

/// A branch to make.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewBranch {
    pub name: String,
    /// A branch, tag or revision; `None`: the current revision.
    pub from: Option<String>,
    pub checkout: bool,
    /// Replace a branch of that name.
    pub overwrite: bool,
}

/// A deleted branch (S15: the notification's Restore, View Commits and
/// Delete Tracked Branch): its last commit, whether commits only it had
/// were discarded, and the remote branch it tracked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedBranch {
    pub name: String,
    pub tip: String,
    pub unmerged: bool,
    pub upstream: Option<String>,
}

/// Branches to switch between ([`Repository::branches`]).
///
/// [`Repository::branches`]: crate::Repository::branches
pub trait BranchOps {
    fn list(&self) -> Result<Branches, String>;

    fn checkout(&self, target: Target, changes: LocalChanges) -> Result<Checkout, String>;

    /// Check out a remote branch's local one at the remote's commit: the
    /// commits only the local one has are dropped.
    fn checkout_dropping_local(&self, remote_branch: &str) -> Result<Checkout, String>;

    /// What the system said.
    fn create(&self, branch: &NewBranch) -> Result<String, String>;

    /// Whether a branch can be renamed.
    fn renames(&self) -> bool {
        true
    }

    /// Rename a local branch; with `unset_upstream`, it tracks nothing
    /// afterwards.
    fn rename(&self, from: &str, to: &str, unset_upstream: bool) -> Result<(), String>;

    /// Delete a local branch, merged or not.
    fn delete(&self, name: &str) -> Result<DeletedBranch, String>;

    /// Make a deleted branch again as it was.
    fn restore(&self, branch: &DeletedBranch) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_titles() {
        assert_eq!(local_name("origin/feat/x"), "feat/x");
        assert_eq!(Operation::Rebase.title(Some("main")), "Rebasing main");
        assert_eq!(
            Operation::Am.title(Some("main")),
            "Applying patches to main"
        );
        assert_eq!(Operation::Merge.title(None), "Merging");
        assert_eq!(Checkout::Done.done(), Ok(()));
        let files = vec!["a".to_string(), "b".to_string()];
        let said = Checkout::WouldOverwrite(files).done().unwrap_err();
        assert!(said.ends_with(": a, b"), "{said}");
    }
}
