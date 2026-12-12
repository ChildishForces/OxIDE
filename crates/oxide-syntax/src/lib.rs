//! The syntax layer (ADR 0005, D-072, D-077): tree-sitter parse trees per
//! document, kept up to date incrementally from the buffer's change log,
//! and highlight spans from a grammar's standard `highlights.scm` query.
//!
//! Generic: grammars and queries come from Language Profiles. Spans carry
//! **capture names** (`keyword`, `function.method`, `string`, …), the
//! tree-sitter convention; the workbench's theme turns them into colours.
//!
//! Injected languages (`injections.scm`) are parsed as layers (D-080, see
//! `inject.rs`); highlighting returns one span layer per grammar and depth.

mod inject;
pub mod neovim;
mod wasm;
pub use wasm::{load_wasm_language, parser_for};
mod service;

/// Drop `value` on a background thread: for syntax trees, whose freeing
/// walks every node (D-205). Their subtrees' reference counts are atomic.
pub fn drop_elsewhere<T: Send + 'static>(value: T) {
    type Garbage = Box<dyn Send>;
    static BIN: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Garbage>>> =
        std::sync::OnceLock::new();
    let bin = BIN.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Garbage>();
        // Without the thread the receiver's gone: sends fail, and values
        // drop here instead.
        let _ = std::thread::Builder::new()
            .name("oxide-syntax-drop".into())
            .spawn(move || rx.into_iter().for_each(drop));
        std::sync::Mutex::new(tx)
    });
    let value: Garbage = Box::new(value);
    if let Ok(tx) = bin.lock() {
        // On failure the value comes back in the error and drops here.
        let _ = tx.send(value);
    }
}

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

pub use inject::{Injection, Languages, MAX_DEPTH};
pub use ropey::Rope;
pub use service::{DocId, DocSyntax, Parsed, SyntaxService};
/// The runtime, for a language's own walks over its trees (D-334: Swift's
/// `#Preview`s); languages depend on it through here (D-072).
pub use tree_sitter;

use oxide_text::TextChange;
use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, Language, Node, Parser, Point, Query, QueryCursor, Tree};

/// A symbol node kind, the field that tells its kinds apart, and those
/// kinds ([`Grammar::with_kind_fields`]).
pub type KindField = (&'static str, &'static str, &'static [&'static str]);

/// A language's reading of a symbol node that has no `name` field
/// (D-670): given its node kind, its first named child's kind and its
/// first lines (up to 200 bytes), its label and, optionally, a finer kind
/// (its icon, its children's parent kind); `None` when it isn't a symbol
/// after all (a Markdown section with no heading).
pub type LabelOf =
    fn(kind: &str, first_child: Option<&str>, head: &str) -> Option<(String, Option<&'static str>)>;

/// A language's grammar, highlight query and (optionally) injection query.
pub struct Grammar {
    pub name: &'static str,
    language: Language,
    highlights: Query,
    injections: Option<inject::InjectionQuery>,
    /// Node kinds that open a block worth a sticky header (D-141): a
    /// function, an impl, an `if`… Contributed by the profile.
    scope_kinds: Vec<&'static str>,
    /// More that fold (D-214): kinds that fold on their own (a block
    /// comment), and kinds whose runs on consecutive lines fold together
    /// (line comments, imports).
    fold_kinds: Vec<&'static str>,
    fold_runs: Vec<&'static str>,
    /// Line prefixes of doc comments (`///`), rendered in place (D-215),
    /// and block doc comments' delimiters (`/**`, `*/`; D-216).
    doc_prefixes: Vec<&'static str>,
    doc_blocks: Vec<(&'static str, &'static str)>,
    /// Node kinds that are symbols for breadcrumbs (D-143), each with a
    /// suffix for its label (e.g. `()` after a function's name).
    symbol_kinds: Vec<(&'static str, &'static str)>,
    /// Symbol kinds told apart by a field (D-331): a Swift
    /// `class_declaration`'s `declaration_kind` (`struct`, `enum`, …) is
    /// the symbol's kind.
    kind_fields: Vec<KindField>,
    /// Symbol kinds that aren't symbols inside these scopes (D-331):
    /// Swift's `property_declaration` in a function body is a local.
    locals: (Vec<&'static str>, Vec<&'static str>),
    /// Where a local variable lives (S23, its estimated lifetime): node
    /// kinds that declare one (`let_declaration`, `parameter`), and kinds
    /// whose end ends it (`block`, `function_item`).
    variable_scopes: (Vec<&'static str>, Vec<&'static str>),
    /// Symbols' visibility (D-233): the modifier's node kind, and the
    /// language's reading of it.
    visibility: Option<(&'static str, VisibilityOf)>,
    /// The last pattern that captures a node wins, as in Neovim's queries
    /// (a plugin's, D-378); else the first, tree-sitter's rule.
    last_pattern_wins: bool,
    /// Symbols' labels read by the language (D-670).
    labels: Option<LabelOf>,
    /// Captures that aren't colours (Neovim's `@spell`, `@nospell`,
    /// `@conceal`, and `@_private` ones used only by predicates), by index.
    not_colours: Vec<bool>,
}

/// Who can see a symbol (D-233), as IntelliJ marks it: from anywhere,
/// from somewhere narrower (a package, a crate), or only where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Restricted,
    Private,
}

/// A language's reading of a symbol's visibility: its kind, its parent
/// symbol's kind and label (a method in a trait's `impl`), and its
/// visibility modifier's text (`pub(crate)`), if it has one. `None` where
/// visibility doesn't apply (an `impl` block, an enum variant).
pub type VisibilityOf = fn(
    kind: &str,
    parent_kind: Option<&str>,
    parent_label: Option<&str>,
    modifier: Option<&str>,
) -> Option<Visibility>;

impl Grammar {
    /// `highlights` is the grammar's `highlights.scm` query source.
    pub fn new(name: &'static str, language: Language, highlights: &str) -> Result<Self, String> {
        let highlights = Query::new(&language, highlights)
            .map_err(|e| format!("{name} highlights query: {e}"))?;
        let not_colours = highlights
            .capture_names()
            .iter()
            .map(|n| n.starts_with('_') || ["spell", "nospell", "conceal"].contains(n))
            .collect();
        Ok(Self {
            name,
            language,
            highlights,
            injections: None,
            scope_kinds: Vec::new(),
            fold_kinds: Vec::new(),
            fold_runs: Vec::new(),
            doc_prefixes: Vec::new(),
            doc_blocks: Vec::new(),
            symbol_kinds: Vec::new(),
            kind_fields: Vec::new(),
            locals: (Vec::new(), Vec::new()),
            variable_scopes: (Vec::new(), Vec::new()),
            visibility: None,
            last_pattern_wins: false,
            labels: None,
            not_colours,
        })
    }

    /// The node kinds that are symbols in breadcrumbs (D-143), with a
    /// suffix for each label.
    /// Whether it names symbols (an outline, members in the Project view).
    pub fn has_symbols(&self) -> bool {
        !self.symbol_kinds.is_empty()
    }

    pub fn with_symbols(mut self, kinds: &[(&'static str, &'static str)]) -> Self {
        self.symbol_kinds = kinds.to_vec();
        self
    }

    /// Symbol kinds that one node kind covers (D-331): for each
    /// `(node kind, field, kinds)`, the field's node kind, if among
    /// `kinds`, is the symbol's kind (its icon, its children's parent
    /// kind), e.g. Swift's `class_declaration` with `declaration_kind`
    /// `struct` or `enum`.
    pub fn with_kind_fields(mut self, fields: &[KindField]) -> Self {
        self.kind_fields = fields.to_vec();
        self
    }

    /// Symbols' labels (and finer kinds) read by the language rather than
    /// from a `name` field (D-670): a Markdown section is its heading's
    /// text, and only a section with a heading is a symbol.
    pub fn with_labels(mut self, of: LabelOf) -> Self {
        self.labels = Some(of);
        self
    }

    /// Symbol kinds that are locals, not symbols, inside any of `scopes`
    /// (D-331): a property is a type's member, but a `let` in a function
    /// body isn't in Structure.
    pub fn with_locals(mut self, kinds: &[&'static str], scopes: &[&'static str]) -> Self {
        self.locals = (kinds.to_vec(), scopes.to_vec());
        self
    }

    /// Where local variables live (S23): node kinds whose names declare
    /// one, and kinds whose end is the end of a variable declared inside
    /// them (see [`variable_scope_end`]).
    pub fn with_variable_scopes(
        mut self,
        declarations: &[&'static str],
        scopes: &[&'static str],
    ) -> Self {
        self.variable_scopes = (declarations.to_vec(), scopes.to_vec());
        self
    }

    /// Symbols' visibility (D-233): `modifier` is the node kind of a
    /// visibility modifier among a symbol's children; `of` reads it.
    pub fn with_visibility(mut self, modifier: &'static str, of: VisibilityOf) -> Self {
        self.visibility = Some((modifier, of));
        self
    }

    /// What else folds besides the scope kinds' blocks (D-214): `kinds`
    /// on their own, `runs` when one follows another on the next line.
    pub fn with_folds(mut self, kinds: &[&'static str], runs: &[&'static str]) -> Self {
        self.fold_kinds = kinds.to_vec();
        self.fold_runs = runs.to_vec();
        self
    }

    /// The line prefixes of doc comments, whose Markdown can be rendered
    /// in place (D-215). A prefix followed by its own last character
    /// (`////`) isn't one.
    pub fn with_doc_comments(mut self, prefixes: &[&'static str]) -> Self {
        self.doc_prefixes = prefixes.to_vec();
        self
    }

    /// Block doc comments' opening and closing delimiters (`/**`, `*/`),
    /// rendered in place too (D-216). An opener followed by its own last
    /// character (`/***`) or straight by its closer (`/**/`) isn't one.
    pub fn with_doc_block_comments(mut self, delimiters: &[(&'static str, &'static str)]) -> Self {
        self.doc_blocks = delimiters.to_vec();
        self
    }

    /// The block doc comment starting on line `l` (its first line opens
    /// it): (last line, its Markdown).
    fn doc_block_at(&self, rope: &Rope, l: usize) -> Option<(usize, String)> {
        let first = rope.line(l).to_string();
        let t = first.trim_start();
        let (open, close) = self.doc_blocks.iter().find(|(o, c)| {
            t.strip_prefix(o).is_some_and(|rest| {
                !rest.starts_with(o.chars().last().unwrap_or(' ')) && !rest.starts_with(c)
            })
        })?;
        let n = rope.len_lines();
        let mut md = String::new();
        let mut text = t[open.len()..].to_string();
        let start = l;
        let mut l = l;
        loop {
            let (body, done) = match text.find(close) {
                Some(i) => (text[..i].to_string(), true),
                None => (text.clone(), false),
            };
            let body = body.trim_end_matches(['\n', '\r']);
            // A middle line's leading `*` (and a space) isn't text.
            let body = body.trim_start();
            let body = body
                .strip_prefix('*')
                .map_or(body, |b| b.strip_prefix(' ').unwrap_or(b));
            if !(md.is_empty() && body.trim().is_empty()) {
                md.push_str(body.trim_end());
                md.push('\n');
            }
            if done {
                while md.ends_with("\n\n") {
                    md.pop();
                }
                return Some((l, md));
            }
            l += 1;
            // Unclosed (or absurdly long): not a doc comment to render.
            if l >= n || l - start > 5000 {
                return None;
            }
            text = rope.line(l).to_string();
        }
    }

    /// A line's doc comment text (after its prefix and one space), if it's
    /// a doc comment line.
    fn doc_line<'a>(&self, line: &'a str) -> Option<&'a str> {
        let t = line.trim_start();
        self.doc_prefixes.iter().find_map(|p| {
            let rest = t.strip_prefix(p)?;
            if rest.starts_with(p.chars().last()?) {
                return None;
            }
            let rest = rest.trim_end_matches(['\n', '\r']);
            Some(rest.strip_prefix(' ').unwrap_or(rest))
        })
    }

    /// The doc comments touching `lines` (whole, reaching outside them),
    /// as (first line, last line, their Markdown), in order (D-215).
    pub fn doc_blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize, String)> {
        let n = rope.len_lines();
        if (self.doc_prefixes.is_empty() && self.doc_blocks.is_empty()) || lines.start >= n {
            return Vec::new();
        }
        let is_doc = |l: usize| l < n && self.doc_line(&rope.line(l).to_string()).is_some();
        let mut out = Vec::new();
        let mut l = lines.start;
        // A comment that started above the range.
        while l > 0 && is_doc(l) && is_doc(l - 1) && lines.start - l < 2000 {
            l -= 1;
        }
        if !self.doc_blocks.is_empty() {
            for k in (lines.start.saturating_sub(200)..lines.start).rev() {
                if let Some((last, md)) = self.doc_block_at(rope, k) {
                    if last >= lines.start {
                        out.push((k, last, md));
                        l = l.max(last + 1);
                    }
                    break;
                }
            }
        }
        while l < lines.end.min(n) {
            if let Some((last, md)) = self.doc_block_at(rope, l) {
                out.push((l, last, md));
                l = last + 1;
                continue;
            }
            if !is_doc(l) {
                l += 1;
                continue;
            }
            let first = l;
            let mut md = String::new();
            while let Some(text) = (l < n)
                .then(|| rope.line(l).to_string())
                .and_then(|t| self.doc_line(&t).map(str::to_string))
            {
                md.push_str(&text);
                md.push('\n');
                l += 1;
            }
            out.push((first, l - 1, md));
        }
        out
    }

    /// Let the last pattern that captures a node win, as Neovim's queries
    /// expect (D-378).
    pub fn with_last_pattern_wins(mut self) -> Self {
        self.last_pattern_wins = true;
        self
    }

    /// The node kinds that open blocks for sticky headers (D-141).
    pub fn with_scopes(mut self, kinds: &[&'static str]) -> Self {
        self.scope_kinds = kinds.to_vec();
        self
    }

    /// Add the grammar's `injections.scm` query.
    pub fn with_injections(mut self, source: &str) -> Result<Self, String> {
        self.injections = Some(inject::InjectionQuery::new(&self, source)?);
        Ok(self)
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

/// The spans of one highlight layer: the document's own grammar, or every
/// injection of one grammar at one depth.
#[derive(Clone)]
pub struct Layer {
    pub grammar: Arc<Grammar>,
    pub rows: Vec<Vec<Span>>,
}

/// One document's parse tree and injected layers.
pub struct SyntaxDoc {
    grammar: Arc<Grammar>,
    languages: Languages,
    parser: Parser,
    pub(crate) tree: Option<Tree>,
    pub(crate) injections: Vec<Injection>,
    parsers: HashMap<&'static str, Parser>,
}

/// Parse `rope` (reading its chunks in place, without copying the text).
fn parse(parser: &mut Parser, rope: &Rope, old: Option<&Tree>) -> Option<Tree> {
    parse_until(parser, rope, old, None)
}

/// [`parse`], given up (`None`) once `deadline` passes.
fn parse_until(
    parser: &mut Parser,
    rope: &Rope,
    old: Option<&Tree>,
    deadline: Option<std::time::Instant>,
) -> Option<Tree> {
    let len = rope.len_bytes();
    let mut read = |byte: usize, _: Point| -> &[u8] {
        if byte >= len {
            return &[];
        }
        let (chunk, start, _, _) = rope.chunk_at_byte(byte);
        &chunk.as_bytes()[byte - start..]
    };
    let Some(deadline) = deadline else {
        return parser.parse_with_options(&mut read, old, None);
    };
    let mut check = |_: &tree_sitter::ParseState| {
        if std::time::Instant::now() >= deadline {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let tree = parser.parse_with_options(
        &mut read,
        old,
        Some(tree_sitter::ParseOptions::new().progress_callback(&mut check)),
    );
    if tree.is_none() {
        // Cancelled: the next parse starts afresh.
        parser.reset();
    }
    tree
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

/// Whether `n` is one of the grammar's scopes: of a scope kind, and, if
/// the language reads that kind's symbols' labels, a symbol (D-670: a
/// Markdown section with a heading, not the text before the first one).
fn is_scope(grammar: &Grammar, n: Node, rope: &Rope) -> bool {
    grammar.scope_kinds.contains(&n.kind())
        && (grammar.labels.is_none()
            || symbol_kind(grammar, n.kind()).is_none()
            || labelled(grammar, n, Some(rope)).is_some())
}

/// The last row of `n` with text on it (D-670): not a row it merely ends
/// at the start of (a Markdown section ends where the next heading
/// starts), nor blank rows at its end.
fn text_end_row(n: Node, rope: &Rope) -> usize {
    let (a, e) = (n.start_position().row, n.end_position());
    let mut b = if e.column == 0 && e.row > a {
        e.row - 1
    } else {
        e.row
    };
    while b > a && b < rope.len_lines() && rope.line(b).chars().all(char::is_whitespace) {
        b -= 1;
    }
    b
}

/// The blocks containing `line` that the grammar lists as scopes (D-141),
/// as (first line, last line), outermost first; one-line blocks are left
/// out (they'd never need a header).
pub(crate) fn scopes_at(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    line: usize,
) -> Vec<(usize, usize)> {
    if grammar.scope_kinds.is_empty() || line >= rope.len_lines() {
        return Vec::new();
    }
    // The line's first non-blank byte (else its start): inside whatever
    // the line belongs to.
    let start = rope.line_to_byte(line);
    let indent = rope
        .line(line)
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .count();
    let at = start + indent;
    let Some(target) = tree.root_node().descendant_for_byte_range(at, at) else {
        return Vec::new();
    };
    // Down from the root to it, not up by `parent()`: tree-sitter finds a
    // parent by searching from the root each time, so the climb cost the
    // depth squared, every scroll frame (D-367).
    let mut out = Vec::new();
    let mut node = Some(tree.root_node());
    while let Some(n) = node {
        let (a, b) = (n.start_position().row, text_end_row(n, rope));
        if b > a && is_scope(grammar, n, rope) {
            out.push((a, b));
        }
        if n.id() == target.id() {
            break;
        }
        node = n.child_with_descendant(target);
    }
    out
}

/// The blocks (the grammar's scope kinds, more than one line) that start
/// on `lines`, as (first line, last line), in order: what can fold (D-212).
/// Only nodes overlapping those lines are visited.
pub(crate) fn blocks_in(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    lines: Range<usize>,
) -> Vec<(usize, usize)> {
    let n = rope.len_lines();
    let any = !grammar.scope_kinds.is_empty()
        || !grammar.fold_kinds.is_empty()
        || !grammar.fold_runs.is_empty();
    if !any || lines.start >= n {
        return Vec::new();
    }
    let start = rope.line_to_byte(lines.start);
    let end = if lines.end >= n {
        rope.len_bytes()
    } else {
        rope.line_to_byte(lines.end)
    };
    let mut out = Vec::new();
    let mut push = |a: usize, b: usize| {
        if b > a && lines.contains(&a) {
            out.push((a, b));
        }
    };
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let overlaps = node.end_byte() >= start && node.start_byte() < end.max(start + 1);
        if overlaps {
            let kind = node.kind();
            let (a, b) = (node.start_position().row, node.end_position().row);
            if grammar.scope_kinds.contains(&kind) {
                if !is_scope(grammar, node, rope) {
                    // Not a scope after all (D-670): what's inside it may be.
                } else {
                    // From its body (the `{`), so a signature over several
                    // lines stays in view (D-214).
                    match node.child_by_field_name("body") {
                        Some(body) if body.end_position().row > body.start_position().row => {
                            push(body.start_position().row, body.end_position().row)
                        }
                        _ => push(a, text_end_row(node, rope).max(a)),
                    }
                }
            } else if grammar.fold_kinds.contains(&kind) {
                push(a, text_end_row(node, rope).min(b));
            } else if grammar.fold_runs.contains(&kind) {
                // The first of a run: through the last that follows it on
                // the next line.
                // The last row with its text (a line comment's node ends
                // at the start of the next line, after its newline).
                let text_end = |n: Node| {
                    let e = n.end_position();
                    if e.column == 0 && e.row > n.start_position().row {
                        e.row - 1
                    } else {
                        e.row
                    }
                };
                let follows = |prev: Option<Node>, at: usize| {
                    prev.is_some_and(|p| p.kind() == kind && text_end(p) + 1 >= at)
                };
                if !follows(node.prev_sibling(), a) {
                    let mut last = node;
                    while let Some(next) = last.next_sibling() {
                        if !follows(Some(last), next.start_position().row) || next.kind() != kind {
                            break;
                        }
                        last = next;
                    }
                    push(a, text_end(last));
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
        }
        // Next sibling, or up until there is one.
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                out.sort_unstable();
                out.dedup();
                return out;
            }
        }
    }
}

/// A symbol for breadcrumbs (D-143): a node of one of the grammar's symbol
/// kinds.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    /// Its name plus the grammar's suffix for its kind (`fmt()`), else its
    /// header up to `{` (`impl<T> Display for Thing<T>`).
    pub label: String,
    /// The tree-sitter node kind, e.g. `function_item`.
    pub kind: &'static str,
    /// The kind of the symbol it's inside, if any (a function in an
    /// `impl` is a method).
    pub parent_kind: Option<&'static str>,
    /// Where it starts: its line, and its byte (to ask for its children).
    pub line: usize,
    pub start: usize,
    /// Its first line with the attributes, annotations or decorators
    /// written just before it as nodes of their own (D-481): where hints
    /// over it go, below its doc comment.
    pub head_line: usize,
    /// Its last line.
    pub end_line: usize,
    /// Where its name starts (byte), if it has a `name` field: what to
    /// ask a language server about it.
    pub name_start: Option<usize>,
    /// Who can see it, where the language says (D-233).
    pub visibility: Option<Visibility>,
}

/// The grammar's entry for a symbol kind: the kind (as `'static`) and its
/// label suffix.
fn symbol_kind(grammar: &Grammar, kind: &str) -> Option<(&'static str, &'static str)> {
    grammar
        .symbol_kinds
        .iter()
        .find(|(k, _)| *k == kind)
        .copied()
}

/// `n`'s entry as a symbol, unless it's a local ([`Grammar::with_locals`]).
fn node_symbol_kind(grammar: &Grammar, n: Node) -> Option<(&'static str, &'static str)> {
    let entry = symbol_kind(grammar, n.kind())?;
    let (kinds, scopes) = &grammar.locals;
    if kinds.contains(&entry.0) {
        let mut p = n.parent();
        while let Some(x) = p {
            if scopes.contains(&x.kind()) {
                return None;
            }
            p = x.parent();
        }
    }
    Some(entry)
}

/// The symbol kind of `n`, a symbol node: its node kind, or the node
/// kind of the field that tells it apart ([`Grammar::with_kind_fields`]).
fn refined_kind(grammar: &Grammar, n: Node, kind: &'static str) -> &'static str {
    if grammar.labels.is_some() {
        return labelled(grammar, n, None)
            .and_then(|(_, k)| k)
            .unwrap_or(kind);
    }
    grammar
        .kind_fields
        .iter()
        .find(|(k, _, _)| *k == kind)
        .and_then(|(_, field, kinds)| {
            let f = n.child_by_field_name(field)?;
            kinds.iter().find(|k| **k == f.kind()).copied()
        })
        .unwrap_or(kind)
}

/// The kind of the nearest symbol enclosing `n`.
fn parent_symbol_kind(grammar: &Grammar, n: Node) -> Option<&'static str> {
    let mut p = n.parent();
    while let Some(x) = p {
        if let Some((kind, _)) = node_symbol_kind(grammar, x) {
            return Some(refined_kind(grammar, x, kind));
        }
        p = x.parent();
    }
    None
}

/// The symbol node enclosing `n`, if any.
fn parent_symbol<'t>(grammar: &Grammar, n: Node<'t>) -> Option<Node<'t>> {
    let mut p = n.parent();
    while let Some(x) = p {
        if node_symbol_kind(grammar, x).is_some() {
            return Some(x);
        }
        p = x.parent();
    }
    None
}

/// A symbol's visibility, as its language reads it (D-233).
fn visibility(grammar: &Grammar, n: Node, kind: &str, rope: &Rope) -> Option<Visibility> {
    let (modifier_kind, of) = grammar.visibility?;
    let text = |x: Node| {
        let b = rope.len_bytes();
        rope.byte_slice(x.start_byte().min(b)..x.end_byte().min(b))
            .to_string()
    };
    let mut c = n.walk();
    let modifier = n
        .children(&mut c)
        .find(|x| x.kind() == modifier_kind)
        .map(text);
    let parent = parent_symbol(grammar, n);
    let parent_kind =
        parent.and_then(|p| node_symbol_kind(grammar, p).map(|(k, _)| refined_kind(grammar, p, k)));
    let parent_label = parent.map(|p| label(grammar, p, rope));
    of(
        kind,
        parent_kind,
        parent_label.as_deref(),
        modifier.as_deref(),
    )
}

/// What the language's [`LabelOf`] makes of `n` (D-670), if it reads
/// labels: its label and finer kind, or `None` when it isn't a symbol.
/// Reads `n`'s text from `rope`, or from the tree's own text when not
/// given (only kinds are needed then, and the hook gets the head anyway).
fn labelled(
    grammar: &Grammar,
    n: Node,
    rope: Option<&Rope>,
) -> Option<(String, Option<&'static str>)> {
    let of = grammar.labels?;
    let first = n.named_child(0).map(|c| c.kind());
    let head = match rope {
        Some(rope) => {
            let b = rope.len_bytes();
            // On char boundaries.
            let on = |x: usize| rope.char_to_byte(rope.byte_to_char(x.min(b)));
            let (a, e) = (
                on(n.start_byte()),
                on((n.start_byte() + 200).min(n.end_byte())),
            );
            rope.byte_slice(a..e.max(a)).to_string()
        }
        None => String::new(),
    };
    of(n.kind(), first, &head)
}

/// A symbol node's label: its name and the kind's suffix, else its key
/// (a data file's pair: JSON's, YAML's; its quotes off; D-328), else its
/// header up to `{`.
fn label(grammar: &Grammar, n: Node, rope: &Rope) -> String {
    let suffix = symbol_kind(grammar, n.kind()).map_or("", |(_, s)| s);
    let text = |a: usize, b: usize| {
        rope.byte_slice(a.min(rope.len_bytes())..b.min(rope.len_bytes()))
            .to_string()
    };
    if n.child_by_field_name("name").is_none()
        && let Some(key) = n.child_by_field_name("key")
    {
        let k = text(key.start_byte(), key.end_byte());
        let k = k.trim();
        let k = k
            .strip_prefix('"')
            .and_then(|k| k.strip_suffix('"'))
            .or_else(|| k.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
            .unwrap_or(k);
        return format!("{k}{suffix}");
    }
    match n.child_by_field_name("name") {
        Some(name) => format!("{}{suffix}", text(name.start_byte(), name.end_byte())),
        None => {
            let head = text(n.start_byte(), (n.start_byte() + 200).min(n.end_byte()));
            // Its first line, up to `{` (a TOML table's node holds its
            // pairs; a CSS rule's first selector; D-328).
            let head = head.split(['{', ';', '\n']).next().unwrap_or("");
            let head = head.split(" where").next().unwrap_or("");
            let head = head.trim_end().trim_end_matches(',');
            head.split_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

/// `n` as a symbol, if it's one with a label.
fn symbol(grammar: &Grammar, n: Node, rope: &Rope) -> Option<Symbol> {
    let (kind, _) = node_symbol_kind(grammar, n)?;
    let (label, kind) = if grammar.labels.is_some() {
        let (label, finer) = labelled(grammar, n, Some(rope))?;
        (label, finer.unwrap_or(kind))
    } else {
        (label(grammar, n, rope), refined_kind(grammar, n, kind))
    };
    (!label.is_empty()).then(|| Symbol {
        label,
        kind,
        parent_kind: parent_symbol_kind(grammar, n),
        line: n.start_position().row,
        start: n.start_byte(),
        head_line: head_line(n),
        end_line: n.end_position().row,
        name_start: n.child_by_field_name("name").map(|c| c.start_byte()),
        visibility: visibility(grammar, n, kind, rope),
    })
}

/// `n`'s first line, taking in the attribute-like nodes just before it
/// (an attribute, annotation or decorator that's a sibling rather than a
/// child, each ending on the line before or the same one).
fn head_line(n: Node) -> usize {
    let mut top = n.start_position().row;
    let mut prev = n.prev_named_sibling();
    while let Some(p) = prev {
        let kind = p.kind();
        let attribute =
            kind.contains("attribute") || kind.contains("annotation") || kind.contains("decorator");
        if !attribute || p.end_position().row + 1 < top {
            break;
        }
        top = p.start_position().row;
        prev = p.prev_named_sibling();
    }
    top
}

/// The symbols around byte `at` (D-143), outermost first. The label is
/// the node's `name` field plus the grammar's suffix for its kind, else
/// its first line up to `{` (an `impl`'s header), whitespace collapsed.
pub(crate) fn symbols_at(grammar: &Grammar, tree: &Tree, rope: &Rope, at: usize) -> Vec<Symbol> {
    if grammar.symbol_kinds.is_empty() {
        return Vec::new();
    }
    let at = at.min(rope.len_bytes());
    let mut node = tree.root_node().descendant_for_byte_range(at, at);
    let mut out = Vec::new();
    while let Some(n) = node {
        out.extend(symbol(grammar, n, rope));
        node = n.parent();
    }
    out.reverse();
    out
}

/// The symbols directly inside the symbol starting at byte `parent` (the
/// file's top-level symbols for `None`), in order: the nearest symbol
/// nodes below it, not those nested in another symbol. For breadcrumb
/// popups (IntelliJ's navigation bar lists an item's children).
pub(crate) fn symbol_children(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    parent: Option<usize>,
) -> Vec<Symbol> {
    if grammar.symbol_kinds.is_empty() {
        return Vec::new();
    }
    let root = match parent {
        None => tree.root_node(),
        Some(start) => {
            // Its first byte, not the empty range at `start`: that can
            // land in a node ending there (a Swift doc comment above an
            // attributed type; D-331).
            let mut n = tree
                .root_node()
                .descendant_for_byte_range(start, (start + 1).min(rope.len_bytes()));
            while let Some(x) = n {
                if x.start_byte() == start && node_symbol_kind(grammar, x).is_some() {
                    break;
                }
                n = x.parent();
            }
            match n {
                Some(n) => n,
                None => return Vec::new(),
            }
        }
    };
    let mut out = Vec::new();
    let mut stack: Vec<Node> = Vec::new();
    let mut c = root.walk();
    stack.extend(
        root.named_children(&mut c)
            .collect::<Vec<_>>()
            .into_iter()
            .rev(),
    );
    while let Some(n) = stack.pop() {
        if let Some(s) = symbol(grammar, n, rope) {
            out.push(s);
            continue;
        }
        let mut c = n.walk();
        stack.extend(
            n.named_children(&mut c)
                .collect::<Vec<_>>()
                .into_iter()
                .rev(),
        );
    }
    out
}

/// The ranges (bytes) Extend Selection steps through around `range`
/// (D-251), smallest first, each holding the one before: from the
/// smallest node holding `range` outwards, and inside a node that opens
/// and closes with punctuation (brackets, quotes), its contents before it.
/// Where the local variable named at `name` (bytes) lives to, if that's
/// where one is declared (S23): `name` inside one of the grammar's
/// declaration kinds (before any scope kind), and the end (a byte) of
/// the nearest scope kind around that declaration. `None` for names that
/// declare nothing (a use, an item) or a grammar without scopes.
pub fn variable_scope_end(grammar: &Grammar, tree: &Tree, name: Range<usize>) -> Option<usize> {
    let (decls, scopes) = &grammar.variable_scopes;
    if decls.is_empty() {
        return None;
    }
    let mut node = tree
        .root_node()
        .descendant_for_byte_range(name.start, name.end)?;
    // Declared: a declaration around it, nearer than any scope, and in
    // its `pattern` if it has one (not its type or value: `let y = x`
    // uses `x`).
    loop {
        if decls.contains(&node.kind()) {
            match node.child_by_field_name("pattern") {
                Some(p) if p.start_byte() > name.start || p.end_byte() < name.end => {
                    return None;
                }
                _ => break,
            }
        }
        if scopes.contains(&node.kind()) {
            return None;
        }
        node = node.parent()?;
    }
    // Its scope: the nearest around the declaration (the declaration
    // itself, for a `for` or a match arm declaring its own).
    let mut at = Some(node);
    while let Some(n) = at {
        if scopes.contains(&n.kind()) {
            return Some(n.end_byte());
        }
        at = n.parent();
    }
    None
}

/// The tree's leaves whose kind is one of `kinds`, in document order, as
/// (bytes, kind): an annotator's tokens (D-1797046249). Anonymous leaves
/// count (`(`, `{`), so brackets come from code, never from inside a
/// string or a comment (those are leaves of their own kinds).
pub fn leaves_of<'k>(tree: &Tree, kinds: &[&'k str]) -> Vec<(Range<usize>, &'k str)> {
    let mut out = Vec::new();
    if kinds.is_empty() {
        return out;
    }
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.child_count() == 0 {
            let kind = node.kind();
            if let Some(k) = kinds.iter().find(|k| **k == kind) {
                out.push((node.byte_range(), *k));
            }
        } else if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}

pub fn selection_ranges(tree: &Tree, range: Range<usize>) -> Vec<Range<usize>> {
    let Some(mut node) = tree
        .root_node()
        .descendant_for_byte_range(range.start, range.end)
    else {
        return Vec::new();
    };
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut push = |r: Range<usize>| {
        let fits = r.start <= range.start && r.end >= range.end;
        let grows = out
            .last()
            .is_none_or(|l| r.start <= l.start && r.end >= l.end && r != *l);
        if fits && grows {
            out.push(r);
        }
    };
    loop {
        let n = node.child_count();
        if n >= 2
            && let (Some(first), Some(last)) = (node.child(0), node.child(n - 1))
            && !first.is_named()
            && !last.is_named()
            && first.end_byte() < last.start_byte()
        {
            push(first.end_byte()..last.start_byte());
        }
        push(node.byte_range());
        match node.parent() {
            Some(p) => node = p,
            None => break,
        }
    }
    out
}

/// Whether `n` belongs with the node after it when that moves (D-251): a
/// comment, or an attribute, decorator or annotation above an item.
fn attaches(n: &Node) -> bool {
    n.is_extra()
        || ["attribute", "decorator", "annotation"]
            .iter()
            .any(|k| n.kind().contains(k))
}

/// The last row a node's text is on (not a row it merely ends at the
/// start of).
fn last_row(n: &Node) -> usize {
    let end = n.end_position();
    if end.column == 0 && end.row > n.start_position().row {
        end.row - 1
    } else {
        end.row
    }
}

/// For Move Statement (D-251): the lines of the statement on `line` (the
/// smallest node around it that has lines of its own among siblings,
/// with the comments and attributes right above it) and of its sibling
/// before or after (`down`) it, as (upper, lower). `None` without such a
/// statement or sibling.
pub fn statement_swap(
    tree: &Tree,
    rope: &Rope,
    line: usize,
    down: bool,
) -> Option<(
    std::ops::RangeInclusive<usize>,
    std::ops::RangeInclusive<usize>,
)> {
    if line >= rope.len_lines() {
        return None;
    }
    let text = rope.line(line).to_string();
    let indent = text.len() - text.trim_start().len();
    if text.trim().is_empty() {
        return None;
    }
    let at = rope.line_to_byte(line) + indent;
    let mut node = tree.root_node().descendant_for_byte_range(at, at)?;
    // Its own lines: nothing before it on its first line, siblings on
    // other lines.
    let own_lines = |n: &Node| {
        let start = n.start_position();
        let first = rope.line(start.row).to_string();
        let before = first.get(..start.column).unwrap_or("");
        let has_sibling = n.prev_named_sibling().is_some() || n.next_named_sibling().is_some();
        before.trim().is_empty()
            && has_sibling
            && n.prev_named_sibling()
                .is_none_or(|p| last_row(&p) < start.row)
            && n.next_named_sibling()
                .is_none_or(|q| q.start_position().row > last_row(n))
    };
    while !own_lines(&node) {
        node = node.parent()?;
        node.parent()?;
    }
    // Its unit: it and what's attached above it.
    let mut first = node;
    while let Some(p) = first.prev_named_sibling()
        && attaches(&p)
        && last_row(&p) + 1 == first.start_position().row
    {
        first = p;
    }
    let unit = first.start_position().row..=last_row(&node);
    if down {
        // The next statement, with its own attachments.
        let start = node.next_named_sibling()?;
        let mut end = start;
        while attaches(&end)
            && let Some(q) = end.next_named_sibling()
            && q.start_position().row == last_row(&end) + 1
        {
            end = q;
        }
        let other = start.start_position().row..=last_row(&end);
        (other.start() > unit.end()).then_some((unit, other))
    } else {
        let end = first.prev_named_sibling()?;
        let mut start = end;
        while let Some(p) = start.prev_named_sibling()
            && attaches(&p)
            && last_row(&p) + 1 == start.start_position().row
        {
            start = p;
        }
        let other = start.start_position().row..=last_row(&end);
        (other.end() < unit.start()).then_some((other, unit))
    }
}

/// Where each function and each symbol holding others starts (bytes,
/// in order), from a document's `children` (D-587): Next / Previous
/// Method's stops. Functions are the symbols whose label ends with a
/// call's `)`, the suffix grammars give them.
pub fn method_starts(children: impl Fn(Option<usize>) -> Vec<Symbol>) -> Vec<usize> {
    let mut out: Vec<usize> = method_symbols(children).iter().map(|s| s.start).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The first lines (attributes included) of the symbols
/// [`method_starts`] stops at, in order: where method separators go
/// (D-589).
pub fn method_head_lines(children: impl Fn(Option<usize>) -> Vec<Symbol>) -> Vec<usize> {
    let mut out: Vec<usize> = method_symbols(children)
        .iter()
        .map(|s| s.head_line)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn method_symbols(children: impl Fn(Option<usize>) -> Vec<Symbol>) -> Vec<Symbol> {
    let mut out = Vec::new();
    let mut stack: Vec<Option<usize>> = vec![None];
    while let Some(parent) = stack.pop() {
        for s in children(parent) {
            let has_children = !children(Some(s.start)).is_empty();
            if has_children {
                stack.push(Some(s.start));
            }
            if has_children || s.label.ends_with(')') {
                out.push(s);
            }
        }
    }
    out
}

impl SyntaxDoc {
    /// The parse tree, once there is one.
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// See [`symbols_at`].
    pub fn symbols_at(&self, rope: &Rope, at: usize) -> Vec<Symbol> {
        match &self.tree {
            Some(t) => symbols_at(&self.grammar, t, rope, at),
            None => Vec::new(),
        }
    }

    /// See [`symbol_children`].
    pub fn symbol_children(&self, rope: &Rope, parent: Option<usize>) -> Vec<Symbol> {
        match &self.tree {
            Some(t) => symbol_children(&self.grammar, t, rope, parent),
            None => Vec::new(),
        }
    }

    /// Where each function and each symbol holding others (a type, an
    /// impl, a module) starts, in bytes and in order, for Next / Previous
    /// Method (D-587). Functions are the symbols whose label ends with a
    /// call's `)`, the suffix grammars give them; fields and variants are
    /// left out.
    pub fn method_starts(&self, rope: &Rope) -> Vec<usize> {
        method_starts(|parent| self.symbol_children(rope, parent))
    }

    /// See [`method_head_lines`].
    pub fn method_head_lines(&self, rope: &Rope) -> Vec<usize> {
        method_head_lines(|parent| self.symbol_children(rope, parent))
    }

    /// See [`scopes_at`].
    pub fn scopes_at(&self, rope: &Rope, line: usize) -> Vec<(usize, usize)> {
        match &self.tree {
            Some(t) => scopes_at(&self.grammar, t, rope, line),
            None => Vec::new(),
        }
    }

    /// The blocks that can fold, starting on `lines` (D-212).
    pub fn blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize)> {
        match &self.tree {
            Some(t) => blocks_in(&self.grammar, t, rope, lines),
            None => Vec::new(),
        }
    }

    /// The doc comments touching `lines`, with their Markdown (D-215).
    pub fn doc_blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize, String)> {
        self.grammar.doc_blocks_in(rope, lines)
    }

    pub fn new(grammar: Arc<Grammar>, languages: &Languages, rope: &Rope) -> Self {
        let mut parser = wasm::parser_for(&grammar.language);
        let tree = parse(&mut parser, rope, None);
        let mut doc = Self {
            grammar,
            languages: languages.clone(),
            parser,
            tree,
            injections: Vec::new(),
            parsers: HashMap::new(),
        };
        doc.update_injections(rope, None);
        doc
    }

    /// [`Self::new`], unless it takes longer than `budget` (checked after
    /// the main parse and before each injected layer): for parsing on the
    /// UI thread only when it's quick. Markdown's inline layers make it
    /// ten times slower per line than Rust (D-209).
    pub fn new_within(
        grammar: Arc<Grammar>,
        languages: &Languages,
        rope: &Rope,
        budget: std::time::Duration,
    ) -> Option<Self> {
        let deadline = std::time::Instant::now() + budget;
        let mut parser = wasm::parser_for(&grammar.language);
        let tree = parse_until(&mut parser, rope, None, Some(deadline));
        let (injections, _) = inject::update(
            &grammar,
            tree.as_ref()?,
            rope,
            languages,
            &mut HashMap::new(),
            Vec::new(),
            None,
            Some(deadline),
        )?;
        Some(Self {
            grammar,
            languages: languages.clone(),
            parser,
            tree,
            injections,
            parsers: HashMap::new(),
        })
    }

    /// Re-match injections where `touched` says (everywhere if `None`).
    /// Returns the spans of the layers it parsed.
    fn update_injections(
        &mut self,
        rope: &Rope,
        touched: Option<&inject::Touched>,
    ) -> Vec<Range<usize>> {
        let old = std::mem::take(&mut self.injections);
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let (injections, parsed) = inject::update(
            &self.grammar,
            tree,
            rope,
            &self.languages,
            &mut self.parsers,
            old,
            touched,
            None,
        )
        .expect("no deadline");
        self.injections = injections;
        parsed
    }

    pub fn injections(&self) -> &[Injection] {
        &self.injections
    }

    pub fn grammar(&self) -> &Grammar {
        &self.grammar
    }

    /// Wrap a parse made elsewhere, for further incremental edits.
    pub fn with_tree(
        grammar: Arc<Grammar>,
        languages: &Languages,
        tree: Tree,
        injections: Vec<Injection>,
    ) -> Self {
        let parser = wasm::parser_for(&grammar.language);
        Self {
            grammar,
            languages: languages.clone(),
            parser,
            tree: Some(tree),
            injections,
            parsers: HashMap::new(),
        }
    }

    /// Apply edits (in order, as recorded by the buffer) and re-parse
    /// incrementally. `rope` is the text after all of them. Returns the
    /// rows whose highlighting may have changed.
    pub fn edit(&mut self, changes: &[TextChange], rope: &Rope) -> Range<usize> {
        let Some(tree) = self.tree.as_mut() else {
            self.tree = parse(&mut self.parser, rope, None);
            self.update_injections(rope, None);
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
        let edits: Vec<InputEdit> = changes.iter().map(input_edit).collect();
        for (c, e) in changes.iter().zip(&edits) {
            let new_end_position = e.new_end_position;
            tree.edit(e);
            for i in &mut self.injections {
                i.edit(e);
            }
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
        let mut changed = Vec::new();
        if let (Some(old), Some(new)) = (&old, &new) {
            for r in old.changed_ranges(new) {
                widen(r.start_point.row, r.end_point.row + 1);
                changed.push(r.start_byte..r.end_byte);
            }
        }
        self.tree = new;
        // Injections: re-parse the edited ones; a changed injection can
        // recolour rows anywhere in its span (an opened code fence).
        let dirty = inject::dirty_ranges(&edits);
        let parsed = self.update_injections(
            rope,
            Some(&inject::Touched {
                dirty: &dirty,
                changed: &changed,
            }),
        );
        let mut rows = edited.unwrap_or(0..0);
        for span in parsed {
            let a = rope.byte_to_line(span.start.min(rope.len_bytes()));
            let b = rope.byte_to_line(span.end.min(rope.len_bytes())) + 1;
            rows = if rows.is_empty() {
                a..b
            } else {
                rows.start.min(a)..rows.end.max(b)
            };
        }
        rows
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

    /// Highlight layers for `rows`: the document's grammar first, then
    /// its injections, shallowest first. Paint each over the ones before.
    pub fn highlight_layers(&self, rope: &Rope, rows: Range<usize>) -> Vec<Layer> {
        match &self.tree {
            Some(tree) => layers(&self.grammar, tree, &self.injections, rope, rows),
            None => Vec::new(),
        }
    }
}

/// See [`SyntaxDoc::highlight_layers`].
pub(crate) fn layers(
    grammar: &Arc<Grammar>,
    tree: &Tree,
    injections: &[Injection],
    rope: &Rope,
    rows: Range<usize>,
) -> Vec<Layer> {
    let rows = rows.start.min(rope.len_lines())..rows.end.min(rope.len_lines());
    let bytes = row_bytes(rope, &rows);
    let mut out = vec![Layer {
        grammar: grammar.clone(),
        rows: highlight(grammar, tree, rope, rows.clone()),
    }];
    // One layer per (depth, grammar), in depth order.
    let mut groups: Vec<(u8, &Arc<Grammar>, Vec<&Injection>)> = Vec::new();
    for i in injections {
        let span = i.span();
        if span.end < bytes.start || span.start > bytes.end {
            continue;
        }
        match groups
            .iter_mut()
            .find(|(d, g, _)| *d == i.depth && Arc::ptr_eq(g, &i.grammar))
        {
            Some((_, _, list)) => list.push(i),
            None => groups.push((i.depth, &i.grammar, vec![i])),
        }
    }
    for (_, g, list) in groups {
        let mut owners = owners_for(rope, &rows);
        for i in list {
            let clip: Vec<Range<usize>> =
                i.ranges.iter().map(|r| r.start_byte..r.end_byte).collect();
            let found = captures(g, &i.tree, rope, bytes.clone(), i.delta());
            paint(&found, Some(&clip), &mut owners);
        }
        out.push(Layer {
            grammar: g.clone(),
            rows: spans(owners),
        });
    }
    out
}

/// `rope[range]`, clamped to the text and to char boundaries: a tree can
/// be a step behind the text (wrong colours for a frame, never a panic).
pub(crate) fn slice(rope: &Rope, range: Range<usize>) -> ropey::RopeSlice<'_> {
    let len = rope.len_bytes();
    let floor = |b: usize| rope.char_to_byte(rope.byte_to_char(b.min(len)));
    let a = floor(range.start);
    rope.byte_slice(a..floor(range.end).max(a))
}

/// The byte range of `rows`.
fn row_bytes(rope: &Rope, rows: &Range<usize>) -> Range<usize> {
    let start = rope.line_to_byte(rows.start);
    let end = if rows.end >= rope.len_lines() {
        rope.len_bytes()
    } else {
        rope.line_to_byte(rows.end)
    };
    start..end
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
    let found = captures(grammar, tree, rope, row_bytes(rope, &rows), 0);
    let mut owners = owners_for(rope, &rows);
    paint(&found, None, &mut owners);
    spans(owners)
}

/// Captures in `bytes`: (byte range, pattern index, capture), ordered so
/// that painting them in turn, each overwriting, leaves inner nodes and
/// earlier patterns on top. `delta` maps the tree's byte offsets to the
/// text's (a lazily moved injection, see [`Injection`]).
fn captures(
    grammar: &Grammar,
    tree: &Tree,
    rope: &Rope,
    bytes: Range<usize>,
    delta: isize,
) -> Vec<(Range<usize>, usize, u32)> {
    let to_text = |b: usize| (b as isize + delta).clamp(0, rope.len_bytes() as isize) as usize;
    let to_tree = |b: usize| (b as isize - delta).max(0) as usize;
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(to_tree(bytes.start)..to_tree(bytes.end));
    let text = |node: Node| {
        let r = node.byte_range();
        slice(rope, to_text(r.start)..to_text(r.end))
            .chunks()
            .map(str::as_bytes)
    };
    let mut captures = cursor.captures(&grammar.highlights, tree.root_node(), text);
    let mut found: Vec<(Range<usize>, usize, u32)> = Vec::new();
    while let Some((m, i)) = captures.next() {
        let c = m.captures()[*i];
        if grammar.not_colours.get(c.index as usize) == Some(&true) {
            continue;
        }
        let r = c.node.byte_range();
        found.push((to_text(r.start)..to_text(r.end), m.pattern_index, c.index));
    }
    // Paint outer before inner, and later patterns before earlier ones,
    // each overwriting: inner and earlier win (or later, for Neovim's
    // queries).
    if grammar.last_pattern_wins {
        found.sort_by_key(|f| (std::cmp::Reverse(f.0.len()), f.1));
    } else {
        found.sort_by_key(|f| std::cmp::Reverse((f.0.len(), f.1)));
    }
    found
}

/// A capture slot per byte of each row (newline excluded).
fn owners_for(rope: &Rope, rows: &Range<usize>) -> Vec<(usize, Vec<Option<u32>>)> {
    rows.clone()
        .map(|row| {
            let line = rope.line(row);
            let len = line.len_bytes()
                - if line.chars().last() == Some('\n') {
                    1
                } else {
                    0
                };
            (rope.line_to_byte(row), vec![None; len])
        })
        .collect()
}

/// Paint `found` captures into the rows' slots, only inside `clip` if
/// given (an injection's ranges). Each capture fills only the rows it
/// covers (found by a binary search of the rows' starts), in `found`'s
/// order so later ones overwrite: the work grows with what's painted,
/// not with rows × captures (which made a 3.5 MB document take minutes).
fn paint(
    found: &[(Range<usize>, usize, u32)],
    clip: Option<&[Range<usize>]>,
    owners: &mut [(usize, Vec<Option<u32>>)],
) {
    let mut fill = |a: usize, b: usize, capture: u32| {
        if a >= b {
            return;
        }
        // The first row ending after `a`.
        let first = owners.partition_point(|(start, o)| start + o.len() <= a);
        for (line_start, owner) in &mut owners[first..] {
            if *line_start >= b {
                break;
            }
            let line_end = *line_start + owner.len();
            let (x, y) = (a.max(*line_start), b.min(line_end));
            if x < y {
                for slot in &mut owner[x - *line_start..y - *line_start] {
                    *slot = Some(capture);
                }
            }
        }
    };
    for (range, _, capture) in found {
        match clip {
            None => fill(range.start, range.end, *capture),
            Some(clip) => {
                for c in clip {
                    fill(range.start.max(c.start), range.end.min(c.end), *capture);
                }
            }
        }
    }
}

/// Runs of the same capture become spans.
fn spans(owners: Vec<(usize, Vec<Option<u32>>)>) -> Vec<Vec<Span>> {
    owners
        .into_iter()
        .map(|(_, owner)| {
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
            spans
        })
        .collect()
}

#[cfg(test)]
mod tests;
