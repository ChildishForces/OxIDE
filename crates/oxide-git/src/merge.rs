//! Three-way merges (D-308), for resolving a file git left conflicted: its
//! versions from the index (the common base, yours and theirs), and the
//! changes each side made to the base, paired up as IntelliJ's merge
//! dialog shows them.

use std::ops::Range;
use std::path::Path;

use crate::cli::{git, git_raw};
use crate::diff::line_changes;

/// A conflicted file's three versions: the common ancestor (empty when
/// both sides added the file), yours (`:2:`, the branch you're on) and
/// theirs (`:3:`, what's being merged in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sides {
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

/// Read `path`'s versions from the index of the repository at `root`.
pub fn sides(root: &Path, path: &Path) -> Result<Sides, String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let rel = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let stage = |n: u8| git_raw(root, &["show", &format!(":{n}:{rel}")]);
    Ok(Sides {
        base: stage(1).unwrap_or_default(),
        ours: stage(2)?,
        theirs: stage(3)?,
    })
}

/// What kind of conflict a file is in (D-310): text to merge, one side
/// deleting what the other changed, or binary (no lines to merge).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    Text(Sides),
    /// You deleted it; theirs changed it (their text).
    DeletedByUs {
        theirs: String,
    },
    /// They deleted it; you changed it (your text).
    DeletedByThem {
        ours: String,
    },
    Binary,
}

/// The kind of conflict `path` is in, from the index's stages.
pub fn conflict(root: &Path, path: &Path) -> Result<Conflict, String> {
    let rel = rel(root, path);
    let stage = |n: u8| git_raw(root, &["show", &format!(":{n}:{rel}")]).ok();
    let (base, ours, theirs) = (stage(1), stage(2), stage(3));
    let binary = |t: &Option<String>| t.as_ref().is_some_and(|t| t.contains('\0'));
    if binary(&base) || binary(&ours) || binary(&theirs) {
        return Ok(Conflict::Binary);
    }
    Ok(match (ours, theirs) {
        (Some(ours), Some(theirs)) => Conflict::Text(Sides {
            base: base.unwrap_or_default(),
            ours,
            theirs,
        }),
        (None, Some(theirs)) => Conflict::DeletedByUs { theirs },
        (Some(ours), None) => Conflict::DeletedByThem { ours },
        (None, None) => return Err(format!("{rel} isn't in conflict")),
    })
}

/// How a conflict without lines to merge is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Your version (`git checkout --ours`), then `git add`.
    Ours,
    /// Theirs.
    Theirs,
    /// The file deleted (`git rm`).
    Delete,
}

/// Settle `path`'s conflict as `how` says.
pub fn resolve(root: &Path, path: &Path, how: Resolution) -> Result<(), String> {
    let p = path.to_string_lossy();
    match how {
        Resolution::Delete => git(root, &["rm", "-q", "--", &p]).map(|_| ()),
        Resolution::Ours | Resolution::Theirs => {
            let side = if how == Resolution::Ours {
                "--ours"
            } else {
                "--theirs"
            };
            git(root, &["checkout", side, "--", &p])?;
            mark_resolved(root, path)
        }
    }
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Mark `path` resolved (`git add`), its text as written.
pub fn mark_resolved(root: &Path, path: &Path) -> Result<(), String> {
    let p = path.to_string_lossy();
    git(root, &["add", "--", &p]).map(|_| ())
}

/// Who changed a chunk of the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    /// Only yours.
    Ours,
    /// Only theirs.
    Theirs,
    /// Both, the same way.
    Both,
    /// Both, differently: a conflict.
    Conflict,
}

/// A stretch of the base that one side or both changed: its lines in the
/// base and in each side (a side that left it alone has the base's lines).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
    pub kind: ChunkKind,
}

impl Chunk {
    /// Whether one side's change can go in without asking.
    pub fn is_conflict(&self) -> bool {
        self.kind == ChunkKind::Conflict
    }
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The chunks of a three-way merge, in order: each side's changes to
/// `base`, those that overlap or touch grouped (as git does: changes to
/// adjacent lines conflict).
pub fn chunks(base: &str, ours: &str, theirs: &str) -> Vec<Chunk> {
    let o = line_changes(base, ours);
    let t = line_changes(base, theirs);
    // Every change by where it starts in the base, tagged with its side.
    let mut all: Vec<(Range<usize>, bool)> = o
        .iter()
        .map(|c| (c.old.clone(), true))
        .chain(t.iter().map(|c| (c.old.clone(), false)))
        .collect();
    all.sort_by_key(|(r, _)| (r.start, r.end));
    let mut groups: Vec<(Range<usize>, bool, bool)> = Vec::new();
    for (r, mine) in all {
        match groups.last_mut() {
            Some((g, a, b)) if r.start <= g.end => {
                g.end = g.end.max(r.end);
                *a |= mine;
                *b |= !mine;
            }
            _ => groups.push((r, mine, !mine)),
        }
    }
    let (ol, tl) = (lines(ours), lines(theirs));
    groups
        .into_iter()
        .map(|(b, in_ours, in_theirs)| {
            let ours = side_range(&o, &b);
            let theirs = side_range(&t, &b);
            let kind = match (in_ours, in_theirs) {
                (true, false) => ChunkKind::Ours,
                (false, true) => ChunkKind::Theirs,
                _ if ol[ours.clone()] == tl[theirs.clone()] => ChunkKind::Both,
                _ => ChunkKind::Conflict,
            };
            Chunk {
                base: b,
                ours,
                theirs,
                kind,
            }
        })
        .collect()
}

/// Base lines `b` in a side whose changes to the base are `changes`: the
/// side's lines from where `b` starts to where it ends, through any of
/// its changes inside. (A merge's result is a side too: where a chunk is
/// in it now, however it was edited.)
pub fn side_range(changes: &[crate::LineChange], b: &Range<usize>) -> Range<usize> {
    // Where a base line lands in the side, given the changes before it.
    let map = |line: usize, end: bool| -> usize {
        let mut shift: isize = 0;
        for c in changes {
            let inside = if end {
                c.old.start < line && line <= c.old.end || c.old.is_empty() && c.old.start == line
            } else {
                c.old.start <= line && line < c.old.end || c.old.is_empty() && c.old.start == line
            };
            if inside {
                return if end { c.new.end } else { c.new.start };
            }
            if c.old.end <= line && !(c.old.is_empty() && c.old.start == line) {
                shift += c.new.len() as isize - c.old.len() as isize;
            }
        }
        (line as isize + shift) as usize
    };
    map(b.start, false)..map(b.end, true)
}

/// A side's lines `r` of `text`, as text.
pub fn slice(text: &str, r: &Range<usize>) -> String {
    lines(text)[r.clone()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";

    #[test]
    fn changes_pair_up_by_side() {
        // Yours changes b; theirs changes f; both change d, differently.
        let ours = "a\nB\nc\nD1\ne\nf\ng\n";
        let theirs = "a\nb\nc\nD2\ne\nF\ng\n";
        let c = chunks(BASE, ours, theirs);
        let kinds: Vec<ChunkKind> = c.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [ChunkKind::Ours, ChunkKind::Conflict, ChunkKind::Theirs]
        );
        assert_eq!(c[0].base, 1..2);
        assert_eq!(slice(ours, &c[0].ours), "B\n");
        assert_eq!(slice(theirs, &c[0].theirs), "b\n", "theirs left it");
        assert_eq!(slice(ours, &c[1].ours), "D1\n");
        assert_eq!(slice(theirs, &c[1].theirs), "D2\n");
        assert_eq!(slice(theirs, &c[2].theirs), "F\n");
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_conflict() {
        let both = "a\nb\nX\nd\ne\nf\ng\n";
        let c = chunks(BASE, both, both);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, ChunkKind::Both);
    }

    #[test]
    fn adjacent_changes_conflict_and_lines_shift() {
        // Yours inserts two lines at the top and changes c; theirs
        // changes d (next to c) and deletes g.
        let ours = "0\n1\na\nb\nC\nd\ne\nf\ng\n";
        let theirs = "a\nb\nc\nD\ne\nf\n";
        let c = chunks(BASE, ours, theirs);
        let kinds: Vec<ChunkKind> = c.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [ChunkKind::Ours, ChunkKind::Conflict, ChunkKind::Theirs]
        );
        assert_eq!(c[0].ours, 0..2);
        assert_eq!(c[0].base, 0..0);
        // c and d together: yours "C d", theirs "c D".
        assert_eq!(c[1].base, 2..4);
        assert_eq!(slice(ours, &c[1].ours), "C\nd\n");
        assert_eq!(slice(theirs, &c[1].theirs), "c\nD\n");
        // g deleted: nothing in theirs, after f.
        assert_eq!(c[2].base, 6..7);
        assert_eq!(c[2].theirs, 6..6);
        assert_eq!(c[2].ours, 8..9);
    }

    #[cfg(unix)]
    #[test]
    fn reads_a_conflicted_files_versions() {
        let dir = std::env::temp_dir().join(format!("oxide-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| git(&dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        let f = dir.join("f.txt");
        std::fs::write(&f, BASE).unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "base"]);
        g(&["checkout", "-qb", "other"]);
        std::fs::write(&f, "a\nb\nc\nTHEIRS\ne\nf\ng\n").unwrap();
        g(&["commit", "-qam", "theirs"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(&f, "a\nb\nc\nOURS\ne\nf\ng\n").unwrap();
        g(&["commit", "-qam", "ours"]);
        assert!(git(&dir, &["merge", "other"]).is_err(), "conflicts");
        let s = sides(&dir, &f).unwrap();
        assert_eq!(s.base, BASE);
        assert!(s.ours.contains("OURS") && s.theirs.contains("THEIRS"));
        assert!(matches!(conflict(&dir, &f), Ok(Conflict::Text(_))));
        std::fs::write(&f, "a\nb\nc\nBOTH\ne\nf\ng\n").unwrap();
        mark_resolved(&dir, &f).unwrap();
        assert!(!g(&["status", "--porcelain"]).starts_with("UU"));
        g(&["commit", "-qm", "merged"]);
        // They delete it, you change it: kept, or deleted.
        g(&["checkout", "-qb", "gone"]);
        g(&["rm", "-q", "f.txt"]);
        g(&["commit", "-qm", "delete"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(&f, "changed\n").unwrap();
        g(&["commit", "-qam", "change"]);
        assert!(git(&dir, &["merge", "gone"]).is_err());
        assert_eq!(
            conflict(&dir, &f),
            Ok(Conflict::DeletedByThem {
                ours: "changed\n".into()
            })
        );
        resolve(&dir, &f, Resolution::Ours).unwrap();
        assert!(
            g(&["status", "--porcelain"]).is_empty()
                || !g(&["status", "--porcelain"]).contains("UD")
        );
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "changed\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
