//! Who changed each line of a file: blame, as the Annotate column and the
//! caret line's hint show it.

use std::path::{Path, PathBuf};

use crate::{Commit, Revision};

/// Blame ([`Repository::annotations`](crate::Repository::annotations)).
pub trait Annotations {
    /// Who last changed each line of `path` as it is in the current
    /// revision. Asked for every open file: as quick as the system can.
    fn latest(&self, path: &Path) -> Result<LineCommits, String> {
        let options = BlameOptions::default();
        Ok(self.annotate(path, &Revision::Current, &options)?.into())
    }

    /// Each line's commit and what it was before, for `path` at a
    /// revision (under the name it had there).
    fn annotate(&self, path: &Path, at: &Revision, options: &BlameOptions)
    -> Result<Blame, String>;
}

/// Each line's commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineCommits {
    /// For each line, an index into `commits`.
    pub lines: Vec<usize>,
    pub commits: Vec<Commit>,
}

impl From<Blame> for LineCommits {
    fn from(blame: Blame) -> Self {
        Self {
            lines: blame.lines.iter().map(|l| l.commit).collect(),
            commits: blame.commits,
        }
    }
}

impl LineCommits {
    /// The commit that last changed `line` (0-based).
    pub fn commit(&self, line: usize) -> Option<&Commit> {
        self.commits.get(*self.lines.get(line)?)
    }
}

/// A line's blame: its commit (an index into the commits) and its line
/// (0-based) in that commit's version of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub commit: usize,
    pub orig_line: usize,
}

/// A file blamed: each line's, the commits, and each commit's previous
/// commit and the file there (`None`: it added the line first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blame {
    pub lines: Vec<BlameLine>,
    pub commits: Vec<Commit>,
    /// A commit's id, and the file's path (absolute), as it was called.
    pub previous: Vec<Option<(String, PathBuf)>>,
    /// Each commit's commit time (S24; the commits' `time` is the
    /// author's).
    pub committed: Vec<i64>,
}

/// How lines are attributed (S24, IntelliJ's Annotate ▸ Options).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameOptions {
    /// Commits to look past, by id: their lines go to the commits before
    /// them. A system that can't fails, rather than show them.
    pub hidden: Vec<String>,
    /// Whitespace changes don't count. This and `movements` say how hard
    /// to look: a system that can't look so hard needn't fail.
    pub ignore_whitespace: bool,
    pub movements: Movements,
}

/// Lines moved or copied go to where they came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Movements {
    #[default]
    None,
    WithinFile,
    /// From other files changed in the same commit too.
    AcrossFiles,
}
