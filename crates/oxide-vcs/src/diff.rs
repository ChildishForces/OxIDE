//! Line and word diffs (imara-diff, histogram): the editor's change
//! markers against `HEAD`, and the diff viewer's hunks and in-line
//! highlights.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineChangeKind {
    /// Lines only in the new text.
    Added,
    /// Lines in both, changed.
    Modified,
    /// Lines only in the old text (`new` is empty: they were before
    /// `new.start`).
    Deleted,
}

/// A hunk: lines `old` (0-based, in the old text) became `new`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub kind: LineChangeKind,
}

/// The hunks between `old` and `new`, in order.
pub fn line_changes(old: &str, new: &str) -> Vec<LineChange> {
    let input = InternedInput::new(old, new);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .map(|h| {
            let old = h.before.start as usize..h.before.end as usize;
            let new = h.after.start as usize..h.after.end as usize;
            let kind = if old.is_empty() {
                LineChangeKind::Added
            } else if new.is_empty() {
                LineChangeKind::Deleted
            } else {
                LineChangeKind::Modified
            };
            LineChange { old, new, kind }
        })
        .collect()
}

/// Words, spaces and punctuation, for word-level highlights.
fn words(s: &str) -> Vec<Range<usize>> {
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut last = None;
    for (i, c) in s.char_indices() {
        let k = class(c);
        match out.last_mut() {
            Some(r) if last == Some(k) && k != 2 => r.end = i + c.len_utf8(),
            _ => out.push(i..i + c.len_utf8()),
        }
        last = Some(k);
    }
    out
}

/// A list of words as imara-diff tokens.
struct Tokens<'a>(&'a [&'a str]);

impl<'a> imara_diff::TokenSource for Tokens<'a> {
    type Token = &'a str;
    type Tokenizer = std::iter::Copied<std::slice::Iter<'a, &'a str>>;

    fn tokenize(&self) -> Self::Tokenizer {
        self.0.iter().copied()
    }

    fn estimate_tokens(&self) -> u32 {
        self.0.len() as u32
    }
}

/// The byte ranges that differ between two versions of some lines, word by
/// word: (in `old`, in `new`).
pub fn word_changes(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    token_changes(old, new, words)
}

/// As [`word_changes`], character by character (the diff viewer's
/// "Highlight characters", D-297).
pub fn char_changes(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    token_changes(old, new, |s| {
        s.char_indices().map(|(i, c)| i..i + c.len_utf8()).collect()
    })
}

/// The byte ranges that differ, token by token (`split` cuts a text into
/// its tokens' ranges), runs of changed tokens merged.
fn token_changes(
    old: &str,
    new: &str,
    split: impl Fn(&str) -> Vec<Range<usize>>,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (ow, nw) = (split(old), split(new));
    let ot: Vec<&str> = ow.iter().map(|r| &old[r.clone()]).collect();
    let nt: Vec<&str> = nw.iter().map(|r| &new[r.clone()]).collect();
    let input = InternedInput::new(Tokens(&ot), Tokens(&nt));
    let diff = Diff::compute(Algorithm::Histogram, &input);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for h in diff.hunks() {
        if !h.before.is_empty() {
            a.push(ow[h.before.start as usize].start..ow[h.before.end as usize - 1].end);
        }
        if !h.after.is_empty() {
            b.push(nw[h.after.start as usize].start..nw[h.after.end as usize - 1].end);
        }
    }
    (a, b)
}

/// A unified diff of one file (S19: Local History's Create Patch), as
/// `git diff` writes it: `a/` and `b/` paths (`/dev/null` for a side that
/// didn't exist), three lines of context, hunks merged where their
/// context meets. Empty when nothing changed.
pub fn unified_text(rel: &str, old: Option<&str>, new: Option<&str>) -> String {
    const CTX: usize = 3;
    let (o, n) = (old.unwrap_or(""), new.unwrap_or(""));
    let changes = line_changes(o, n);
    if changes.is_empty() {
        return String::new();
    }
    let ol: Vec<&str> = o.lines().collect();
    let nl: Vec<&str> = n.lines().collect();
    let mut out = format!("diff --git a/{rel} b/{rel}\n");
    out.push_str(&match old {
        Some(_) => format!("--- a/{rel}\n"),
        None => "--- /dev/null\n".to_string(),
    });
    out.push_str(&match new {
        Some(_) => format!("+++ b/{rel}\n"),
        None => "+++ /dev/null\n".to_string(),
    });
    let mut i = 0;
    while i < changes.len() {
        let mut j = i;
        while j + 1 < changes.len() && changes[j + 1].old.start <= changes[j].old.end + 2 * CTX {
            j += 1;
        }
        let first = &changes[i];
        let last = &changes[j];
        let so = first.old.start.saturating_sub(CTX);
        let sn = first.new.start - (first.old.start - so);
        let eo = (last.old.end + CTX).min(ol.len());
        let en = (last.new.end + (eo - last.old.end)).min(nl.len());
        let mut body = String::new();
        let mut at = so;
        for c in &changes[i..=j] {
            for l in &ol[at..c.old.start] {
                body.push_str(&format!(" {l}\n"));
            }
            for l in &ol[c.old.clone()] {
                body.push_str(&format!("-{l}\n"));
            }
            for l in &nl[c.new.clone()] {
                body.push_str(&format!("+{l}\n"));
            }
            at = c.old.end;
        }
        for l in &ol[at..eo] {
            body.push_str(&format!(" {l}\n"));
        }
        let span = |start: usize, len: usize| {
            if len == 0 {
                format!("{start},0")
            } else {
                format!("{},{len}", start + 1)
            }
        };
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            span(so, eo - so),
            span(sn, en - sn)
        ));
        out.push_str(&body);
        i = j + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_by_kind() {
        let old = "a\nb\nc\nd\n";
        let new = "a\nB\nc\nnew\nd\n";
        let c = line_changes(old, new);
        assert_eq!(
            c,
            [
                LineChange {
                    old: 1..2,
                    new: 1..2,
                    kind: LineChangeKind::Modified
                },
                LineChange {
                    old: 3..3,
                    new: 3..4,
                    kind: LineChangeKind::Added
                },
            ]
        );
        let gone = line_changes("a\nb\nc\n", "a\nc\n");
        assert_eq!(gone[0].kind, LineChangeKind::Deleted);
        assert_eq!(gone[0].new, 1..1);
    }

    #[test]
    fn words_that_changed() {
        let (a, b) = word_changes("let x = old(1);", "let x = new(1, 2);");
        assert_eq!(
            a.iter()
                .map(|r| &"let x = old(1);"[r.clone()])
                .collect::<Vec<_>>(),
            ["old"]
        );
        assert_eq!(
            b.iter()
                .map(|r| &"let x = new(1, 2);"[r.clone()])
                .collect::<Vec<_>>(),
            ["new", ", 2"]
        );
    }

    #[test]
    fn unified_hunks_as_git_writes_them() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";
        let new = "a\nB\nc\nd\ne\nf\ng\nh\ni\nj\nk\n";
        let t = unified_text("x.txt", Some(old), Some(new));
        assert_eq!(
            t,
            "diff --git a/x.txt b/x.txt\n--- a/x.txt\n+++ b/x.txt\n\
             @@ -1,5 +1,5 @@\n a\n-b\n+B\n c\n d\n e\n\
             @@ -8,3 +8,4 @@\n h\n i\n j\n+k\n"
        );
        let added = unified_text("n.txt", None, Some("one\n"));
        assert!(
            added.contains("--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,1 @@\n+one\n"),
            "{added}"
        );
        assert!(unified_text("s.txt", Some("same\n"), Some("same\n")).is_empty());
    }
}
