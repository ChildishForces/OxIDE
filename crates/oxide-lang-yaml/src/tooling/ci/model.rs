//! A YAML file's structure, enough for CI files (S24): each mapping key
//! and sequence item, with its indent, its line, its value (a scalar on
//! the same line) and where they are, nested by indentation. Block
//! scalars (`run: |`) are skipped. Not a YAML parser: anchors, flow
//! mappings and multi-line plain scalars aren't modelled (CI files rarely
//! put their structure in them).

use std::ops::Range;

/// A key (`name: value`) or a sequence item (`- value`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// The key, unquoted (`None` for an item).
    pub key: Option<String>,
    pub key_range: Range<usize>,
    /// The scalar after it on its line, trimmed and unquoted, and its
    /// range (empty when there's none).
    pub value: String,
    pub value_range: Range<usize>,
    /// Its column, and its line (0-based).
    pub indent: usize,
    pub line: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// The file's nodes; `nodes[0]` is the root.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub nodes: Vec<Node>,
}

/// Whether `s` is a plain key: letters, digits, `_ - . / $`.
fn plain_key(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '$'))
}

/// `key: rest` at the start of `s`: the key's length and where its value
/// starts (after `: `), if it's one.
fn split_key(s: &str) -> Option<(String, usize, usize)> {
    let (key, len) = if let Some(q) = s.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let end = s[1..].find(q)? + 1;
        (s[1..end].to_string(), end + 1)
    } else {
        let colon = s.find(':')?;
        let k = &s[..colon];
        if !plain_key(k) {
            return None;
        }
        (k.to_string(), colon)
    };
    let rest = &s[len..];
    let after = rest.strip_prefix(':')?;
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    Some((key, len, len + 1))
}

/// A value's text: comments dropped, trimmed, unquoted; and its range
/// within `s` (offset by `at`).
fn scalar(s: &str, at: usize) -> (String, Range<usize>) {
    let mut end = s.len();
    // ` #` starts a comment (not inside quotes: good enough).
    if let Some(i) = s.find(" #") {
        end = i;
    }
    let raw = &s[..end];
    let start = raw.len() - raw.trim_start().len();
    let t = raw.trim();
    let (text, off) = match t.chars().next() {
        Some(q @ ('"' | '\'')) if t.len() >= 2 && t.ends_with(q) => (&t[1..t.len() - 1], 1),
        _ => (t, 0),
    };
    let from = at + start + off;
    (text.to_string(), from..from + text.len())
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        let mut nodes = vec![Node {
            indent: 0,
            ..Default::default()
        }];
        // The open nodes, innermost last: (node, indent).
        let mut stack: Vec<usize> = vec![0];
        let mut block: Option<usize> = None;
        let mut at = 0;
        for (line_no, raw) in text.split_inclusive('\n').enumerate() {
            let line = raw.trim_end_matches(['\n', '\r']);
            let start = at;
            at += raw.len();
            let indent = line.len() - line.trim_start().len();
            let body = line.trim_start();
            // A block scalar's lines (more indented than its key).
            if let Some(b) = block {
                if body.is_empty() || indent > b {
                    continue;
                }
                block = None;
            }
            if body.is_empty() || body.starts_with('#') || body == "---" || body == "..." {
                continue;
            }
            // `- ` items, then a key in the item (`- id: x`).
            let mut col = indent;
            let mut rest = body;
            let mut item_of = None;
            if rest == "-" || rest.starts_with("- ") {
                while stack.len() > 1 {
                    let top = &nodes[*stack.last().unwrap()];
                    if top.indent > col || (top.indent == col && top.key.is_none()) {
                        stack.pop();
                    } else {
                        break;
                    }
                }
                let parent = *stack.last().unwrap();
                let after = rest[1..].trim_start();
                let gap = rest.len() - after.len();
                let id = nodes.len();
                let (value, value_range) = if split_key(after).is_some() {
                    (String::new(), 0..0)
                } else {
                    scalar(after, start + col + gap)
                };
                nodes.push(Node {
                    key: None,
                    key_range: start + col..start + col + 1,
                    value,
                    value_range,
                    indent: col,
                    line: line_no,
                    parent: Some(parent),
                    children: Vec::new(),
                });
                nodes[parent].children.push(id);
                stack.push(id);
                item_of = Some(id);
                col += gap;
                rest = after;
                if rest.is_empty() || split_key(rest).is_none() {
                    continue;
                }
            }
            let Some((key, key_len, value_at)) = split_key(rest) else {
                continue;
            };
            if item_of.is_none() {
                while stack.len() > 1 && nodes[*stack.last().unwrap()].indent >= col {
                    stack.pop();
                }
            }
            let parent = *stack.last().unwrap();
            let (value, value_range) = scalar(&rest[value_at..], start + col + value_at);
            let id = nodes.len();
            let quoted = usize::from(rest.starts_with(['"', '\'']));
            nodes.push(Node {
                key: Some(key),
                key_range: start + col + quoted..start + col + key_len - quoted,
                value: value.clone(),
                value_range,
                indent: col,
                line: line_no,
                parent: Some(parent),
                children: Vec::new(),
            });
            nodes[parent].children.push(id);
            stack.push(id);
            if value.starts_with('|') || value.starts_with('>') {
                block = Some(col);
            }
        }
        Doc { nodes }
    }

    /// `n`'s child keyed `key`.
    pub fn child(&self, n: usize, key: &str) -> Option<usize> {
        self.nodes[n]
            .children
            .iter()
            .copied()
            .find(|c| self.nodes[*c].key.as_deref() == Some(key))
    }

    /// The node at `path` of keys from the root.
    pub fn at(&self, path: &[&str]) -> Option<usize> {
        path.iter().try_fold(0, |n, k| self.child(n, k))
    }

    /// `n`'s children's keys.
    pub fn keys(&self, n: usize) -> Vec<&str> {
        self.nodes[n]
            .children
            .iter()
            .filter_map(|c| self.nodes[*c].key.as_deref())
            .collect()
    }

    /// A list's entries, with their ranges: `n`'s items' scalars, or its
    /// own value as a scalar or a flow list (`[a, b]`).
    pub fn list(&self, n: usize) -> Vec<(String, Range<usize>)> {
        let node = &self.nodes[n];
        if !node.value.is_empty() {
            let v = &node.value;
            let r = node.value_range.clone();
            if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let mut out = Vec::new();
                let mut at = r.start + 1;
                for part in inner.split(',') {
                    let (t, rr) = scalar(part, at);
                    if !t.is_empty() {
                        out.push((t, rr));
                    }
                    at += part.len() + 1;
                }
                return out;
            }
            return vec![(v.clone(), r)];
        }
        node.children
            .iter()
            .filter(|c| self.nodes[**c].key.is_none() && !self.nodes[**c].value.is_empty())
            .map(|c| {
                (
                    self.nodes[*c].value.clone(),
                    self.nodes[*c].value_range.clone(),
                )
            })
            .collect()
    }

    /// The nodes from the root to the innermost one on or above `line`
    /// whose block holds column `col` (outermost first, the root left
    /// out): where the caret is.
    pub fn path_at(&self, text: &str, offset: usize) -> Vec<usize> {
        let line = text[..offset.min(text.len())].matches('\n').count();
        let line_start = text[..offset.min(text.len())]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        let col = offset - line_start;
        // The last node starting on or before the line that the caret's
        // column sits inside (deeper than its indent, or on its line).
        let mut best = None;
        for (i, n) in self.nodes.iter().enumerate().skip(1) {
            if n.line > line {
                break;
            }
            if n.line == line || col > n.indent {
                best = Some(i);
            }
        }
        // Up from there, keeping the ancestors whose indent is left of
        // the caret (or on its line).
        let mut out = Vec::new();
        let mut cur = best;
        while let Some(i) = cur {
            if i == 0 {
                break;
            }
            let n = &self.nodes[i];
            if n.line == line || col > n.indent {
                out.push(i);
            }
            cur = n.parent;
        }
        out.reverse();
        out
    }

    /// The keys along a path (items as `-`).
    pub fn keys_of(&self, path: &[usize]) -> Vec<&str> {
        path.iter()
            .map(|i| self.nodes[*i].key.as_deref().unwrap_or("-"))
            .collect()
    }
}

/// The 0-based line and column of byte `at` in `text`.
pub fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at.min(text.len())];
    let line = before.matches('\n').count();
    let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1);
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WF: &str = "name: CI
on:
  push:
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - id: ver
        run: |
          echo a: b
          echo \"x\"
  test:
    needs: [build, lint]
    steps:
      - run: echo ${{ steps.ver.outputs.v }}
  lint:
    needs:
      - build
";

    #[test]
    fn structure() {
        let d = Doc::parse(WF);
        let jobs = d.at(&["jobs"]).unwrap();
        assert_eq!(d.keys(jobs), ["build", "test", "lint"]);
        let steps = d.at(&["jobs", "build", "steps"]).unwrap();
        let items: Vec<usize> = d.nodes[steps].children.clone();
        assert_eq!(items.len(), 2);
        assert_eq!(d.nodes[d.child(items[1], "id").unwrap()].value, "ver");
        assert_eq!(
            d.keys(items[1]),
            ["id", "run"],
            "the block scalar's lines skipped"
        );
        let needs = d.at(&["jobs", "test", "needs"]).unwrap();
        let list = d.list(needs);
        assert_eq!(
            list.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["build", "lint"]
        );
        assert_eq!(&WF[list[1].1.clone()], "lint");
        let lneeds = d.at(&["jobs", "lint", "needs"]).unwrap();
        assert_eq!(d.list(lneeds)[0].0, "build");
        // The caret in `lint`'s needs list.
        let at = WF.rfind("build").unwrap() + 2;
        let path = d.path_at(WF, at);
        assert_eq!(d.keys_of(&path), ["jobs", "lint", "needs", "-"]);
        let k = WF.find("build:").unwrap();
        assert_eq!(
            &WF[d.nodes[d.child(jobs, "build").unwrap()].key_range.clone()],
            "build"
        );
        assert_eq!(line_col(WF, k), (4, 2));
    }
}
