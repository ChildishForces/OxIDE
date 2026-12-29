//! Git as a version control system the workbench's shared windows use
//! (`oxide-vcs`, ADR 0027).

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_vcs::{
    Annotations, Blame, BlameOptions, BranchOps, Branches, Changed, Checkout, Commit,
    CommitOptions, Committed, Content, DeletedBranch, FileStatus, Index, LineCommits, LineHistory,
    LocalChanges, LogQuery, NewBranch, Operation, PartialCommits, PushError, PushInfo, PushRequest,
    Ref, Remote, Repository, Revision, StageEntry, Status, System, Tags, Target, UpdateMethod,
    UpdateOptions, Updated,
};

use oxide_vcs::merge::{Conflict, Conflicted, Merging, Resolution};

use crate::{
    Repo, blame, branch_ops, cli, err, files, history, ignore, merge, patch, push, refs, remotes,
    roots, stage,
};

/// Said for a file outside the repository.
const OUTSIDE: &str = "not in the repository";

/// A revision as git names it.
fn name(at: &Revision) -> &str {
    match at {
        Revision::Current => "HEAD",
        Revision::Id(id) => id,
    }
}

/// Git, as one of the workbench's version control systems.
pub struct Git;

/// [`Git`]'s name.
pub const NAME: &str = "Git";

impl System for Git {
    fn name(&self) -> &'static str {
        NAME
    }

    fn about(&self) -> &'static str {
        "Branches, a staging area and stashes."
    }

    fn folder(&self) -> &'static str {
        ".git"
    }

    fn find(&self, path: &Path) -> Option<Arc<dyn Repository>> {
        Repo::discover(path).map(|repo| Arc::new(repo) as _)
    }

    fn inside(&self, project: &Path) -> Vec<PathBuf> {
        roots::detect(project)
    }

    fn is_root(&self, dir: &Path) -> bool {
        files::is_root(dir)
    }

    fn is_state(&self, root: &Path, path: &Path) -> bool {
        files::is_state(root, path)
    }
}

impl Repository for Repo {
    fn system(&self) -> &'static str {
        NAME
    }

    fn root(&self) -> &Path {
        &self.root
    }

    /// Git compares with the disk itself: `changed` isn't needed.
    fn status(&self, _changed: &Changed) -> Result<Status, String> {
        // `HEAD` first: if it moves meanwhile, the next status says so.
        let current = self.head_id();
        Ok(Status {
            current,
            files: Repo::status(self)?,
        })
    }

    fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, String> {
        let Some(rel) = self.rela(path) else {
            return Ok(Content::Missing);
        };
        let repo = self.local();
        let commit = match at {
            Revision::Current => match repo.head_commit() {
                Ok(commit) => commit,
                // No commits yet: nothing is in `HEAD`.
                Err(_) if repo.head_id().is_err() => return Ok(Content::Missing),
                Err(e) => return Err(err(e)),
            },
            Revision::Id(id) => {
                let object = match gix::ObjectId::from_hex(id.as_bytes()) {
                    Ok(id) => repo.find_object(id).map_err(err)?,
                    // A name: a branch, a tag, `stash@{0}^1`.
                    Err(_) => {
                        let id = repo.rev_parse_single(id.as_str()).map_err(err)?;
                        id.object().map_err(err)?
                    }
                };
                object.peel_to_commit().map_err(err)?
            }
        };
        let tree = commit.tree().map_err(err)?;
        let Some(entry) = tree.lookup_entry_by_path(&rel).map_err(err)? else {
            return Ok(Content::Missing);
        };
        if limit < oxide_vcs::NO_LIMIT {
            let size = repo.find_header(entry.object_id()).map_err(err)?.size();
            if size > limit {
                return Ok(Content::TooLarge(size));
            }
        }
        let object = entry.object().map_err(err)?;
        Ok(match oxide_text::decode(&object.data) {
            Ok((text, _)) => Content::Text(text),
            Err(_) => Content::Binary,
        })
    }

    fn commit(
        &self,
        files: &[PathBuf],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        let said = cli::commit_with(&self.root, files, message, options)?;
        Ok(self.committed(said))
    }

    fn revert(&self, files: &[FileStatus]) -> Result<(), String> {
        cli::rollback(&self.root, files)
    }

    fn log(&self, limit: usize) -> Result<Vec<Commit>, String> {
        Repo::log(self, limit, true)
    }

    fn search(&self, query: &LogQuery, limit: usize) -> Result<Vec<Commit>, String> {
        cli::log_query(&self.root, query, limit)
    }

    fn refs(&self) -> Result<Vec<Ref>, String> {
        Repo::refs(self)
    }

    fn commit_files(&self, id: &str) -> Result<Vec<FileStatus>, String> {
        cli::commit_files(&self.root, id)
    }

    fn files_between(&self, old: &str, new: &str) -> Result<Vec<FileStatus>, String> {
        cli::files_between(&self.root, old, new)
    }

    fn file_history(&self, path: &Path) -> Result<Vec<(Commit, PathBuf)>, String> {
        let rel = self.rela(path).ok_or(OUTSIDE)?;
        // The repository's own folder.
        let rel = if rel.is_empty() { "." } else { &rel };
        let commits = history::file_history(&self.root, rel, !path.is_dir())?;
        let there = |(commit, rel): (Commit, String)| match rel.as_str() {
            "." => (commit, self.root.clone()),
            rel => (commit, self.root.join(rel)),
        };
        Ok(commits.into_iter().map(there).collect())
    }

    fn log_of(
        &self,
        to: &Revision,
        without: Option<&Revision>,
        limit: usize,
    ) -> Result<Vec<Commit>, String> {
        let range = match without {
            Some(without) => format!("{}..{}", name(without), name(to)),
            None => name(to).to_string(),
        };
        cli::log_range(&self.root, &range, limit)
    }

    fn resolve(&self, name: &str) -> Result<String, String> {
        let commit = format!("{name}^{{commit}}");
        let id = cli::git(&self.root, &["rev-parse", &commit])?;
        Ok(id.trim().to_string())
    }

    fn changed_since(
        &self,
        at: &Revision,
        scope: Option<&Path>,
    ) -> Result<Vec<FileStatus>, String> {
        let scope = match scope {
            Some(path) => Some(self.rela(path).ok_or(OUTSIDE)?),
            None => None,
        };
        // The repository's own folder is all of it.
        let scope = scope.as_deref().filter(|rel| !rel.is_empty());
        cli::changed_since(&self.root, name(at), scope)
    }

    fn commit_text(&self, id: &str) -> Result<String, String> {
        let args = ["show", "--stat", "--patch", "--format=fuller", id];
        cli::git(&self.root, &args)
    }

    fn changed_lately(&self, seconds: i64) -> Result<Vec<PathBuf>, String> {
        cli::changed_lately(&self.root, seconds)
    }

    fn commit_times(&self, limit: usize) -> Result<Vec<(String, i64)>, String> {
        cli::commit_times(&self.root, limit)
    }

    fn ignored(&self) -> Result<Vec<PathBuf>, String> {
        ignore::ignored(&self.root)
    }

    fn user_email(&self) -> Option<String> {
        let email = cli::git(&self.root, &["config", "user.email"]).ok()?;
        Some(email.trim().to_string()).filter(|e| !e.is_empty())
    }

    fn branches(&self) -> Option<&dyn BranchOps> {
        Some(self)
    }

    fn merging(&self) -> Option<&dyn Merging> {
        Some(self)
    }

    fn remote(&self) -> Option<&dyn Remote> {
        Some(self)
    }

    fn patches(&self) -> Option<&dyn oxide_vcs::Patches> {
        Some(self)
    }

    fn remotes(&self) -> Option<&dyn oxide_vcs::Remotes> {
        Some(self)
    }

    fn hosting(&self) -> Option<&dyn oxide_vcs::Hosting> {
        Some(self)
    }

    fn line_history(&self) -> Option<&dyn LineHistory> {
        Some(self)
    }

    fn annotations(&self) -> Option<&dyn Annotations> {
        Some(self)
    }

    fn partial(&self) -> Option<&dyn PartialCommits> {
        Some(self)
    }

    fn index(&self) -> Option<&dyn Index> {
        Some(self)
    }

    fn tags(&self) -> Option<&dyn Tags> {
        Some(self)
    }
}

impl Tags for Repo {
    fn create(&self, name: &str, at: &str) -> Result<(), String> {
        branch_ops::new_tag(self.root(), name, at).map(|_| ())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        branch_ops::delete_tag(self.root(), name).map(|_| ())
    }
}

impl Repo {
    /// The commit just made, `said` git's answer. By its own id: `HEAD`
    /// may move on before its parent is read. It's made whether or not the
    /// parent can be, so that's no error.
    fn committed(&self, said: String) -> Committed {
        let repo = self.local();
        let head = repo.head_commit().ok();
        let before = head.and_then(|h| h.parent_ids().next().map(|id| id.to_string()));
        Committed { said, before }
    }
}

impl BranchOps for Repo {
    fn list(&self) -> Result<Branches, String> {
        Repo::branches(self)
    }

    fn checkout(&self, target: Target, changes: LocalChanges) -> Result<Checkout, String> {
        let (name, remote, detach) = match target {
            Target::Local(name) => (name, false, false),
            Target::Remote(name) => (name, true, false),
            Target::Detached(name) => (name, false, true),
        };
        let force = match changes {
            LocalChanges::Carry => {
                return branch_ops::smart_checkout(&self.root, name, remote, detach);
            }
            LocalChanges::Refuse => false,
            LocalChanges::Discard => true,
        };
        branch_ops::checkout(&self.root, name, remote, detach, force)
    }

    fn checkout_dropping_local(&self, remote_branch: &str) -> Result<Checkout, String> {
        branch_ops::checkout_dropping_local(&self.root, remote_branch)
    }

    fn create(&self, branch: &NewBranch) -> Result<String, String> {
        let from = branch.from.as_deref().unwrap_or_default();
        branch_ops::new_branch(
            &self.root,
            &branch.name,
            from,
            branch.checkout,
            branch.overwrite,
        )
    }

    fn rename(&self, from: &str, to: &str, unset_upstream: bool) -> Result<(), String> {
        branch_ops::rename(&self.root, from, to, unset_upstream).map(drop)
    }

    fn delete(&self, name: &str) -> Result<DeletedBranch, String> {
        branch_ops::delete_branch(&self.root, name)
    }

    fn restore(&self, branch: &DeletedBranch) -> Result<(), String> {
        branch_ops::restore_branch(&self.root, branch).map(drop)
    }
}

impl Merging for Repo {
    /// In this process, with gitoxide.
    fn stopped(&self) -> Option<Operation> {
        let repo = self.local();
        refs::operation(repo.state(), repo.git_dir()).0
    }

    fn heading(&self) -> String {
        merge::heading(&self.root)
    }

    fn says_conflicts(&self, said: &str) -> bool {
        merge::stopped_on_conflicts(said)
    }

    fn conflicted(&self) -> Result<Vec<Conflicted>, String> {
        merge::conflicted(&self.root)
    }

    fn conflict(&self, path: &Path) -> Result<Conflict, String> {
        merge::conflict(&self.root, path)
    }

    fn settle(&self, path: &Path, how: Resolution) -> Result<(), String> {
        merge::resolve(&self.root, path, how)
    }

    fn mark_resolved(&self, path: &Path) -> Result<(), String> {
        merge::mark_resolved(&self.root, path)
    }

    fn resume(&self, operation: Operation) -> Result<String, String> {
        branch_ops::continue_op(&self.root, operation)
    }

    fn abort(&self, operation: Operation) -> Result<String, String> {
        branch_ops::abort_op(&self.root, operation)
    }
}

impl oxide_vcs::Patches for Repo {
    fn of_commits(&self, ids: &[String]) -> Result<String, String> {
        patch::commits_patch(&self.root, ids)
    }

    fn of_changes(&self, files: &[PathBuf]) -> Result<String, String> {
        let rel = |f: &PathBuf| {
            let rel = f.strip_prefix(&self.root).ok()?;
            Some(rel.to_string_lossy().into_owned())
        };
        let rels = files.iter().map(|f| {
            let outside = || format!("{} isn't in the repository", f.display());
            rel(f).ok_or_else(outside)
        });
        patch::local_patch(&self.root, &rels.collect::<Result<Vec<_>, _>>()?)
    }

    fn apply(&self, patch: &str) -> Result<String, String> {
        patch::apply(&self.root, patch)
    }
}

impl oxide_vcs::Remotes for Repo {
    fn list(&self) -> Result<Vec<oxide_vcs::RemoteAddress>, String> {
        remotes::list(&self.root)
    }

    fn add(&self, name: &str, url: &str) -> Result<(), String> {
        remotes::add(&self.root, name, url).map(drop)
    }

    fn edit(&self, old: &oxide_vcs::RemoteAddress, name: &str, url: &str) -> Result<(), String> {
        remotes::edit(&self.root, old, name, url).map(drop)
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        remotes::remove(&self.root, name).map(drop)
    }
}

impl Remote for Repo {
    fn only_method(&self) -> Option<UpdateMethod> {
        None
    }

    fn forces(&self) -> bool {
        true
    }

    fn addresses(&self) -> Result<Vec<(String, String)>, String> {
        let remotes = remotes::list(&self.root)?;
        let each = remotes.into_iter().flat_map(|r| {
            let push = r.push_url.map(|url| (r.name.clone(), url));
            std::iter::once((r.name, r.url)).chain(push)
        });
        Ok(each.collect())
    }

    fn fetch(&self) -> Result<String, String> {
        cli::fetch(&self.root)
    }

    fn incoming_conflicts(&self) -> Vec<PathBuf> {
        branch_ops::incoming_conflicts(&self.root)
    }

    fn update(&self, options: &UpdateOptions) -> Result<Updated, String> {
        branch_ops::update_project(&self.root, options.method, options.shelf.as_deref())
    }

    fn pull(&self) -> Result<String, String> {
        cli::pull(&self.root)
    }

    fn update_branch(&self, name: &str) -> Result<String, String> {
        branch_ops::update_branch(&self.root, name)
    }

    fn outgoing(
        &self,
        branch: Option<&str>,
        remote: Option<&str>,
        target: Option<&str>,
    ) -> Result<PushInfo, String> {
        push::info(&self.root, branch, remote, target)
    }

    fn push(&self, request: &PushRequest) -> Result<String, PushError> {
        push::push(&self.root, request)
    }

    fn push_current(&self) -> Result<String, String> {
        cli::push(&self.root)
    }

    fn update_and_push(
        &self,
        request: &PushRequest,
        method: UpdateMethod,
    ) -> Result<String, PushError> {
        push::update_and_push(&self.root, request, method)
    }

    fn delete_branch(&self, remote_branch: &str) -> Result<String, String> {
        branch_ops::delete_remote(&self.root, remote_branch)
    }
}

impl LineHistory for Repo {
    fn commits(&self, path: &Path, lines: Range<usize>) -> Result<Vec<Commit>, String> {
        let rel = self.rela(path).ok_or(OUTSIDE)?;
        history::line_history(&self.root, &rel, lines)
    }
}

impl Annotations for Repo {
    /// Left out of the Git console: every open file is blamed.
    fn latest(&self, path: &Path) -> Result<LineCommits, String> {
        let options = BlameOptions::default();
        Ok(self
            .blamed(path, &Revision::Current, &options, false)?
            .into())
    }

    fn annotate(
        &self,
        path: &Path,
        at: &Revision,
        options: &BlameOptions,
    ) -> Result<Blame, String> {
        self.blamed(path, at, options, true)
    }
}

impl Repo {
    fn blamed(
        &self,
        path: &Path,
        at: &Revision,
        options: &BlameOptions,
        asked: bool,
    ) -> Result<Blame, String> {
        let rel = self.rela(path).ok_or(OUTSIDE)?;
        let mut blame = blame::blame(&self.root, Some(name(at)), &rel, options, asked)?;
        // Blame gives a message's first line only.
        for commit in &mut blame.commits {
            if let Ok(full) = self.commit(&commit.id) {
                commit.message = full.message;
            }
        }
        Ok(blame)
    }
}

impl PartialCommits for Repo {
    fn commit_parts(
        &self,
        whole: &[PathBuf],
        parts: &[(PathBuf, Vec<u8>)],
        message: &str,
        options: &CommitOptions,
    ) -> Result<Committed, String> {
        let said = cli::commit_parts(&self.root, whole, parts, message, options)?;
        Ok(self.committed(said))
    }
}

impl Index for Repo {
    fn status(&self) -> Result<Vec<StageEntry>, String> {
        stage::status(&self.root)
    }

    fn text(&self, path: &Path) -> Option<String> {
        stage::index_text(&self.root, path)
    }

    fn set(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        stage::set_index(&self.root, path, bytes).map(drop)
    }

    fn stage(&self, paths: &[PathBuf]) -> Result<(), String> {
        stage::stage(&self.root, paths).map(drop)
    }

    fn stage_all(&self, tracked_only: bool) -> Result<(), String> {
        stage::stage_all(&self.root, tracked_only).map(drop)
    }

    fn unstage(&self, paths: &[PathBuf]) -> Result<(), String> {
        stage::unstage(&self.root, paths).map(drop)
    }

    fn commit(
        &self,
        message: &str,
        options: &CommitOptions,
        all: bool,
    ) -> Result<Committed, String> {
        let said = stage::commit_staged(&self.root, message, options, all)?;
        Ok(self.committed(said))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::repo;
    use oxide_vcs::{NO_LIMIT, StatusKind};

    fn text(repo: &dyn Repository, path: &Path, at: Revision) -> Option<String> {
        repo.content(path, &at, NO_LIMIT).unwrap().into_text()
    }

    /// Committing and reverting through the interface (ADR 0027): the
    /// files asked for alone, on the revision said, whatever is staged.
    #[test]
    fn commits_and_reverts() {
        let (dir, git) = repo();
        let repo: &dyn Repository = &git;
        let (a, b, new) = (
            dir.join("a.txt"),
            dir.join("src/b.txt"),
            dir.join("new.txt"),
        );
        let current = || repo.status(&Changed::Everything).unwrap().current;
        let first = current();
        std::fs::write(&a, "A\n").unwrap();
        std::fs::write(&b, "B\n").unwrap();
        let index = repo.index().unwrap();
        index.stage(std::slice::from_ref(&b)).unwrap();
        let plain = CommitOptions::default();
        let made = repo.commit(std::slice::from_ref(&a), "Second", &plain);
        assert_eq!(made.unwrap().before, first);
        assert_eq!(text(repo, &a, Revision::Current).as_deref(), Some("A\n"));
        assert_eq!(text(repo, &b, Revision::Current).as_deref(), Some("bee\n"));
        assert!(repo.commit(&[], "Nothing", &plain).is_err());

        // Amended: the changes are still against the first.
        let amend = CommitOptions {
            amend: true,
            ..Default::default()
        };
        assert_eq!(repo.commit(&[], "Reworded", &amend).unwrap().before, first);

        // Back as they were; an added file stays on disk.
        std::fs::write(&new, "new\n").unwrap();
        index.stage(std::slice::from_ref(&new)).unwrap();
        repo.revert(&[
            FileStatus {
                path: b.clone(),
                kind: StatusKind::Modified,
            },
            FileStatus {
                path: new.clone(),
                kind: StatusKind::Added,
            },
        ])
        .unwrap();
        let files = repo.status(&Changed::Everything).unwrap().files;
        assert_eq!(
            files,
            [FileStatus {
                path: new,
                kind: StatusKind::Untracked
            }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Part of a file, and the staging area: the disk's text isn't what's
    /// committed, and stays.
    #[test]
    fn commits_parts_and_whats_staged() {
        let (dir, git) = repo();
        let repo: &dyn Repository = &git;
        let a = dir.join("a.txt");
        let plain = CommitOptions::default();
        std::fs::write(&a, "ONE\ntwo\nTHREE\n").unwrap();
        let part = [(a.clone(), b"ONE\ntwo\nthree\n".to_vec())];
        let partial = repo.partial().unwrap();
        partial.commit_parts(&[], &part, "Part", &plain).unwrap();
        let now = |at| text(repo, &a, at);
        assert_eq!(now(Revision::Current).as_deref(), Some("ONE\ntwo\nthree\n"));

        let index = repo.index().unwrap();
        index.set(&a, b"ONE\nTWO\nthree\n").unwrap();
        assert_eq!(index.text(&a).as_deref(), Some("ONE\nTWO\nthree\n"));
        let state = index.status().unwrap().remove(0);
        assert!(state.staged.is_some() && state.unstaged.is_some());
        let before = repo.status(&Changed::Everything).unwrap().current;
        let made = index.commit("Staged", &plain, false).unwrap();
        assert_eq!(made.before, before);
        assert_eq!(now(Revision::Current).as_deref(), Some("ONE\nTWO\nthree\n"));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "ONE\ntwo\nTHREE\n");

        index.stage_all(true).unwrap();
        assert!(index.status().unwrap()[0].unstaged.is_none());
        index.unstage(std::slice::from_ref(&a)).unwrap();
        assert!(index.status().unwrap()[0].staged.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file at what isn't a full id: a branch, a tag, the start of an
    /// id, and a stash and the commit it was made on.
    #[test]
    fn revisions_by_name() {
        let (dir, git) = repo();
        let g = |args: &[&str]| cli::git(&dir, args).unwrap();
        let a = dir.join("a.txt");
        let first = g(&["rev-parse", "HEAD"]).trim().to_string();
        g(&["branch", "topic/old"]);
        g(&["tag", "-a", "v1", "-m", "One"]);
        std::fs::write(&a, "committed\n").unwrap();
        g(&["commit", "-qam", "Second"]);
        std::fs::write(&a, "stashed\n").unwrap();
        g(&["stash", "-q"]);
        let read = |rev: &str| text(&git, &a, Revision::Id(rev.into()));
        for old in ["topic/old", "v1", &first[..8], &first, "HEAD~1"] {
            assert_eq!(read(old).as_deref(), Some("one\ntwo\nthree\n"), "{old}");
        }
        assert_eq!(read("stash@{0}^1").as_deref(), Some("committed\n"));
        assert_eq!(read("stash@{0}").as_deref(), Some("stashed\n"));
        let none = git.content(&a, &Revision::Id("no-such-branch".into()), NO_LIMIT);
        assert!(none.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file named through a link to its folder, there or deleted.
    #[cfg(unix)]
    #[test]
    fn paths_through_links() {
        let (dir, git) = repo();
        let link = dir.with_extension("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let read = |name: &str| text(&git, &link.join(name), Revision::Current);
        assert_eq!(read("a.txt").as_deref(), Some("one\ntwo\nthree\n"));
        std::fs::remove_file(dir.join("src/b.txt")).unwrap();
        assert_eq!(read("src/b.txt").as_deref(), Some("bee\n"));
        assert_eq!(read("none.txt"), None);
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The log, a commit's files, a file's and some lines' history, and
    /// blame, through the interface: files are named absolutely, under the
    /// names they had.
    #[test]
    fn history_and_blame() {
        let (dir, git) = repo();
        let repo: &dyn Repository = &git;
        let g = |args: &[&str]| cli::git(&dir, args).unwrap();
        let (a, c) = (dir.join("a.txt"), dir.join("src/c.txt"));
        g(&["mv", "a.txt", "src/c.txt"]);
        g(&["commit", "-qm", "Rename"]);
        std::fs::write(&c, "one\nTWO\nthree\n").unwrap();
        g(&["commit", "-qam", "Change\n\nWhy"]);
        std::fs::write(&c, "zero\none\nTWO\nthree\n").unwrap();

        let log = repo.log(10).unwrap();
        let summaries =
            |cs: &[Commit]| -> Vec<String> { cs.iter().map(|c| c.summary.clone()).collect() };
        assert_eq!(repo.log(1).unwrap().len(), 1);
        let ids: Vec<&str> = log.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), 3);
        let id = |summary: &str| {
            let commit = log.iter().find(|c| c.summary == summary).unwrap();
            commit.id.clone()
        };
        let (first, rename, change) = (id("First"), id("Rename"), id("Change"));
        assert_eq!(repo.refs().unwrap()[0].commit, change);
        let query = LogQuery {
            text: "rename".into(),
            ..Default::default()
        };
        assert_eq!(summaries(&repo.search(&query, 10).unwrap()), ["Rename"]);

        let file = |path: &Path, kind| FileStatus {
            path: path.to_path_buf(),
            kind,
        };
        let moved = [file(&a, StatusKind::Deleted), file(&c, StatusKind::Added)];
        assert_eq!(repo.commit_files(&rename).unwrap(), moved);
        assert_eq!(repo.files_between(&first, &change).unwrap(), moved);

        let history = repo.file_history(&c).unwrap();
        let paths: Vec<(&str, &Path)> = history
            .iter()
            .map(|(c, p)| (c.summary.as_str(), p.as_path()))
            .collect();
        assert_eq!(paths, [("Change", &*c), ("Rename", &*c), ("First", &*a)]);
        let root = repo.file_history(&dir).unwrap();
        assert!(root.len() == 3 && root.iter().all(|(_, p)| *p == dir));
        assert!(repo.file_history(Path::new("/elsewhere/x")).is_err());
        let lines = repo.line_history().unwrap();
        let second = lines.commits(&c, 1..2).unwrap();
        assert_eq!(summaries(&second), ["Change", "First"]);

        // The rest that the history says.
        let text = repo.commit_text(&change).unwrap();
        assert!(text.contains(&change) && text.contains("+TWO"), "{text}");
        assert!(repo.commit_text("nothing").is_err());
        let lately = repo.changed_lately(3600).unwrap();
        assert_eq!(lately, [a.clone(), dir.join("src/b.txt"), c.clone()]);
        let times = repo.commit_times(10).unwrap();
        let of = |id: &str| times.iter().find(|(i, _)| i == id).unwrap().1;
        assert!(times.len() == 3 && of(&change) >= of(&first));
        assert!(repo.user_email().is_some() && repo.system() == "Git");
        // A commit that isn't here.
        assert!(repo.resolve(&"1".repeat(40)).is_err());

        // Of the current revision, whatever is on disk.
        let blame = repo.annotations().unwrap();
        let latest = blame.latest(&c).unwrap();
        let who: Vec<&str> = latest
            .lines
            .iter()
            .map(|&i| latest.commits[i].summary.as_str())
            .collect();
        // Through the rename, as the full blame says.
        assert_eq!(who, ["First", "Change", "First"]);
        assert_eq!(latest.commit(1).unwrap().message, "Change\n\nWhy");
        let options = BlameOptions::default();
        let full = blame.annotate(&c, &Revision::Current, &options).unwrap();
        let changed = full.lines[1].commit;
        assert_eq!(full.commits[changed].id, change);
        assert_eq!(full.previous[changed], Some((rename, c.clone())));
        let old = blame.annotate(&a, &Revision::Id(first.clone()), &options);
        assert_eq!(old.unwrap().commits[0].id, first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Repositories found: the nearest, those inside, and what's a
    /// repository's own.
    #[test]
    fn finds_repositories() {
        let (dir, _) = repo();
        let inner = dir.join("libs/inner");
        std::fs::create_dir_all(&inner).unwrap();
        cli::init(&inner).unwrap();
        let root = |path: &Path| Git.find(path).map(|r| r.root().to_path_buf());
        assert_eq!(root(&dir.join("src")), Some(dir.clone()));
        assert_eq!(root(&inner), Some(inner.clone()));
        assert_eq!(Git.inside(&dir), std::slice::from_ref(&inner));
        assert!(Git.is_root(&dir) && !Git.is_root(&dir.join("src")));
        assert!(Git.is_state(&dir, &dir.join(".git/HEAD")));
        assert!(!Git.is_state(&dir, &dir.join("a.txt")));
        let found = Git.find(&dir).unwrap();
        assert_eq!(found.system(), Git.name());
        assert_eq!(found.ignored(), Ok(Vec::new()));
        std::fs::write(dir.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(dir.join("x.log"), "x").unwrap();
        assert_eq!(found.ignored(), Ok(vec![dir.join("x.log")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Branches through the interface: made, listed, compared, switched
    /// with changes in the way, renamed, deleted and restored.
    #[test]
    fn branches_through_the_interface() {
        let (dir, git) = repo();
        let repo: &dyn Repository = &git;
        let branches = repo.branches().unwrap();
        let a = dir.join("a.txt");
        let new = NewBranch {
            name: "side".into(),
            checkout: true,
            ..Default::default()
        };
        branches.create(&new).unwrap();
        std::fs::write(&a, "side\n").unwrap();
        cli::git(&dir, &["commit", "-qam", "Side"]).unwrap();
        let list = branches.list().unwrap();
        assert_eq!(list.current.as_deref(), Some("side"));
        assert_eq!(list.local, ["main", "side"]);

        let main = Revision::Id("main".into());
        let only = repo.log_of(&Revision::Current, Some(&main), 10).unwrap();
        assert_eq!((only.len(), only[0].summary.as_str()), (1, "Side"));
        assert_eq!(repo.log_of(&Revision::Current, None, 10).unwrap().len(), 2);
        assert_eq!(repo.resolve("side").unwrap(), only[0].id);
        assert!(repo.resolve("none").is_err());

        // On disk against a revision, all of it and under a folder.
        let changed = |scope| repo.changed_since(&main, scope).unwrap();
        let modified = [FileStatus {
            path: a.clone(),
            kind: StatusKind::Modified,
        }];
        assert_eq!(changed(None), modified);
        assert_eq!(changed(Some(&*dir)), modified);
        assert!(changed(Some(&*dir.join("src"))).is_empty());
        let outside = repo.changed_since(&main, Some(Path::new("/elsewhere/x")));
        assert!(outside.is_err());

        // A change in the way: refused, then discarded.
        std::fs::write(&a, "mine\n").unwrap();
        let to_main = |changes| branches.checkout(Target::Local("main"), changes);
        assert_eq!(
            to_main(LocalChanges::Refuse).unwrap(),
            Checkout::WouldOverwrite(vec!["a.txt".into()])
        );
        assert_eq!(to_main(LocalChanges::Discard).unwrap(), Checkout::Done);
        // One that isn't in the way is carried over.
        let b = dir.join("src/b.txt");
        std::fs::write(&b, "mine\n").unwrap();
        let there = branches.checkout(Target::Detached("side"), LocalChanges::Carry);
        assert_eq!(there.unwrap(), Checkout::Done);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "mine\n");
        assert_eq!(branches.list().unwrap().current, None);
        assert_eq!(to_main(LocalChanges::Refuse).unwrap(), Checkout::Done);

        branches.rename("side", "topic", false).unwrap();
        let deleted = branches.delete("topic").unwrap();
        assert!(deleted.unmerged && deleted.tip == only[0].id);
        assert_eq!(branches.list().unwrap().local, ["main"]);
        branches.restore(&deleted).unwrap();
        assert_eq!(repo.resolve("topic").unwrap(), deleted.tip);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A branch that's ahead of its remote one: said, then its commits
    /// dropped when asked.
    #[test]
    fn a_remote_branch_drops_local_commits() {
        let (dir, git) = repo();
        let up = dir.with_extension("up");
        let _ = std::fs::remove_dir_all(&up);
        let g = |args: &[&str]| cli::git(&dir, args).unwrap();
        g(&["clone", "-q", "--bare", ".", &up.to_string_lossy()]);
        g(&["remote", "add", "origin", &up.to_string_lossy()]);
        g(&["fetch", "-q", "origin"]);
        g(&["branch", "--set-upstream-to=origin/main"]);
        std::fs::write(dir.join("a.txt"), "mine\n").unwrap();
        g(&["commit", "-qam", "Mine"]);
        let branches = Repository::branches(&git).unwrap();
        let there = branches.checkout(Target::Remote("origin/main"), LocalChanges::Refuse);
        let local = "main".to_string();
        assert_eq!(there.unwrap(), Checkout::LocalAhead { local });
        let dropped = branches.checkout_dropping_local("origin/main").unwrap();
        assert_eq!(dropped, Checkout::Done);
        assert_eq!(git.resolve("main"), git.resolve("origin/main"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&up);
    }

    /// A server through the interface: what's new fetched, a branch that
    /// isn't current updated, a push told what it would send, rejected,
    /// then made after an update; a branch deleted there.
    #[test]
    fn a_server_through_the_interface() {
        let (dir, _) = repo();
        let (up, work) = (dir.with_extension("up"), dir.with_extension("work"));
        let folder = |p: &Path| p.to_string_lossy().into_owned();
        let _ = std::fs::remove_dir_all(&up);
        let _ = std::fs::remove_dir_all(&work);
        let g = |d: &Path, args: &[&str]| cli::git(d, args).unwrap();
        g(&dir, &["clone", "-q", "--bare", ".", &folder(&up)]);
        g(&dir, &["remote", "add", "origin", &folder(&up)]);
        g(&dir, &["push", "-q", "-u", "origin", "main"]);
        g(&dir, &["clone", "-q", &folder(&up), &folder(&work)]);
        for (key, value) in [("user.name", "Me"), ("user.email", "m@example.com")] {
            g(&work, &["config", key, value]);
        }
        let git = Repo::discover(&work).unwrap();
        let work = git.root().to_path_buf();
        let repo: &dyn Repository = &git;
        let remote = repo.remote().unwrap();
        let theirs = |text: &str| {
            std::fs::write(dir.join("a.txt"), text).unwrap();
            g(&dir, &["commit", "-qam", text.trim()]);
            g(&dir, &["push", "-q"]);
        };

        // Fetched: the working file stays; both sides' changes named.
        theirs("theirs\n");
        std::fs::write(work.join("a.txt"), "mine\n").unwrap();
        remote.fetch().unwrap();
        assert_eq!(remote.incoming_conflicts(), [work.join("a.txt")]);
        g(&work, &["checkout", "-q", "a.txt"]);
        assert!(remote.incoming_conflicts().is_empty());

        // Updated where it isn't current.
        g(&work, &["switch", "-qc", "side"]);
        remote.update_branch("main").unwrap();
        assert_eq!(repo.resolve("main"), repo.resolve("origin/main"));
        assert!(remote.update_branch("side").is_err());

        // A new branch pushed, and deleted there.
        let info = remote.outgoing(None, None, None).unwrap();
        assert_eq!((info.target.as_str(), info.has_upstream), ("side", false));
        let request = |info: &PushInfo| PushRequest {
            remote: info.remote.clone().unwrap(),
            branch: info.branch.clone().unwrap(),
            target: info.target.clone(),
            set_upstream: !info.has_upstream,
            force: None,
            tags: None,
            no_verify: false,
        };
        remote.push(&request(&info)).unwrap();
        assert!(repo.resolve("origin/side").is_ok());
        remote.delete_branch("origin/side").unwrap();
        assert!(repo.resolve("origin/side").is_err());

        // Rejected, then pushed on top of theirs.
        g(&work, &["switch", "-q", "main"]);
        std::fs::write(work.join("src/b.txt"), "mine\n").unwrap();
        g(&work, &["commit", "-qam", "Mine"]);
        theirs("theirs again\n");
        let info = remote.outgoing(None, None, None).unwrap();
        assert_eq!(info.commits.len(), 1);
        let push = request(&info);
        assert!(matches!(remote.push(&push), Err(PushError::Rejected(_))));
        remote.update_and_push(&push, UpdateMethod::Rebase).unwrap();
        assert_eq!(repo.resolve("main"), repo.resolve("origin/main"));

        // Update says what arrived; pull does the same without saying.
        g(&dir, &["pull", "-q"]);
        theirs("once more\n");
        let updated = remote.update(&UpdateOptions::default()).unwrap();
        assert_eq!(updated.commits.len(), 1);
        assert_eq!(updated.files[0].path, work.join("a.txt"));
        theirs("and again\n");
        remote.pull().unwrap();
        assert_eq!(repo.resolve("main"), repo.resolve("origin/main"));
        std::fs::write(work.join("src/b.txt"), "last\n").unwrap();
        g(&work, &["commit", "-qam", "Last"]);
        remote.push_current().unwrap();
        assert_eq!(repo.resolve("main"), repo.resolve("origin/main"));
        for d in [&dir, &up, &work] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// Merging through the interface: what stopped and the files in
    /// conflict, one settled with a side and one as written, then gone on
    /// with; and given up.
    #[test]
    fn conflicts_through_the_interface() {
        let (dir, git) = repo();
        let repo: &dyn Repository = &git;
        let merging = repo.merging().unwrap();
        let g = |args: &[&str]| cli::git(&dir, args);
        let (a, b) = (dir.join("a.txt"), dir.join("src/b.txt"));
        g(&["switch", "-qc", "side"]).unwrap();
        std::fs::write(&a, "theirs\n").unwrap();
        g(&["rm", "-q", "src/b.txt"]).unwrap();
        g(&["commit", "-qam", "Theirs"]).unwrap();
        g(&["switch", "-q", "main"]).unwrap();
        std::fs::write(&a, "ours\n").unwrap();
        std::fs::write(&b, "ours\n").unwrap();
        g(&["commit", "-qam", "Ours"]).unwrap();
        assert_eq!(merging.stopped(), None);
        assert!(merging.conflicted().unwrap().is_empty());
        assert!(merging.conflict(&a).is_err());

        let said = g(&["merge", "side"]).unwrap_err();
        assert!(merging.says_conflicts(&said), "{said}");
        assert!(!merging.says_conflicts("fatal: not something we can merge"));
        assert_eq!(merging.stopped(), Some(Operation::Merge));
        assert_eq!(merging.heading(), "Merging branch side into branch main");
        let file = |path: &Path, theirs| Conflicted {
            path: path.to_path_buf(),
            ours: StatusKind::Modified,
            theirs,
            names: None,
        };
        assert_eq!(
            merging.conflicted().unwrap(),
            [
                file(&a, StatusKind::Modified),
                file(&b, StatusKind::Deleted)
            ]
        );
        let Ok(Conflict::Text(sides)) = merging.conflict(&a) else {
            panic!("text to merge");
        };
        assert_eq!((&*sides.ours, &*sides.theirs), ("ours\n", "theirs\n"));
        std::fs::write(&a, "both\n").unwrap();
        merging.mark_resolved(&a).unwrap();
        merging.settle(&b, Resolution::Ours).unwrap();
        assert!(merging.conflicted().unwrap().is_empty());
        merging.resume(Operation::Merge).unwrap();
        assert_eq!(merging.stopped(), None);
        assert_eq!(text(repo, &a, Revision::Current).as_deref(), Some("both\n"));

        // A rebase given up leaves the branch as it was.
        g(&["switch", "-q", "side"]).unwrap();
        std::fs::write(&a, "theirs again\n").unwrap();
        g(&["commit", "-qam", "Theirs again"]).unwrap();
        let before = repo.resolve("side").unwrap();
        assert!(g(&["rebase", "main"]).is_err());
        assert_eq!(merging.stopped(), Some(Operation::Rebase));
        merging.abort(Operation::Rebase).unwrap();
        assert_eq!(repo.resolve("HEAD").unwrap(), before);
        assert_eq!(merging.stopped(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The first commit is on nothing.
    #[test]
    fn the_first_commit() {
        let dir = std::env::temp_dir().join(format!("oxide-git-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        cli::git(&dir, &["init", "-q"]).unwrap();
        for (key, value) in [
            ("user.name", "Tester"),
            ("user.email", "t@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            cli::git(&dir, &["config", key, value]).unwrap();
        }
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        let repo = Repo::discover(&dir).unwrap();
        let repo: &dyn Repository = &repo;
        let plain = CommitOptions::default();
        let made = repo.commit(&[dir.join("a.txt")], "First", &plain).unwrap();
        assert_eq!(made.before, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A merge's files (S24): only its resolutions against both parents;
    /// and against each parent, all it changed.
    #[test]
    fn a_merges_files() {
        let dir = std::env::temp_dir().join(format!("oxide-merge-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| cli::git(&dir, a);
        g(&["init", "-q", "-b", "main"]).unwrap();
        g(&["config", "user.name", "t"]).unwrap();
        g(&["config", "user.email", "t@e"]).unwrap();
        std::fs::write(dir.join("f"), "a\nb\nc\n").unwrap();
        std::fs::write(dir.join("g"), "x\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "base"]).unwrap();
        g(&["switch", "-qc", "side"]).unwrap();
        std::fs::write(dir.join("f"), "a\nB\nc\n").unwrap();
        std::fs::write(dir.join("s"), "s\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "side"]).unwrap();
        g(&["switch", "-q", "main"]).unwrap();
        std::fs::write(dir.join("f"), "a\nb2\nc\n").unwrap();
        std::fs::write(dir.join("g"), "y\n").unwrap();
        g(&["commit", "-qam", "main"]).unwrap();
        let _ = g(&["merge", "-q", "side", "-m", "merge"]);
        std::fs::write(dir.join("f"), "a\nR\nc\n").unwrap();
        g(&["add", "-A"]).unwrap();
        g(&["commit", "-qm", "Merge side"]).unwrap();
        let p1 = g(&["rev-parse", "HEAD^1"]).unwrap();
        let p2 = g(&["rev-parse", "HEAD^2"]).unwrap();
        let git = Repo::discover(&dir).unwrap();
        let m = oxide_vcs::merge_files(
            &git,
            &g(&["rev-parse", "HEAD"]).unwrap(),
            &[p1.clone(), p2.clone()],
        )
        .unwrap();
        let names = |v: &[FileStatus]| -> Vec<(char, String)> {
            v.iter()
                .map(|f| {
                    (
                        f.kind.letter(),
                        f.path.file_name().unwrap().to_string_lossy().into_owned(),
                    )
                })
                .collect()
        };
        assert_eq!(names(&m.merged), [('M', "f".to_string())]);
        assert_eq!(m.parents[0].0, p1);
        assert_eq!(
            names(&m.parents[0].1),
            [('M', "f".into()), ('A', "s".into())]
        );
        assert_eq!(
            names(&m.parents[1].1),
            [('M', "f".into()), ('M', "g".into())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Several commits' changes combined (S24): each file once, from
    /// before the oldest that changed it to the newest; added and then
    /// deleted left out.
    #[test]
    fn combines_several_commits_changes() {
        let dir = std::env::temp_dir().join(format!("oxide-combined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| cli::git(&dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "t"]);
        g(&["config", "user.email", "t@e"]);
        let commit = |msg: &str| {
            g(&["add", "-A"]);
            g(&["commit", "-q", "-m", msg]);
            g(&["rev-parse", "HEAD"])
        };
        std::fs::write(dir.join("a"), "1\n").unwrap();
        std::fs::write(dir.join("gone"), "1\n").unwrap();
        let c0 = commit("zero");
        std::fs::write(dir.join("a"), "2\n").unwrap();
        std::fs::write(dir.join("tmp"), "1\n").unwrap();
        let c1 = commit("one");
        std::fs::write(dir.join("a"), "3\n").unwrap();
        std::fs::remove_file(dir.join("tmp")).unwrap();
        std::fs::remove_file(dir.join("gone")).unwrap();
        std::fs::write(dir.join("new"), "1\n").unwrap();
        let c2 = commit("two");
        let git = Repo::discover(&dir).unwrap();
        let files = oxide_vcs::combined_files(
            &git,
            &[
                (c2.clone(), Some(c1.clone())),
                (c1.clone(), Some(c0.clone())),
            ],
        )
        .unwrap();
        let got: Vec<(char, String, &str, Option<&str>)> = files
            .iter()
            .map(|f| {
                (
                    f.kind.letter(),
                    f.path.file_name().unwrap().to_string_lossy().into_owned(),
                    if f.commit == c2 { "c2" } else { "c1" },
                    f.parent
                        .as_deref()
                        .map(|p| if p == c0 { "c0" } else { "c1" }),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ('M', "a".into(), "c2", Some("c0")),
                ('D', "gone".into(), "c2", Some("c1")),
                ('A', "new".into(), "c2", Some("c1")),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
