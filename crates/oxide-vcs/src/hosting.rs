//! What a hosting service's features (GitHub's, GitLab's) ask of a
//! repository whose commits are Git's, whichever system keeps them
//! ([`Repository::hosting`]). Its servers are [`Remote`]'s.
//!
//! [`Repository::hosting`]: crate::Repository::hosting
//! [`Remote`]: crate::Remote

use std::path::PathBuf;

use crate::Commit;

/// A pull request, as its server has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    /// The branch it's of, and the one it's for.
    pub branch: String,
    pub base: String,
    /// The branch is in another repository, a fork.
    pub fork: bool,
    /// Its commit, and the base's; empty if the server didn't say.
    pub head_commit: String,
    pub base_commit: String,
}

pub trait Hosting {
    /// The remote the current branch goes to, if it's known.
    fn remote_in_use(&self) -> Option<String>;

    /// The newest of the current revision's commits that's on a remote, so
    /// there's a page for it; the current one if none is. `None`: no
    /// commits yet.
    fn newest_pushed(&self) -> Option<String>;

    /// `remote`'s branches as last fetched, without its name.
    fn branches_at(&self, remote: &str) -> Vec<String>;

    /// The commits `branch` has that `remote`'s `base` hasn't, newest
    /// first: a pull request's.
    fn proposed(&self, remote: &str, base: &str, branch: &str) -> Result<Vec<Commit>, String>;

    /// Push `branch` to `remote`, unless it's there and up to date.
    fn ensure_pushed(&self, remote: &str, branch: &str) -> Result<(), String>;

    /// The texts of a file (relative) where the pull request left its
    /// base, and at its head, fetched; empty where it isn't there.
    fn compared(
        &self,
        remote: &str,
        pr: &PullRequest,
        file: &str,
    ) -> Result<(String, String), String>;

    /// Fetch a pull request's branch and check it out (a fork's as
    /// `pr/N-branch`), or, `beside`, in a folder of its own beside the
    /// repository's. The branch's name here, and that folder.
    fn check_out(
        &self,
        remote: &str,
        pr: &PullRequest,
        beside: bool,
    ) -> Result<(String, Option<PathBuf>), String>;

    /// `branch` was deleted at `remote`: forget it, and the one here
    /// unless it's `current`.
    fn deleted_there(&self, remote: &str, branch: &str, current: bool);

    /// Bring a fork up to date: `branch` of the original, at `url`,
    /// fetched, and the current branch put on top of it. The original is
    /// the remote `upstream`.
    fn sync_fork(&self, url: &str, branch: &str) -> Result<String, String>;

    /// With nothing committed yet, the files a first commit could have
    /// (relative).
    fn uncommitted(&self) -> Option<Vec<String>>;

    /// Commit these files (relative), the first commit.
    fn first_commit(&self, files: &[String], message: &str) -> Result<(), String>;

    /// Add the remote `name` at `url`, and push the current branch to it.
    fn share(&self, name: &str, url: &str) -> Result<(), String>;
}

/// A title and description for a pull request of `commits` (newest first):
/// the first one's summary, then the others', or a single one's own body.
/// `branch`, with none.
pub fn describe_pull_request(commits: &[Commit], branch: &str) -> (String, String) {
    let mut oldest_first = commits.iter().rev();
    let Some(first) = oldest_first.next() else {
        return (branch.to_string(), String::new());
    };
    let rest: Vec<String> = oldest_first.map(|c| format!("- {}", c.summary)).collect();
    let body = match rest.is_empty() {
        true => first.message.split_once('\n').map_or("", |(_, b)| b).into(),
        false => rest.join("\n"),
    };
    (first.summary.clone(), body.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_requests_are_described() {
        let commit = |message: &str| Commit {
            summary: message.lines().next().unwrap_or("").into(),
            message: message.into(),
            ..Default::default()
        };
        let one = commit("One\n\nWhy.\n");
        let described = |of: &[Commit]| describe_pull_request(of, "topic");
        assert_eq!(described(&[]), ("topic".into(), String::new()));
        assert_eq!(
            described(std::slice::from_ref(&one)),
            ("One".into(), "Why.".into())
        );
        let three = [commit("Three"), commit("Two"), one];
        assert_eq!(described(&three), ("One".into(), "- Two\n- Three".into()));
    }
}
