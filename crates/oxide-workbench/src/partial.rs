//! Partial commits (D-653), as IntelliJ's: in a file's commit diff each
//! change has a checkbox, and so does each of its lines; what's left out
//! stays uncommitted. A file's selection is kept by the changes' content
//! (their old and new lines), so it holds while the file is edited
//! elsewhere; a change whose lines change is a new change, included.
//!
//! The text committed is the old text with the included parts of each
//! change applied: a change's old lines that are left out stay, followed
//! by its new lines that are kept (`PartialCommitHelper`'s order for a
//! change split by lines).

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use oxide_git::LineChange;

/// What's left out of a file's commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Changes left out whole, by their content.
    pub excluded: HashSet<u64>,
    /// Lines left out: the change's content, the side (`true`: a new
    /// line, `false`: an old one, its removal), and the line's place in
    /// the change.
    pub lines: HashSet<(u64, bool, usize)>,
    /// Only the change at these lines (now) goes in (D-654: committed
    /// from its gutter marker); a removal's is the line it was before.
    pub only: Option<std::ops::Range<usize>>,
}

/// How much of something is included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    All,
    Some,
    None,
}

/// A change's key: its old lines and its new ones.
pub fn key(old: &[&str], new: &[&str], c: &LineChange) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    old[c.old.clone()].hash(&mut h);
    0xffu8.hash(&mut h);
    new[c.new.clone()].hash(&mut h);
    h.finish()
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.excluded.is_empty() && self.lines.is_empty() && self.only.is_none()
    }

    /// Whether `c` is the change `only` names (always, without one).
    fn chosen(&self, c: &LineChange) -> bool {
        self.only.as_ref().is_none_or(|r| {
            if c.new.is_empty() || r.is_empty() {
                c.new.start == r.start
            } else {
                c.new.start < r.end && r.start < c.new.end
            }
        })
    }

    /// Whether line `i` (of the change's `new` side if `new`, else its old
    /// side) is in.
    pub fn line_in(&self, k: u64, new: bool, i: usize) -> bool {
        !self.excluded.contains(&k) && !self.lines.contains(&(k, new, i))
    }

    /// A change's tick: all its lines in, some, or none.
    pub fn tick(&self, k: u64, c: &LineChange) -> Tick {
        if self.excluded.contains(&k) {
            return Tick::None;
        }
        let total = c.old.len() + c.new.len();
        let out = self.lines.iter().filter(|(x, ..)| *x == k).count();
        match out {
            0 => Tick::All,
            n if n >= total => Tick::None,
            _ => Tick::Some,
        }
    }

    /// The change's checkbox clicked: all in unless it was all in.
    pub fn toggle_change(&mut self, k: u64, c: &LineChange) {
        let on = self.tick(k, c) != Tick::All;
        self.lines.retain(|(x, ..)| *x != k);
        if on {
            self.excluded.remove(&k);
        } else {
            self.excluded.insert(k);
        }
    }

    /// A line's checkbox clicked.
    pub fn toggle_line(&mut self, k: u64, c: &LineChange, new: bool, i: usize) {
        if self.excluded.remove(&k) {
            // The whole change was out: every line out but this one.
            for j in 0..c.old.len() {
                self.lines.insert((k, false, j));
            }
            for j in 0..c.new.len() {
                self.lines.insert((k, true, j));
            }
        }
        if !self.lines.remove(&(k, new, i)) {
            self.lines.insert((k, new, i));
        }
        if self.tick(k, c) == Tick::None {
            self.lines.retain(|(x, ..)| *x != k);
            self.excluded.insert(k);
        }
    }

    /// Put a line in or out (Include/Exclude Lines into Commit).
    pub fn set_line(&mut self, k: u64, c: &LineChange, new: bool, i: usize, on: bool) {
        if self.line_in(k, new, i) != on {
            self.toggle_line(k, c, new, i);
        }
    }

    /// Forget what no change has any more (the file was edited).
    pub fn retain_keys(&mut self, keys: &HashSet<u64>) {
        self.excluded.retain(|k| keys.contains(k));
        self.lines.retain(|(k, ..)| keys.contains(k));
    }
}

/// The changes between `old` and `new` with their keys.
pub fn keyed(old: &str, new: &str) -> Vec<(u64, LineChange)> {
    let ol: Vec<&str> = old.split_inclusive('\n').collect();
    let nl: Vec<&str> = new.split_inclusive('\n').collect();
    oxide_git::line_changes(old, new)
        .into_iter()
        .map(|c| (key(&ol, &nl, &c), c))
        .collect()
}

/// How much of a file's `changes` (keyed) `sel` includes.
pub fn file_tick(changes: &[(u64, LineChange)], sel: &Selection) -> Tick {
    if changes.is_empty() {
        return Tick::All;
    }
    let ticks: Vec<Tick> = changes.iter().map(|(k, c)| sel.tick(*k, c)).collect();
    if ticks.iter().all(|t| *t == Tick::All) {
        Tick::All
    } else if ticks.iter().all(|t| *t == Tick::None) {
        Tick::None
    } else {
        Tick::Some
    }
}

/// The text to commit: `old` with what `sel` includes of each change.
pub fn content(old: &str, new: &str, sel: &Selection) -> String {
    let ol: Vec<&str> = old.split_inclusive('\n').collect();
    let nl: Vec<&str> = new.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut at = 0;
    for c in oxide_git::line_changes(old, new) {
        let k = key(&ol, &nl, &c);
        let chosen = sel.chosen(&c);
        for l in &ol[at.min(ol.len())..c.old.start.min(ol.len())] {
            out.push_str(l);
        }
        for (j, l) in ol[c.old.clone()].iter().enumerate() {
            if !chosen || !sel.line_in(k, false, j) {
                out.push_str(l);
            }
        }
        for (j, l) in nl[c.new.clone()].iter().enumerate() {
            if chosen && sel.line_in(k, true, j) {
                out.push_str(l);
            }
        }
        at = c.old.end;
    }
    for l in &ol[at.min(ol.len())..] {
        out.push_str(l);
    }
    out
}

/// Whether change `c` meets lines `rows` of the new text (a removal: the
/// line it was before, or the one after it).
fn meets(c: &LineChange, rows: &std::ops::Range<usize>) -> bool {
    if c.new.is_empty() {
        rows.start <= c.new.start && c.new.start <= rows.end.max(rows.start)
    } else {
        c.new.start < rows.end.max(rows.start + 1) && rows.start < c.new.end
    }
}

/// Only what's on lines `rows` of `new` (D-656: Stage Lines): the changes
/// that meet them, each with its new lines outside them left out; its
/// removals go with it.
pub fn lines_only(old: &str, new: &str, rows: std::ops::Range<usize>) -> Selection {
    let mut sel = Selection::default();
    for (k, c) in keyed(old, new) {
        if !meets(&c, &rows) {
            sel.excluded.insert(k);
            continue;
        }
        for i in 0..c.new.len() {
            if !rows.is_empty() && !rows.contains(&(c.new.start + i)) {
                sel.lines.insert((k, true, i));
            }
        }
    }
    sel
}

/// Everything but what's on lines `rows` of `new` (D-656: Unstage Lines,
/// Rollback Lines): the changes meeting them lose their new lines there,
/// and, when none of their new lines are left, their removals too (the
/// old lines come back).
pub fn lines_except(old: &str, new: &str, rows: std::ops::Range<usize>) -> Selection {
    let mut sel = Selection::default();
    for (k, c) in keyed(old, new) {
        if !meets(&c, &rows) {
            continue;
        }
        let out: Vec<usize> = (0..c.new.len())
            .filter(|i| rows.contains(&(c.new.start + i)) || rows.is_empty())
            .collect();
        if out.len() == c.new.len() {
            sel.excluded.insert(k);
        } else {
            for i in out {
                sel.lines.insert((k, true, i));
            }
        }
    }
    sel
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "a\nb\nc\nd\ne\n";
    const NEW: &str = "a\nB\nc\nd\ne\nf\ng\n";

    #[test]
    fn changes_and_lines_left_out() {
        let ch = keyed(OLD, NEW);
        assert_eq!(ch.len(), 2, "b→B, and f, g added");
        let mut s = Selection::default();
        assert_eq!(content(OLD, NEW, &s), NEW);
        // The first change out: b stays.
        s.toggle_change(ch[0].0, &ch[0].1);
        assert_eq!(content(OLD, NEW, &s), "a\nb\nc\nd\ne\nf\ng\n");
        assert_eq!(file_tick(&keyed(OLD, NEW), &s), Tick::Some);
        // Back in; then only `g` left out of the second.
        s.toggle_change(ch[0].0, &ch[0].1);
        s.toggle_line(ch[1].0, &ch[1].1, true, 1);
        assert_eq!(content(OLD, NEW, &s), "a\nB\nc\nd\ne\nf\n");
        assert_eq!(s.tick(ch[1].0, &ch[1].1), Tick::Some);
        // Its other line out too: the change is out.
        s.toggle_line(ch[1].0, &ch[1].1, true, 0);
        assert_eq!(s.tick(ch[1].0, &ch[1].1), Tick::None);
        assert!(s.excluded.contains(&ch[1].0));
        // A line of a change left out whole: that line alone in.
        s.toggle_line(ch[1].0, &ch[1].1, true, 0);
        assert_eq!(content(OLD, NEW, &s), "a\nB\nc\nd\ne\nf\n");
        // A modification split: the removal kept, the new line in.
        let mut s = Selection::default();
        s.toggle_line(ch[0].0, &ch[0].1, false, 0);
        assert_eq!(content(OLD, NEW, &s), "a\nb\nB\nc\nd\ne\nf\ng\n");
    }

    #[test]
    fn only_the_change_at_some_lines() {
        // From the gutter: only `f, g` (new lines 5..7).
        let s = Selection {
            only: Some(5..7),
            ..Default::default()
        };
        assert_eq!(content(OLD, NEW, &s), "a\nb\nc\nd\ne\nf\ng\n");
        let s = Selection {
            only: Some(1..2),
            ..Default::default()
        };
        assert_eq!(content(OLD, NEW, &s), "a\nB\nc\nd\ne\n");
        // A removal: the line it was before.
        let s = Selection {
            only: Some(1..1),
            ..Default::default()
        };
        assert_eq!(content("a\nb\nc\n", "a\nc\n", &s), "a\nc\n");
    }

    #[test]
    fn some_lines_only_or_all_but_them() {
        // OLD a b c d e; NEW a B c d e f g.
        // Stage Lines on `f` (new line 5): only f.
        let only = lines_only(OLD, NEW, 5..6);
        assert_eq!(content(OLD, NEW, &only), "a\nb\nc\nd\ne\nf\n");
        // On `B`: the modification, b removed.
        let only = lines_only(OLD, NEW, 1..2);
        assert_eq!(content(OLD, NEW, &only), "a\nB\nc\nd\ne\n");
        // A caret (no lines): the change it's in.
        let only = lines_only(OLD, NEW, 6..6);
        assert_eq!(content(OLD, NEW, &only), "a\nb\nc\nd\ne\nf\ng\n");
        // Rollback Lines on `g`: everything but g.
        let but = lines_except(OLD, NEW, 6..7);
        assert_eq!(content(OLD, NEW, &but), "a\nB\nc\nd\ne\nf\n");
        // On `B`: b back.
        let but = lines_except(OLD, NEW, 1..2);
        assert_eq!(content(OLD, NEW, &but), "a\nb\nc\nd\ne\nf\ng\n");
        // A removal, from the line after it.
        let but = lines_except("a\nb\nc\n", "a\nc\n", 1..2);
        assert_eq!(content("a\nb\nc\n", "a\nc\n", &but), "a\nb\nc\n");
    }

    #[test]
    fn lines_set_in_or_out() {
        let ch = keyed(OLD, NEW);
        let mut s = Selection::default();
        s.set_line(ch[1].0, &ch[1].1, true, 0, false);
        s.set_line(ch[1].0, &ch[1].1, true, 0, false);
        assert_eq!(content(OLD, NEW, &s), "a\nB\nc\nd\ne\ng\n");
        s.set_line(ch[1].0, &ch[1].1, true, 0, true);
        assert!(s.is_empty());
    }

    #[test]
    fn edits_elsewhere_keep_the_selection() {
        let mut s = Selection::default();
        let ch = keyed(OLD, NEW);
        s.toggle_change(ch[1].0, &ch[1].1);
        // `a` edited: the f, g change is the same, still out.
        let newer = "A\nB\nc\nd\ne\nf\ng\n";
        let ch2 = keyed(OLD, newer);
        let keys: HashSet<u64> = ch2.iter().map(|(k, _)| *k).collect();
        s.retain_keys(&keys);
        assert_eq!(content(OLD, newer, &s), "A\nB\nc\nd\ne\n");
    }
}
