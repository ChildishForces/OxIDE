//! The syntax layer (ADR 0005, D-072, D-077): tree-sitter parse trees per
//! document, kept up to date incrementally from the buffer's change log,
//! and highlight spans from a grammar's standard `highlights.scm` query.
//!
//! Generic: grammars and queries come from Language Profiles. Spans carry
//! **capture names** (`keyword`, `function.method`, `string`, …), the
//! tree-sitter convention; the workbench's theme turns them into colours.

mod service;

use std::ops::Range;
use std::sync::Arc;

pub use ropey::Rope;
pub use service::{DocId, DocSyntax, Parsed, SyntaxService};

use oxide_text::TextChange;
use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, Language, Node, Parser, Point, Query, QueryCursor, Tree};

/// A language's grammar and highlight query.
pub struct Grammar {
    pub name: &'static str,
    language: Language,
    highlights: Query,
}

impl Grammar {
    /// `highlights` is the grammar's `highlights.scm` query source.
    pub fn new(name: &'static str, language: Language, highlights: &str) -> Result<Self, String> {
        let highlights = Query::new(&language, highlights)
            .map_err(|e| format!("{name} highlights query: {e}"))?;
        Ok(Self {
            name,
            language,
            highlights,
        })
    }

    /// Capture names, indexed by [`Span::capture`].
    pub fn capture_names(&self) -> &[&str] {
        self.highlights.capture_names()
    }
}

/// A highlighted range within one line: byte columns and a capture index
/// (see [`Grammar::capture_names`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub bytes: Range<usize>,
    pub capture: u32,
}

/// One document's parse tree.
pub struct SyntaxDoc {
    grammar: Arc<Grammar>,
    parser: Parser,
    pub(crate) tree: Option<Tree>,
}

/// Parse `rope` (reading its chunks in place, without copying the text).
fn parse(parser: &mut Parser, rope: &Rope, old: Option<&Tree>) -> Option<Tree> {
    let len = rope.len_bytes();
    let mut read = |byte: usize, _: Point| -> &[u8] {
        if byte >= len {
            return &[];
        }
        let (chunk, start, _, _) = rope.chunk_at_byte(byte);
        &chunk.as_bytes()[byte - start..]
    };
    parser.parse_with_options(&mut read, old, None)
}

fn point((row, column): (usize, usize)) -> Point {
    Point { row, column }
}

/// The tree-sitter edit for a recorded change.
pub(crate) fn input_edit(c: &TextChange) -> InputEdit {
    let (new_end_byte, new_end_position) = end_of(c.start_byte, c.start_point, &c.text);
    InputEdit {
        start_byte: c.start_byte,
        old_end_byte: c.old_end_byte,
        new_end_byte,
        start_position: point(c.start_point),
        old_end_position: point(c.old_end_point),
        new_end_position,
    }
}

/// Where `text` inserted at `start` ends: (byte, point).
fn end_of(start: usize, start_point: (usize, usize), text: &str) -> (usize, Point) {
    let rows = text.matches('\n').count();
    let column = match text.rfind('\n') {
        Some(i) => text.len() - i - 1,
        None => start_point.1 + text.len(),
    };
    (
        start + text.len(),
        Point {
            row: start_point.0 + rows,
            column,
        },
    )
}

impl SyntaxDoc {
    pub fn new(grammar: Arc<Grammar>, rope: &Rope) -> Self {
        let mut parser = Parser::new();
        parser
            .set_language(&grammar.language)
            .expect("grammar matches the tree-sitter runtime");
        let tree = parse(&mut parser, rope, None);
        Self {
            grammar,
            parser,
            tree,
        }
    }

    pub fn grammar(&self) -> &Grammar {
        &self.grammar
    }

    /// Wrap a tree parsed elsewhere, for further incremental edits.
    pub fn with_tree(grammar: Arc<Grammar>, tree: Tree) -> Self {
        let mut parser = Parser::new();
        parser
            .set_language(&grammar.language)
            .expect("grammar matches the tree-sitter runtime");
        Self {
            grammar,
            parser,
            tree: Some(tree),
        }
    }

    /// Apply edits (in order, as recorded by the buffer) and re-parse
    /// incrementally. `rope` is the text after all of them. Returns the
    /// rows whose highlighting may have changed.
    pub fn edit(&mut self, changes: &[TextChange], rope: &Rope) -> Range<usize> {
        let Some(tree) = self.tree.as_mut() else {
            self.tree = parse(&mut self.parser, rope, None);
            return 0..rope.len_lines();
        };
        // Rows touched, widened as edits and changed ranges come in.
        let mut edited: Option<Range<usize>> = None;
        let mut widen = |a: usize, b: usize| {
            edited = Some(match edited.take() {
                Some(r) => r.start.min(a)..r.end.max(b),
                None => a..b,
            });
        };
        for c in changes {
            let e = input_edit(c);
            let new_end_position = e.new_end_position;
            tree.edit(&e);
            // Rows touched by this edit, in the latest text (later edits
            // can shift them; widening covers it).
            widen(
                c.start_point.0,
                (new_end_position.row + 1).max(c.old_end_point.0 + 1),
            );
        }
        let old = self.tree.take();
        let new = parse(&mut self.parser, rope, old.as_ref());
        // Structural changes elsewhere (e.g. an opened block comment).
        if let (Some(old), Some(new)) = (&old, &new) {
            for r in old.changed_ranges(new) {
                widen(r.start_point.row, r.end_point.row + 1);
            }
        }
        self.tree = new;
        edited.unwrap_or(0..0)
    }

    /// Highlight spans for `rows` (each row's spans in byte columns,
    /// non-overlapping, sorted). Inner nodes win over outer ones; for the
    /// same node, the earlier pattern in the query wins (tree-sitter's own
    /// highlighter's rule).
    pub fn highlight_lines(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<Span>> {
        match &self.tree {
            Some(tree) => highlight(&self.grammar, tree, rope, rows),
            None => vec![Vec::new(); rows.len()],
        }
    }
}

/// Highlight spans for `rows` of `tree` (see
/// [`SyntaxDoc::highlight_lines`]).
pub(crate) fn highlight(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    rows: Range<usize>,
) -> Vec<Vec<Span>> {
    let rows = rows.start.min(rope.len_lines())..rows.end.min(rope.len_lines());
    let mut out = vec![Vec::new(); rows.len()];
    let start_byte = rope.line_to_byte(rows.start);
    let end_byte = if rows.end >= rope.len_lines() {
        rope.len_bytes()
    } else {
        rope.line_to_byte(rows.end)
    };
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(start_byte..end_byte);
    let text = |node: Node| {
        rope.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut captures = cursor.captures(&grammar.highlights, tree.root_node(), text);
    // (byte range, pattern index, capture)
    let mut found: Vec<(Range<usize>, usize, u32)> = Vec::new();
    while let Some((m, i)) = captures.next() {
        let c = m.captures()[*i];
        found.push((c.node.byte_range(), m.pattern_index, c.index));
    }
    // Paint outer before inner, and later patterns before earlier ones,
    // each overwriting: inner and earlier win.
    found.sort_by_key(|f| std::cmp::Reverse((f.0.len(), f.1)));
    for (row_index, row) in rows.clone().enumerate() {
        let line_start = rope.line_to_byte(row);
        let line = rope.line(row);
        let line_len = line.len_bytes()
            - if line.chars().last() == Some('\n') {
                1
            } else {
                0
            };
        let mut owner: Vec<Option<u32>> = vec![None; line_len];
        for (range, _, capture) in &found {
            let a = range.start.max(line_start);
            let b = range.end.min(line_start + line_len);
            if a >= b {
                continue;
            }
            for slot in &mut owner[a - line_start..b - line_start] {
                *slot = Some(*capture);
            }
        }
        // Runs of the same capture become spans.
        let mut spans = Vec::new();
        let mut i = 0;
        while i < owner.len() {
            let Some(c) = owner[i] else {
                i += 1;
                continue;
            };
            let start = i;
            while i < owner.len() && owner[i] == Some(c) {
                i += 1;
            }
            spans.push(Span {
                bytes: start..i,
                capture: c,
            });
        }
        out[row_index] = spans;
    }
    out
}

#[cfg(test)]
mod tests;
