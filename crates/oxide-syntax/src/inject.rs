//! Language injections (D-080): regions of a document written in another
//! language (Markdown in doc comments, code inside macros, a fenced code
//! block in Markdown), found by a grammar's standard `injections.scm` and
//! parsed as **layers**, each with its own tree over just those bytes
//! (tree-sitter's included ranges).
//!
//! - **Query conventions** (tree-sitter's): `@injection.content`,
//!   `@injection.language` or `(#set! injection.language "…")`,
//!   `injection.include-children` and `injection.combined`.
//! - **Combined** injections join the matches of a pattern into one
//!   document per run of adjacent rows (one doc comment block, not every
//!   doc comment in the file).
//! - **Nesting:** layers are searched for injections too (Markdown →
//!   inline Markdown, a fenced code block → its language), up to
//!   [`MAX_DEPTH`]; a nested layer only covers bytes its parent covers.
//! - **Reuse:** after an edit, every layer is matched again (one query per
//!   layer), but only layers that touch an edited range are re-parsed;
//!   the others keep their (shifted) trees.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;

use ropey::Rope;
use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, Node, Parser, Point, Query, QueryCursor, Tree};

use crate::Grammar;

/// How deep injections nest (Rust → Markdown → inline Markdown → …).
pub const MAX_DEPTH: u8 = 4;

/// A grammar's injection query, with its per-pattern settings.
pub(crate) struct InjectionQuery {
    query: Query,
    content: Option<u32>,
    language: Option<u32>,
    patterns: Vec<PatternSettings>,
}

struct PatternSettings {
    language: Option<String>,
    combined: bool,
    include_children: bool,
    /// Helix's extension: exclude only named children (keeps anonymous
    /// tokens such as Markdown's emphasis delimiters).
    include_unnamed_children: bool,
}

impl InjectionQuery {
    pub(crate) fn new(grammar: &Grammar, source: &str) -> Result<Self, String> {
        let query = Query::new(&grammar.language, source)
            .map_err(|e| format!("{} injections query: {e}", grammar.name))?;
        let names = query.capture_names();
        let index = |name: &str| names.iter().position(|n| *n == name).map(|i| i as u32);
        let (content, language) = (index("injection.content"), index("injection.language"));
        let patterns = (0..query.pattern_count())
            .map(|i| {
                let mut s = PatternSettings {
                    language: None,
                    combined: false,
                    include_children: false,
                    include_unnamed_children: false,
                };
                for p in query.property_settings(i) {
                    match &*p.key {
                        "injection.language" => s.language = p.value.as_deref().map(str::to_string),
                        "injection.combined" => s.combined = true,
                        "injection.include-children" => s.include_children = true,
                        "injection.include-unnamed-children" => s.include_unnamed_children = true,
                        _ => {}
                    }
                }
                s
            })
            .collect();
        Ok(Self {
            query,
            content,
            language,
            patterns,
        })
    }
}

/// Finds grammars by injection language name (`rust`, `markdown`, a fenced
/// code block's info string). Supplied by the caller: grammars come from
/// Language Profiles.
#[derive(Clone)]
pub struct Languages(Arc<FindGrammar>);

type FindGrammar = dyn Fn(&str) -> Option<Arc<Grammar>> + Send + Sync;

/// A layer waiting to be searched for injections: grammar, tree, the
/// ranges it covers (`None`: the whole document) and depth.
type Pending = (Arc<Grammar>, Tree, Option<Vec<tree_sitter::Range>>, u8);

impl Languages {
    pub fn new(find: impl Fn(&str) -> Option<Arc<Grammar>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(find))
    }

    /// No other languages (a grammar can still inject itself).
    pub fn none() -> Self {
        Self::new(|_| None)
    }

    pub fn get(&self, name: &str) -> Option<Arc<Grammar>> {
        (self.0)(name)
    }
}

impl Default for Languages {
    fn default() -> Self {
        Self::none()
    }
}

/// One injected region: its grammar, nesting depth (1 = injected into the
/// document's own language), the ranges it covers (in the current text)
/// and its tree.
///
/// An edit before a layer only moves it, and a big file has thousands of
/// layers below any edit, so moves are kept lazy: the tree stays in its
/// own coordinates (`tree_start` is where `ranges[0]` starts in them) and
/// highlighting maps through the difference. Edits inside a layer, and
/// re-parses, first apply the pending move as one edit ([`Self::settle`]).
#[derive(Clone)]
pub struct Injection {
    pub grammar: Arc<Grammar>,
    pub depth: u8,
    pub ranges: Vec<tree_sitter::Range>,
    pub(crate) tree: Tree,
    /// `ranges[0]`'s start in the tree's coordinates.
    pub(crate) tree_start: (usize, Point),
}

impl Injection {
    pub(crate) fn new(
        grammar: Arc<Grammar>,
        depth: u8,
        ranges: Vec<tree_sitter::Range>,
        tree: Tree,
    ) -> Self {
        let tree_start = (ranges[0].start_byte, ranges[0].start_point);
        Self {
            grammar,
            depth,
            ranges,
            tree,
            tree_start,
        }
    }

    /// From the first range's start to the last one's end.
    pub fn span(&self) -> Range<usize> {
        self.ranges[0].start_byte..self.ranges[self.ranges.len() - 1].end_byte
    }

    /// Current position minus the tree's: add to tree byte offsets.
    pub(crate) fn delta(&self) -> isize {
        self.ranges[0].start_byte as isize - self.tree_start.0 as isize
    }

    /// Bring the tree to current coordinates.
    pub(crate) fn settle(&mut self) {
        let (old, old_point) = self.tree_start;
        let (new, new_point) = (self.ranges[0].start_byte, self.ranges[0].start_point);
        if old == new && old_point == new_point {
            return;
        }
        // Text before the layer grew or shrank: an insertion or deletion
        // just before its start moves everything in it alike.
        let (start_byte, start_position) = if new < old {
            (new, new_point)
        } else {
            (old, old_point)
        };
        self.tree.edit(&InputEdit {
            start_byte,
            old_end_byte: old,
            new_end_byte: new,
            start_position,
            old_end_position: old_point,
            new_end_position: new_point,
        });
        self.tree_start = (new, new_point);
    }

    /// Keep the layer aligned with an edit.
    pub(crate) fn edit(&mut self, e: &InputEdit) {
        let span = self.span();
        if span.end < e.start_byte {
            return; // wholly before the edit: nothing moves
        }
        let inside = span.start < e.old_end_byte;
        if inside {
            self.settle();
            self.tree.edit(e);
        }
        for r in &mut self.ranges {
            (r.start_byte, r.start_point) = shift_at(r.start_byte, r.start_point, e, false);
            (r.end_byte, r.end_point) = shift_at(r.end_byte, r.end_point, e, true);
        }
        if inside {
            self.tree_start = (self.ranges[0].start_byte, self.ranges[0].start_point);
        }
    }
}

/// [`shift`] for a byte and its point (tree-sitter's rule: on the edit's
/// last row, columns move with it; below it, only rows).
fn shift_at(b: usize, p: Point, e: &InputEdit, end: bool) -> (usize, Point) {
    let nb = shift(b, e, end);
    let np = if b < e.start_byte || (b == e.start_byte && !end) {
        p
    } else if b >= e.old_end_byte {
        if p.row == e.old_end_position.row {
            Point {
                row: e.new_end_position.row,
                column: p.column - e.old_end_position.column + e.new_end_position.column,
            }
        } else {
            Point {
                row: p.row - e.old_end_position.row + e.new_end_position.row,
                column: p.column,
            }
        }
    } else if end {
        e.new_end_position
    } else {
        e.start_position
    };
    (nb, np)
}

/// Where byte offset `b` moves to after edit `e`. Offsets inside the
/// replaced text go to its start (or, for `end`, its new end).
pub(crate) fn shift(b: usize, e: &InputEdit, end: bool) -> usize {
    if b < e.start_byte || (b == e.start_byte && !end) {
        b
    } else if b >= e.old_end_byte {
        b - e.old_end_byte + e.new_end_byte
    } else if end {
        e.new_end_byte
    } else {
        e.start_byte
    }
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start <= b.end && b.start <= a.end
}

/// A node's ranges: the whole node, or (without `include-children`) the
/// gaps between its children (only its named children with
/// `include-unnamed-children`).
fn node_ranges(node: Node, settings: &PatternSettings) -> Vec<tree_sitter::Range> {
    if settings.include_children || node.child_count() == 0 {
        return vec![node.range()];
    }
    let mut out = Vec::new();
    let mut start = (node.start_byte(), node.start_position());
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if settings.include_unnamed_children && !child.is_named() {
            continue;
        }
        if child.start_byte() > start.0 {
            out.push(tree_sitter::Range {
                start_byte: start.0,
                end_byte: child.start_byte(),
                start_point: start.1,
                end_point: child.start_position(),
            });
        }
        start = (child.end_byte(), child.end_position());
    }
    if node.end_byte() > start.0 {
        out.push(tree_sitter::Range {
            start_byte: start.0,
            end_byte: node.end_byte(),
            start_point: start.1,
            end_point: node.end_position(),
        });
    }
    out
}

/// The parts of `ranges` inside `parent` (both sorted, non-overlapping).
fn intersect(
    ranges: &[tree_sitter::Range],
    parent: &[tree_sitter::Range],
) -> Vec<tree_sitter::Range> {
    let mut out = Vec::new();
    for r in ranges {
        for p in parent {
            if p.end_byte <= r.start_byte || p.start_byte >= r.end_byte {
                continue;
            }
            let (start_byte, start_point) = if p.start_byte > r.start_byte {
                (p.start_byte, p.start_point)
            } else {
                (r.start_byte, r.start_point)
            };
            let (end_byte, end_point) = if p.end_byte < r.end_byte {
                (p.end_byte, p.end_point)
            } else {
                (r.end_byte, r.end_point)
            };
            out.push(tree_sitter::Range {
                start_byte,
                end_byte,
                start_point,
                end_point,
            });
        }
    }
    out
}

/// The injections `tree` (in `grammar`, covering `parent` if nested,
/// searched within `region` bytes) asks for: (language name, ranges).
fn find(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    parent: Option<&[tree_sitter::Range]>,
    region: Range<usize>,
) -> Vec<(String, Vec<tree_sitter::Range>)> {
    let Some(inj) = &grammar.injections else {
        return Vec::new();
    };
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(region);
    let text = |node: Node| {
        crate::slice(rope, node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut out = Vec::new();
    // Combined patterns: (pattern, language) → their ranges.
    let mut combined: Vec<((usize, String), Vec<tree_sitter::Range>)> = Vec::new();
    let mut matches = cursor.matches(&inj.query, tree.root_node(), text);
    while let Some(m) = matches.next() {
        let settings = &inj.patterns[m.pattern_index];
        let mut language = settings.language.clone();
        let mut contents = Vec::new();
        for c in m.captures() {
            if Some(c.index) == inj.language {
                language = Some(crate::slice(rope, c.node.byte_range()).to_string());
            } else if Some(c.index) == inj.content {
                contents.push(c.node);
            }
        }
        let Some(language) = language.map(|l| l.trim().to_lowercase()) else {
            continue;
        };
        for node in contents {
            let mut ranges = node_ranges(node, settings);
            if let Some(p) = parent {
                ranges = intersect(&ranges, p);
            }
            if ranges.is_empty() {
                continue;
            }
            if settings.combined {
                let key = (m.pattern_index, language.clone());
                match combined.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, all)) => all.extend(ranges),
                    None => combined.push((key, ranges)),
                }
            } else {
                out.push((language.clone(), ranges));
            }
        }
    }
    // One document per run of adjacent rows.
    for ((_, language), mut ranges) in combined {
        ranges.sort_by_key(|r| r.start_byte);
        let mut run: Vec<tree_sitter::Range> = Vec::new();
        for r in ranges {
            if let Some(last) = run.last()
                && r.start_point.row > last.end_point.row + 1
            {
                out.push((language.clone(), std::mem::take(&mut run)));
            }
            run.push(r);
        }
        if !run.is_empty() {
            out.push((language, run));
        }
    }
    out
}

/// What an edit touched: the edited byte ranges and the host's changed
/// ranges (`Tree::changed_ranges`), in the new text.
pub(crate) struct Touched<'a> {
    pub dirty: &'a [Range<usize>],
    pub changed: &'a [Range<usize>],
}

/// The part of the document to re-match after an edit: the top-level
/// nodes the edit touched, a row either side (a new `///` line joins its
/// block), and every old layer overlapping that. Merged and sorted.
fn region(tree: &Tree, rope: &Rope, touched: &Touched, old: &[Injection]) -> Vec<Range<usize>> {
    let root = tree.root_node();
    let mut cursor = root.walk();
    let tops: Vec<Range<usize>> = root.children(&mut cursor).map(|n| n.byte_range()).collect();
    let len = rope.len_bytes();
    let mut out: Vec<Range<usize>> = touched
        .dirty
        .iter()
        .chain(touched.changed)
        .map(|r| {
            let (mut a, mut b) = (r.start.min(len), r.end.min(len));
            // Grow to the top-level nodes containing either end.
            let i = tops.partition_point(|t| t.end < a);
            if let Some(t) = tops.get(i).filter(|t| t.start <= a) {
                a = t.start;
            }
            let j = tops.partition_point(|t| t.end < b);
            if let Some(t) = tops.get(j).filter(|t| t.start <= b) {
                b = b.max(t.end);
            }
            let first = rope.byte_to_line(a).saturating_sub(1);
            let last = (rope.byte_to_line(b) + 2).min(rope.len_lines());
            let end = if last >= rope.len_lines() {
                len
            } else {
                rope.line_to_byte(last)
            };
            rope.line_to_byte(first)..end
        })
        .collect();
    // Take in every old layer that touches the region, whole.
    for i in old.iter().filter(|i| i.depth == 1) {
        let span = i.span();
        if let Some(r) = out.iter_mut().find(|r| overlaps(r, &span)) {
            *r = r.start.min(span.start)..r.end.max(span.end);
        }
    }
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(m) if r.start <= m.end => m.end = m.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// Re-match and re-parse the injections of `host`'s `tree`. `old` are the
/// previous layers (already shifted through the edits); `touched` says what
/// the edits changed (`None`: everything). Layers outside the touched
/// region are kept as they are; inside it, layers whose text didn't change
/// keep their trees (and their own injections). Also returns the spans of
/// the layers it parsed, whose rows may look different. With a
/// `deadline`, `None` once it passes (the layers are then incomplete).
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    host: &Arc<Grammar>,
    tree: &Tree,
    rope: &Rope,
    languages: &Languages,
    parsers: &mut HashMap<&'static str, Parser>,
    old: Vec<Injection>,
    touched: Option<&Touched>,
    deadline: Option<std::time::Instant>,
) -> Option<(Vec<Injection>, Vec<Range<usize>>)> {
    let mut parsed = Vec::new();
    let regions = match touched {
        Some(t) => region(tree, rope, t, &old),
        None => vec![Range {
            start: 0,
            end: rope.len_bytes(),
        }],
    };
    let inside = |span: &Range<usize>| regions.iter().any(|r| overlaps(r, span));
    let (redo, mut out): (Vec<Injection>, Vec<Injection>) =
        old.into_iter().partition(|i| inside(&i.span()));
    let mut redo: Vec<Option<Injection>> = redo.into_iter().map(Some).collect();
    let index: HashMap<(usize, u8, usize), usize> = redo
        .iter()
        .enumerate()
        .map(|(n, i)| {
            let i = i.as_ref().unwrap();
            (
                (
                    Arc::as_ptr(&i.grammar) as usize,
                    i.depth,
                    i.ranges[0].start_byte,
                ),
                n,
            )
        })
        .collect();
    let dirty = touched.map_or(&[][..], |t| t.dirty);
    let mut queue: VecDeque<Pending> = VecDeque::new();
    queue.push_back((host.clone(), tree.clone(), None, 0));
    while let Some((grammar, tree, parent, depth)) = queue.pop_front() {
        if depth >= MAX_DEPTH {
            continue;
        }
        let found: Vec<_> = match &parent {
            None => regions
                .iter()
                .flat_map(|r| {
                    find(&grammar, &tree, rope, None, r.clone())
                        .into_iter()
                        // Only layers starting in the region: the rest
                        // were kept.
                        .filter(|(_, ranges)| {
                            let s = ranges[0].start_byte;
                            s >= r.start && s < r.end.max(r.start + 1)
                        })
                })
                .collect(),
            Some(p) => {
                let span = p[0].start_byte..p[p.len() - 1].end_byte;
                find(&grammar, &tree, rope, Some(p), span)
            }
        };
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return None;
        }
        for (language, ranges) in found {
            let resolved = if host.name.eq_ignore_ascii_case(&language) {
                Some(host.clone())
            } else {
                languages.get(&language)
            };
            let Some(g) = resolved else { continue };
            let depth = depth + 1;
            let key = (Arc::as_ptr(&g) as usize, depth, ranges[0].start_byte);
            let span = ranges[0].start_byte..ranges[ranges.len() - 1].end_byte;
            let previous = index.get(&key).and_then(|&n| redo[n].take());
            let same_ranges = previous.as_ref().is_some_and(|p| {
                p.ranges.len() == ranges.len()
                    && p.ranges
                        .iter()
                        .zip(&ranges)
                        .all(|(a, b)| a.start_byte == b.start_byte && a.end_byte == b.end_byte)
            });
            let clean =
                touched.is_some() && same_ranges && !dirty.iter().any(|d| overlaps(d, &span));
            match previous {
                Some(p) if clean => {
                    // Unchanged: keep it and everything injected into it.
                    for slot in redo.iter_mut() {
                        if slot.as_ref().is_some_and(|i| {
                            i.depth > depth && {
                                let s = i.span();
                                s.start >= span.start && s.end <= span.end
                            }
                        }) {
                            out.push(slot.take().unwrap());
                        }
                    }
                    // The match's ranges are exact; the tree stays lazy.
                    out.push(Injection { ranges, ..p });
                }
                previous => {
                    if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                        return None;
                    }
                    let parser = parsers.entry(g.name).or_insert_with(|| {
                        let mut p = Parser::new();
                        p.set_language(&g.language)
                            .expect("grammar matches the tree-sitter runtime");
                        p
                    });
                    if parser.set_included_ranges(&ranges).is_err() {
                        continue;
                    }
                    let previous = previous.map(|mut p| {
                        p.settle();
                        p
                    });
                    let base = previous.as_ref().map(|p| &p.tree);
                    let Some(tree) = crate::parse(parser, rope, base) else {
                        continue;
                    };
                    queue.push_back((g.clone(), tree.clone(), Some(ranges.clone()), depth));
                    parsed.push(span);
                    out.push(Injection::new(g, depth, ranges, tree));
                }
            }
        }
    }
    out.sort_by_key(|i| (i.depth, i.ranges[0].start_byte));
    Some((out, parsed))
}

/// Edited byte ranges in the final text, for `changes` applied in order.
pub(crate) fn dirty_ranges(edits: &[InputEdit]) -> Vec<Range<usize>> {
    let mut dirty: Vec<Range<usize>> = Vec::new();
    for e in edits {
        for d in &mut dirty {
            *d = shift(d.start, e, false)..shift(d.end, e, true);
        }
        dirty.push(e.start_byte..e.new_end_byte);
    }
    dirty
}
