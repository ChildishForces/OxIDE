//! Three-way merges (D-308): a conflicted file's versions, and the changes
//! each side made to the base, paired up as IntelliJ's merge dialog shows
//! them.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::{LineChange, Operation, StatusKind, line_changes};

/// A conflicted file's three versions: the common ancestor (empty when
/// both sides added the file), yours (`:2:`, the branch you're on) and
/// theirs (`:3:`, what's being merged in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sides {
    pub base: String,
    pub ours: String,
    pub theirs: String,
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
pub fn side_range(changes: &[LineChange], b: &Range<usize>) -> Range<usize> {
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

/// Words, runs of spaces, line ends and single other characters: what
/// Resolve Simple Conflicts merges by.
fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let class = |c: char| {
        if c == '\n' {
            0
        } else if c.is_alphanumeric() || c == '_' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            3
        }
    };
    let mut last = None;
    for c in text.chars() {
        let k = class(c);
        match out.last_mut() {
            Some(t) if last == Some(k) && (k == 1 || k == 2) => t.push(c),
            _ => out.push(c.to_string()),
        }
        last = Some(k);
    }
    out
}

/// `text` as one token a line, for the line merge to work on.
fn token_lines(text: &str) -> String {
    tokens(text)
        .iter()
        .map(|t| format!("{}\n", t.replace('\n', "\u{1}")))
        .collect()
}

/// The merge of `ours` and `theirs` with `base` taking each side's
/// changes (the side that changed; both's when they agree), or `None`
/// where they conflict. Works on any merge's lines (tokens too).
fn merged(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let cs = chunks(base, ours, theirs);
    if cs.iter().any(Chunk::is_conflict) {
        return None;
    }
    let (bl, ol, tl) = (lines(base), lines(ours), lines(theirs));
    let mut out = String::new();
    let mut at = 0;
    for c in &cs {
        out.push_str(&bl[at..c.base.start].concat());
        match c.kind {
            ChunkKind::Theirs => out.push_str(&tl[c.theirs.clone()].concat()),
            _ => out.push_str(&ol[c.ours.clone()].concat()),
        }
        at = c.base.end;
    }
    out.push_str(&bl[at..].concat());
    Some(out)
}

/// Resolve Simple Conflicts (S15), IntelliJ's: a conflict whose two sides
/// changed the same lines in different places (different words) merged
/// word by word; `None` when they changed the same words.
pub fn resolve_simple(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let m = merged(&token_lines(base), &token_lines(ours), &token_lines(theirs))?;
    Some(
        m.split_inclusive('\n')
            .map(|l| l.strip_suffix('\n').unwrap_or(l).replace('\u{1}', "\n"))
            .collect(),
    )
}

/// A whole file merged (the Conflicts dialog's Resolve All Simple
/// Conflicts, S15): every change taken, each conflict resolved word by
/// word; `None` if a conflict can't be.
pub fn resolve_file(sides: &Sides) -> Option<String> {
    let (base, ours, theirs) = (&sides.base, &sides.ours, &sides.theirs);
    let cs = chunks(base, ours, theirs);
    let (bl, ol, tl) = (lines(base), lines(ours), lines(theirs));
    let mut out = String::new();
    let mut at = 0;
    for c in &cs {
        out.push_str(&bl[at..c.base.start].concat());
        let (o, t) = (ol[c.ours.clone()].concat(), tl[c.theirs.clone()].concat());
        match c.kind {
            ChunkKind::Theirs => out.push_str(&t),
            ChunkKind::Ours | ChunkKind::Both => out.push_str(&o),
            ChunkKind::Conflict => {
                out.push_str(&resolve_simple(&bl[c.base.clone()].concat(), &o, &t)?);
            }
        }
        at = c.base.end;
    }
    out.push_str(&bl[at..].concat());
    Some(out)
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
    /// More than two sides, this many: only what's in the file itself, with
    /// markers, shows them all.
    Many(usize),
}

/// How a conflict without lines to merge is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Your version.
    Ours,
    /// Theirs.
    Theirs,
    /// The file deleted.
    Delete,
}

/// A file in conflict, and what each side did to it: `Modified`, `Added`
/// or `Deleted`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflicted {
    /// Absolute.
    pub path: PathBuf,
    pub ours: StatusKind,
    pub theirs: StatusKind,
    /// What the sides are called, where "yours" and "theirs" don't say
    /// ([`Merging::names`]).
    pub names: Option<[String; 2]>,
}

/// Operations that stop on conflicts, and what settles them
/// ([`Repository::merging`]).
///
/// [`Repository::merging`]: crate::Repository::merging
pub trait Merging {
    /// The operation stopped part way, if any. Asked on the UI thread too:
    /// from what's on disk, with no process run.
    fn stopped(&self) -> Option<Operation>;

    /// Whether its operations can stop part way at all. Where they can't,
    /// conflicts are kept in the commits that have them ([`Merging::kept`]).
    fn stops(&self) -> bool {
        true
    }

    /// The conflicts kept in commit `id`, if the system keeps them in
    /// commits; these are those of the files on disk.
    fn kept(&self, _id: &str) -> Option<Box<dyn Merging + '_>> {
        None
    }

    /// What stopped, for a heading: "Merging branch feature into branch
    /// main".
    fn heading(&self) -> String;

    /// Whether what a failed operation said means it stopped on conflicts,
    /// to be resolved and gone on with.
    fn says_conflicts(&self, said: &str) -> bool;

    /// The files in conflict, sorted by path.
    fn conflicted(&self) -> Result<Vec<Conflicted>, String>;

    /// What a file's two sides are called ("“Sort notes by name”"), where
    /// neither is simply yours or theirs.
    fn names(&self, _path: &Path) -> Option<[String; 2]> {
        None
    }

    /// A file's conflict; an error if it isn't in one.
    fn conflict(&self, path: &Path) -> Result<Conflict, String>;

    /// Settle a file's conflict with a whole side, or without the file.
    fn settle(&self, path: &Path, how: Resolution) -> Result<(), String>;

    /// Settle a file's conflict with this text.
    fn settle_with(&self, path: &Path, text: &str) -> Result<(), String> {
        std::fs::write(path, text).map_err(|e| format!("Can't write {}: {e}", path.display()))?;
        self.mark_resolved(path)
    }

    /// A file is resolved as it is on disk.
    fn mark_resolved(&self, path: &Path) -> Result<(), String>;

    /// Go on with the operation, every conflict resolved.
    fn resume(&self, operation: Operation) -> Result<String, String>;

    /// Give the operation up: everything as it was before it.
    fn abort(&self, operation: Operation) -> Result<String, String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";

    #[test]
    fn simple_conflicts_merge_word_by_word() {
        // Both changed the line, different words: merged.
        assert_eq!(
            resolve_simple(
                "let a = f(x, y);\n",
                "let b = f(x, y);\n",
                "let a = f(x, z);\n"
            )
            .as_deref(),
            Some("let b = f(x, z);\n")
        );
        // The same word, differently: not simple.
        assert_eq!(resolve_simple("a b\n", "a c\n", "a d\n"), None);
        // Lines added on each side within the chunk, apart.
        assert_eq!(
            resolve_simple("x\ny\n", "x1\ny\n", "x\ny2\n").as_deref(),
            Some("x1\ny2\n")
        );
        // A whole file: the other changes taken, the conflict merged.
        let sides = Sides {
            base: BASE.into(),
            ours: "a\nB\nc\nd one\ne\nf\ng\n".into(),
            theirs: "a\nb\nc\nd two\ne\nF\ng\n".into(),
        };
        // "d" became "d one" and "d two": the same place, not simple.
        assert_eq!(resolve_file(&sides), None);
        let sides = Sides {
            base: "a\nfn f(x: u8) {}\nz\n".into(),
            ours: "A\nfn g(x: u8) {}\nz\n".into(),
            theirs: "a\nfn f(x: u16) {}\nZ\n".into(),
        };
        assert_eq!(
            resolve_file(&sides).as_deref(),
            Some("A\nfn g(x: u16) {}\nZ\n")
        );
    }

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
}
