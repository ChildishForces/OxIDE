//! TODO items (D-652), IntelliJ's default patterns (`\btodo\b.*` and
//! `\bfixme\b.*`, case-insensitive, in comments; a plain text file is all
//! comment), each to the end of its line and on through the comment lines
//! under it indented past its start (a multi-line TODO). And the commit
//! check's sorting of them, `TodoCheckinHandlerWorker`'s: in a new file
//! every item is added; otherwise the items in the lines the commit
//! changed (and the line before each change) are added or edited when the
//! old text of those lines had no item with the same words, else they are
//! "in changed fragments".

use std::ops::Range;

/// A language's comments: the line prefix (`//`) and the block's ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comments {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
    /// The whole file is text (IntelliJ's plain text: TODOs anywhere).
    pub plain: bool,
}

/// An item: its first line (0-based), the bytes of that line it starts
/// at, and its text (the lines joined with a space).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub line: usize,
    pub range: Range<usize>,
    pub text: String,
    /// The last line it reaches.
    pub last: usize,
}

/// Where `todo` or `fixme` starts as a word in `s` (bytes), if it does.
fn keyword(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    let b = lower.as_bytes();
    for word in ["todo", "fixme"] {
        let mut from = 0;
        while let Some(i) = lower[from..].find(word).map(|i| i + from) {
            let before = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            let end = i + word.len();
            let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
            if before && after {
                return Some(i);
            }
            from = i + 1;
        }
    }
    None
}

/// Each line's comment, as bytes of the line (`None`: none on it).
fn comment_spans(text: &str, c: &Comments) -> Vec<Option<Range<usize>>> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.split('\n') {
        if c.plain {
            out.push(Some(0..line.len()));
            continue;
        }
        let mut span: Option<Range<usize>> = None;
        let mut at = 0;
        let add = |r: Range<usize>, span: &mut Option<Range<usize>>| {
            *span = Some(match span.take() {
                Some(s) => s.start.min(r.start)..s.end.max(r.end),
                None => r,
            });
        };
        loop {
            if in_block {
                let (_, close) = c.block.as_ref().expect("in a block");
                match line[at..].find(close.as_str()) {
                    Some(i) => {
                        add(at..at + i, &mut span);
                        at += i + close.len();
                        in_block = false;
                    }
                    None => {
                        add(at..line.len(), &mut span);
                        break;
                    }
                }
                continue;
            }
            let line_at = c
                .line
                .as_ref()
                .and_then(|p| line[at..].find(p.as_str()).map(|i| (at + i, p.len())));
            let block_at = c
                .block
                .as_ref()
                .and_then(|(o, _)| line[at..].find(o.as_str()).map(|i| (at + i, o.len())));
            match (line_at, block_at) {
                (Some((l, n)), b) if b.is_none_or(|(b, _)| l < b) => {
                    add(l + n..line.len(), &mut span);
                    break;
                }
                (_, Some((b, n))) => {
                    in_block = true;
                    at = b + n;
                }
                _ => break,
            }
        }
        out.push(span);
    }
    out
}

/// The TODO items in `text`.
pub fn items(text: &str, c: &Comments) -> Vec<Item> {
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = comment_spans(text, c);
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(span) = spans[i].clone() else {
            i += 1;
            continue;
        };
        let comment = &lines[i][span.clone()];
        let Some(k) = keyword(comment) else {
            i += 1;
            continue;
        };
        let start = span.start + k;
        let mut end = span.end;
        // A block comment's end isn't the item's.
        let mut first = lines[i][start..end].trim_end().to_string();
        if let Some((_, close)) = &c.block
            && let Some(cut) = first.strip_suffix(close.as_str())
        {
            first = cut.trim_end().to_string();
        }
        end = start + first.len();
        let mut words = vec![first];
        // Lines under it, in comments, indented past where it starts.
        let col = lines[i][..start].chars().count();
        let mut last = i;
        while let Some(Some(next)) = spans.get(last + 1) {
            let body = &lines[last + 1][next.clone()];
            let indent = body.len() - body.trim_start().len();
            let at = lines[last + 1][..next.start + indent].chars().count();
            if body.trim().is_empty() || at <= col || keyword(body).is_some() {
                break;
            }
            words.push(body.trim().to_string());
            last += 1;
        }
        out.push(Item {
            line: i,
            range: start..end,
            text: words.join(" "),
            last,
        });
        i = last + 1;
    }
    out
}

/// An item's words, spaces made one (`getTodoPartText`).
fn words(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the commit check found in one file: items added or edited, and
/// items in changed lines that were there before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    pub added: Vec<Item>,
    pub in_changed: Vec<Item>,
}

/// Sort `new`'s items against `old` (`None`: a new file).
pub fn sort(old: Option<&str>, new: &str, c: &Comments) -> Sorted {
    let now = items(new, c);
    let Some(old) = old else {
        return Sorted {
            added: now,
            in_changed: Vec::new(),
        };
    };
    let before = items(old, c);
    let mut out = Sorted::default();
    for ch in oxide_git::line_changes(old, new) {
        if ch.new.is_empty() {
            continue;
        }
        // The line before each side too, as IntelliJ's convertors take.
        let new_lines = ch.new.start.saturating_sub(1)..ch.new.end;
        let old_lines = ch.old.start.saturating_sub(1)..ch.old.end.max(ch.old.start);
        let old_texts: Vec<String> = before
            .iter()
            .filter(|t| {
                t.line <= old_lines.end.saturating_sub(1).max(old_lines.start)
                    && t.last >= old_lines.start
            })
            .map(|t| words(&t.text))
            .collect();
        for t in &now {
            let meets = t.line < new_lines.end && t.last >= new_lines.start;
            if !meets || out.added.contains(t) || out.in_changed.contains(t) {
                continue;
            }
            if !old_texts.contains(&words(&t.text)) {
                out.added.push(t.clone());
            } else if t.last >= ch.new.start {
                out.in_changed.push(t.clone());
            }
        }
    }
    out.in_changed.retain(|t| !out.added.contains(t));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust() -> Comments {
        Comments {
            line: Some("//".into()),
            block: Some(("/*".into(), "*/".into())),
            plain: false,
        }
    }

    #[test]
    fn items_are_in_comments_only() {
        let text = "let todo = 1; // TODO: tidy\n/* fixme later */\nlet s = \"todo\";\n// todos aren't\n// FIXME one\n//   and two\n// done";
        let found: Vec<(usize, String, usize)> = items(text, &rust())
            .into_iter()
            .map(|i| (i.line, i.text, i.last))
            .collect();
        assert_eq!(
            found,
            [
                (0, "TODO: tidy".to_string(), 0),
                (1, "fixme later".to_string(), 1),
                (4, "FIXME one and two".to_string(), 5),
            ]
        );
        let plain = Comments {
            plain: true,
            ..Default::default()
        };
        assert_eq!(items("a\ntodo b", &plain)[0].text, "todo b");
    }

    #[test]
    fn the_commit_sorts_added_from_changed() {
        let c = rust();
        // A new file: everything is added.
        let s = sort(None, "// TODO a\n", &c);
        assert_eq!(s.added.len(), 1);
        // An edited item, an untouched one, and one beside a change.
        let old = "fn a() {}\n// TODO keep\nfn b() {}\n// TODO old words\nfn c() {}\n";
        let new = "fn a() {}\n// TODO keep\nfn b() { 1 }\n// TODO new words\nfn c() {}\n// TODO brand new\n";
        let s = sort(Some(old), new, &c);
        let added: Vec<&str> = s.added.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(added, ["TODO new words", "TODO brand new"]);
        assert!(s.in_changed.is_empty());
        // The same item, its line changed around it: in changed fragments.
        let old = "// TODO same\nlet x = 1;\n";
        let new = "// TODO same\nlet x = 2;\n";
        let s = sort(Some(old), new, &c);
        assert!(s.added.is_empty());
        assert!(s.in_changed.is_empty(), "the TODO's own line didn't change");
        let old = "let x = 1; // TODO same\n";
        let new = "let x = 2; // TODO same\n";
        let s = sort(Some(old), new, &c);
        assert_eq!(s.in_changed.len(), 1);
    }
}
