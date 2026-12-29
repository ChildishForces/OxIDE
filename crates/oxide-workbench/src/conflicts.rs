//! Whose conflicts are being settled (S15; ADR 0028): the files on disk's,
//! or, in a system that keeps conflicts in commits, those of any change,
//! where they are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_vcs::Repository;
use oxide_vcs::merge::Merging;

use crate::conflicts_dialog::Conflicted;
use crate::git;

/// A change with conflicts of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    /// Its repository.
    pub root: PathBuf,
    /// Its commit's id, as the log had it.
    pub id: String,
}

/// What Resolve with an agent asks (the Conflicts dialog, S19).
const PROMPT: &str = "These files have merge conflicts. Resolve each conflict \
(the <<<<<<<, ======= and >>>>>>> markers), keeping what both sides meant to do, then \
remove the markers. Don't stage or commit anything.";

/// The same, of a change's.
pub(crate) fn prompt(of: Option<&Kept>) -> String {
    let Some(Kept { id, .. }) = of else {
        return PROMPT.into();
    };
    format!(
        "The change of commit {id} has conflicts in these files. They're in that change, not \
         in the files on disk, so don't edit those: read each one's versions with \
         `vcs_conflicts` (`change` and `file`), and settle it with `vcs_resolve_conflict` \
         (`change`, `files`, and the whole file as `text`), keeping what both sides meant to do."
    )
}

/// `f` with the conflicts of `repo`, or of its commit `kept`.
pub(crate) fn with<T>(
    repo: &dyn Repository,
    kept: Option<&str>,
    f: impl FnOnce(&dyn Merging) -> Result<T, String>,
) -> Result<T, String> {
    let merging = git::merging(repo)?;
    match kept {
        None => f(merging),
        Some(id) => {
            let kept = merging.kept(id);
            f(&*kept.ok_or("This version control system keeps no conflicts in commits")?)
        }
    }
}

/// `f` with the conflicts a listed file is one of.
pub(crate) fn of_file<T>(
    repos: &[Arc<dyn Repository>],
    file: &Conflicted,
    f: impl FnOnce(&dyn Merging) -> Result<T, String>,
) -> Result<T, String> {
    let repo = repos.iter().find(|r| r.root() == file.root);
    with(
        &**repo.ok_or("Its repository is gone")?,
        file.kept.as_deref(),
        f,
    )
}

/// The conflicted files, another root's (S16) shown with its folder, and
/// what's in conflict: one change's, or every root's on disk, under the
/// first one's heading.
pub(crate) fn list(
    repos: &[Arc<dyn Repository>],
    of: Option<&Kept>,
) -> Result<(String, Vec<Conflicted>), String> {
    let primary = repos.first().ok_or("Not in a Git repository")?;
    let kept = of.map(|k| k.id.as_str());
    let mut all = Vec::new();
    let mut heading = None;
    for repo in repos {
        let root = repo.root();
        // A system without merges has no conflicts.
        if repo.merging().is_none() || of.is_some_and(|k| k.root != root) {
            continue;
        }
        let found = with(&**repo, kept, |m| {
            let found = m.conflicted()?;
            if !found.is_empty() {
                heading.get_or_insert_with(|| m.heading());
            }
            Ok(found)
        })?;
        let prefix = (root != primary.root()).then(|| {
            let from = root.strip_prefix(primary.root()).unwrap_or(root);
            format!("{}/", from.display())
        });
        let prefix = prefix.unwrap_or_default();
        all.extend(found.into_iter().map(|f| Conflicted {
            shown: format!(
                "{prefix}{}",
                f.path.strip_prefix(root).unwrap_or(&f.path).display()
            ),
            root: root.to_path_buf(),
            kept: kept.map(str::to_string),
            path: f.path,
            ours: f.ours,
            theirs: f.theirs,
            names: f.names,
        }));
    }
    let heading = heading.or_else(|| primary.merging().map(|m| m.heading()));
    Ok((heading.unwrap_or_default(), all))
}

/// The external merge tool (S21) for a change's file, which isn't on disk:
/// what it writes settles the conflict. Whether it wrote anything.
pub(crate) fn merge_outside(
    repo: &dyn Repository,
    kept: &Kept,
    tool: &(String, String),
    path: &Path,
    sides: &oxide_vcs::merge::Sides,
) -> Result<bool, String> {
    let Some(text) = crate::external_diff::run_merge_apart(tool, path, sides)? else {
        return Ok(false);
    };
    with(repo, Some(&kept.id), |m| m.settle_with(path, &text))?;
    Ok(true)
}
