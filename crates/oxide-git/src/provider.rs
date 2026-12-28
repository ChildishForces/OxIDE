//! Git as a version control system the workbench's shared windows use
//! (`oxide-vcs`, ADR 0027).

use std::path::{Path, PathBuf};

use oxide_vcs::{
    Changed, CommitOptions, Committed, Content, FileStatus, Index, PartialCommits, Repository,
    Revision, StageEntry, Status,
};

use crate::{Repo, cli, err, stage};

impl Repository for Repo {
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

    fn partial(&self) -> Option<&dyn PartialCommits> {
        Some(self)
    }

    fn index(&self) -> Option<&dyn Index> {
        Some(self)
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
}
