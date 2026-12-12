//! Parsing off the UI thread (D-077). A 100k-line file takes ~200 ms to
//! parse and up to ~9 ms to re-parse per keystroke, too much for a frame.
//!
//! - **The syntax thread** owns each document's parser and tree. It
//!   receives edits with a rope snapshot (`Rope::clone` is O(1)),
//!   coalesces a burst of them into one parse, and sends back the new
//!   tree (also a cheap clone) with its version and the changed rows.
//! - **The UI side** (`DocSyntax`) keeps the latest tree and applies each
//!   local edit to it at once with `Tree::edit` (microseconds), so
//!   positions stay aligned while a parse is in flight. Highlight queries
//!   run on the UI thread: ~0.3 ms per screenful.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_text::TextChange;
use ropey::Rope;
use tree_sitter::Tree;

use crate::{Grammar, Injection, Languages, Layer, Span, SyntaxDoc};

/// A document's id, chosen by the caller.
pub type DocId = u64;

enum Job {
    Open {
        doc: DocId,
        grammar: Arc<Grammar>,
        rope: Rope,
        version: u64,
    },
    /// Already parsed on the caller's side: adopt the parse.
    Adopt {
        doc: DocId,
        grammar: Arc<Grammar>,
        tree: Tree,
        injections: Vec<Injection>,
    },
    Edit {
        doc: DocId,
        version: u64,
        changes: Vec<TextChange>,
        rope: Rope,
    },
    Close {
        doc: DocId,
    },
}

/// Visit the changes of `doc`'s edits in `jobs`, in order, up to anything
/// else for it (opening or closing it again); the version after the last
/// one visited (`version` if none).
fn later_edits(jobs: &[Job], doc: DocId, version: u64, mut visit: impl FnMut(&TextChange)) -> u64 {
    let mut latest = version;
    for job in jobs {
        match job {
            Job::Edit {
                doc: d,
                version,
                changes,
                ..
            } if *d == doc => {
                changes.iter().for_each(&mut visit);
                latest = *version;
            }
            Job::Open { doc: d, .. } | Job::Adopt { doc: d, .. } | Job::Close { doc: d }
                if *d == doc =>
            {
                break;
            }
            _ => {}
        }
    }
    latest
}

/// A finished parse.
pub struct Parsed {
    pub doc: DocId,
    pub version: u64,
    pub tree: Tree,
    pub injections: Vec<Injection>,
    /// Rows whose highlighting may have changed.
    pub rows: Range<usize>,
    pub ms: f32,
}

/// The syntax thread and its queues.
pub struct SyntaxService {
    jobs: Sender<Job>,
    results: Receiver<Parsed>,
}

impl SyntaxService {
    /// Start the thread. `wake` is called (on it) when a parse finishes.
    /// `languages` resolves injected languages.
    pub fn new(languages: Languages, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, job_rx) = channel::<Job>();
        let (done, results) = channel();
        std::thread::Builder::new()
            .name("syntax".into())
            .spawn(move || {
                let mut docs: HashMap<DocId, SyntaxDoc> = HashMap::new();
                // Jobs that came in during the last parses, still to do.
                let mut carry: Vec<Job> = Vec::new();
                loop {
                    // Coalesce: take everything queued, merging each
                    // document's edits into one parse.
                    let mut batch = std::mem::take(&mut carry);
                    if batch.is_empty() {
                        match job_rx.recv() {
                            Ok(first) => batch.push(first),
                            Err(_) => break,
                        }
                    }
                    batch.extend(job_rx.try_iter());
                    let mut pending: HashMap<DocId, (u64, Vec<TextChange>, Rope)> = HashMap::new();
                    for job in batch {
                        match job {
                            Job::Open {
                                doc,
                                grammar,
                                rope,
                                version,
                            } => {
                                let t = std::time::Instant::now();
                                let d = SyntaxDoc::new(grammar, &languages, &rope);
                                let rows = 0..rope.len_lines();
                                if let Some(tree) = d.tree.clone() {
                                    let ms = t.elapsed().as_secs_f32() * 1000.0;
                                    let _ = done.send(Parsed {
                                        doc,
                                        version,
                                        tree,
                                        injections: d.injections.clone(),
                                        rows,
                                        ms,
                                    });
                                }
                                docs.insert(doc, d);
                                pending.remove(&doc);
                            }
                            Job::Adopt {
                                doc,
                                grammar,
                                tree,
                                injections,
                            } => {
                                docs.insert(
                                    doc,
                                    SyntaxDoc::with_tree(grammar, &languages, tree, injections),
                                );
                                pending.remove(&doc);
                            }
                            Job::Edit {
                                doc,
                                version,
                                changes,
                                rope,
                            } => {
                                let e = pending.entry(doc).or_insert((
                                    version,
                                    Vec::new(),
                                    rope.clone(),
                                ));
                                e.0 = version;
                                e.1.extend(changes);
                                e.2 = rope;
                            }
                            Job::Close { doc } => {
                                docs.remove(&doc);
                                pending.remove(&doc);
                            }
                        }
                    }
                    for (doc, (version, changes, rope)) in pending {
                        let Some(d) = docs.get_mut(&doc) else {
                            continue;
                        };
                        let t = std::time::Instant::now();
                        let rows = d.edit(&changes, &rope);
                        if let Some(mut tree) = d.tree.clone() {
                            let mut injections = d.injections.clone();
                            // Edits made during the parse: applied to what's
                            // sent here, so the UI thread doesn't replay them
                            // all onto thousands of layers (D-205). They're
                            // parsed in the next round.
                            carry.extend(job_rx.try_iter());
                            let version = later_edits(&carry, doc, version, |c| {
                                let e = crate::input_edit(c);
                                tree.edit(&e);
                                for i in &mut injections {
                                    i.edit(&e);
                                }
                            });
                            let ms = t.elapsed().as_secs_f32() * 1000.0;
                            let _ = done.send(Parsed {
                                doc,
                                version,
                                tree,
                                injections,
                                rows,
                                ms,
                            });
                        }
                    }
                    wake();
                }
            })
            .expect("spawn syntax thread");
        Self { jobs, results }
    }

    pub fn open(&self, doc: DocId, grammar: Arc<Grammar>, rope: Rope, version: u64) {
        let _ = self.jobs.send(Job::Open {
            doc,
            grammar,
            rope,
            version,
        });
    }

    /// Register a document parsed by the caller (see [`DocSyntax::parse_now`]).
    pub fn adopt(&self, doc: DocId, grammar: Arc<Grammar>, tree: Tree, injections: Vec<Injection>) {
        let _ = self.jobs.send(Job::Adopt {
            doc,
            grammar,
            tree,
            injections,
        });
    }

    pub fn edit(&self, doc: DocId, version: u64, changes: Vec<TextChange>, rope: Rope) {
        let _ = self.jobs.send(Job::Edit {
            doc,
            version,
            changes,
            rope,
        });
    }

    pub fn close(&self, doc: DocId) {
        let _ = self.jobs.send(Job::Close { doc });
    }

    /// Finished parses since the last call (never blocks).
    pub fn results(&self) -> Vec<Parsed> {
        self.results.try_iter().collect()
    }
}

/// The UI thread's view of one document's syntax.
pub struct DocSyntax {
    grammar: Arc<Grammar>,
    languages: Languages,
    /// The latest tree, with local edits since its parse applied.
    tree: Option<Tree>,
    /// Its injections, likewise.
    injections: Vec<Injection>,
    tree_version: u64,
    /// Edits made after `tree_version`, to re-apply to an older parse.
    pending: Vec<(u64, Vec<TextChange>)>,
    /// Parses adopted so far (views restyle when it moves, D-299).
    parses: u64,
}

impl DocSyntax {
    pub fn new(grammar: Arc<Grammar>, languages: Languages) -> Self {
        Self {
            grammar,
            languages,
            tree: None,
            injections: Vec::new(),
            tree_version: 0,
            pending: Vec::new(),
            parses: 0,
        }
    }

    /// How many parses it has adopted: the colours may differ after each.
    pub fn parses(&self) -> u64 {
        self.parses
    }

    pub fn grammar(&self) -> &Arc<Grammar> {
        &self.grammar
    }

    /// Parse right now, on this thread, and return the tree and
    /// injections (to hand to the service with [`SyntaxService::adopt`]).
    /// For small files on open: colours on the first frame instead of a
    /// flash of plain text.
    /// `None` if it would take longer than `budget` (then parse it on the
    /// syntax thread, as a big file).
    pub fn parse_now(
        &mut self,
        rope: &Rope,
        version: u64,
        budget: std::time::Duration,
    ) -> Option<(Tree, Vec<Injection>)> {
        let doc = SyntaxDoc::new_within(self.grammar.clone(), &self.languages, rope, budget)?;
        let tree = doc.tree?;
        self.tree = Some(tree.clone());
        self.injections = doc.injections.clone();
        self.tree_version = version;
        Some((tree, doc.injections))
    }

    /// The injected layers, as of the latest parse plus local edits.
    pub fn injections(&self) -> &[Injection] {
        &self.injections
    }

    /// The blocks containing `line` that open sticky headers (D-141), as
    /// (first line, last line), outermost first.
    pub fn scopes_at(&self, rope: &Rope, line: usize) -> Vec<(usize, usize)> {
        match &self.tree {
            Some(t) => crate::scopes_at(&self.grammar, t, rope, line),
            None => Vec::new(),
        }
    }

    /// The doc comments touching `lines`, with their Markdown (D-215).
    pub fn doc_blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize, String)> {
        self.grammar.doc_blocks_in(rope, lines)
    }

    /// The blocks that can fold, starting on `lines` (D-212).
    pub fn blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize)> {
        match &self.tree {
            Some(t) => crate::blocks_in(&self.grammar, t, rope, lines),
            None => Vec::new(),
        }
    }

    /// See [`crate::variable_scope_end`].
    pub fn variable_scope_end(&self, name: Range<usize>) -> Option<usize> {
        crate::variable_scope_end(&self.grammar, self.tree.as_ref()?, name)
    }

    /// See [`crate::selection_ranges`].
    pub fn selection_ranges(&self, range: Range<usize>) -> Vec<Range<usize>> {
        match &self.tree {
            Some(t) => crate::selection_ranges(t, range),
            None => Vec::new(),
        }
    }

    /// See [`crate::statement_swap`].
    pub fn statement_swap(
        &self,
        rope: &Rope,
        line: usize,
        down: bool,
    ) -> Option<(
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    )> {
        crate::statement_swap(self.tree.as_ref()?, rope, line, down)
    }

    /// The symbols around byte `at` for breadcrumbs (D-143), outermost
    /// first.
    pub fn symbols_at(&self, rope: &Rope, at: usize) -> Vec<crate::Symbol> {
        match &self.tree {
            Some(t) => crate::symbols_at(&self.grammar, t, rope, at),
            None => Vec::new(),
        }
    }

    /// The symbols directly inside the one starting at byte `parent` (the
    /// top level for `None`), for breadcrumb popups.
    pub fn symbol_children(&self, rope: &Rope, parent: Option<usize>) -> Vec<crate::Symbol> {
        match &self.tree {
            Some(t) => crate::symbol_children(&self.grammar, t, rope, parent),
            None => Vec::new(),
        }
    }

    /// Next / Previous Method's stops (D-587): see
    /// [`crate::method_starts`].
    pub fn method_starts(&self, rope: &Rope) -> Vec<usize> {
        crate::method_starts(|parent| self.symbol_children(rope, parent))
    }

    /// Method separators' lines (D-589): see [`crate::method_head_lines`].
    pub fn method_head_lines(&self, rope: &Rope) -> Vec<usize> {
        crate::method_head_lines(|parent| self.symbol_children(rope, parent))
    }

    /// Whether a tree has arrived yet.
    pub fn ready(&self) -> bool {
        self.tree.is_some()
    }

    /// The tree and the text version it was parsed from, when no edit has
    /// been made since (none waits for a re-parse): a tree whose nodes
    /// all match the text, for work done off the UI thread (D-1797046249).
    /// Cloning a tree is cheap (its nodes are shared).
    pub fn fresh_tree(&self) -> Option<(Tree, u64)> {
        let tree = self.tree.as_ref()?;
        self.pending
            .is_empty()
            .then(|| (tree.clone(), self.tree_version))
    }

    /// A local edit at buffer `version`: keep the tree's positions aligned
    /// until the re-parse arrives.
    pub fn edited(&mut self, version: u64, changes: &[TextChange]) {
        if let Some(tree) = &mut self.tree {
            for c in changes {
                let e = crate::input_edit(c);
                tree.edit(&e);
                for i in &mut self.injections {
                    i.edit(&e);
                }
            }
        }
        self.pending.push((version, changes.to_vec()));
    }

    /// A parse arrived. Returns false if it's older than one already held.
    pub fn parsed(&mut self, version: u64, mut tree: Tree, mut injections: Vec<Injection>) -> bool {
        if self.tree.is_some() && version < self.tree_version {
            return false;
        }
        self.pending.retain(|(v, _)| *v > version);
        for (_, changes) in &self.pending {
            for c in changes {
                let e = crate::input_edit(c);
                tree.edit(&e);
                for i in &mut injections {
                    i.edit(&e);
                }
            }
        }
        // Freeing a big file's old tree walks all of it (10-80 ms for
        // 200,000 lines): not on the UI thread (D-205).
        crate::drop_elsewhere((
            self.tree.replace(tree),
            std::mem::replace(&mut self.injections, injections),
        ));
        self.tree_version = version;
        self.parses += 1;
        true
    }

    /// Highlight spans for `rows` (see [`SyntaxDoc::highlight_lines`]).
    pub fn highlight_lines(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<Span>> {
        match &self.tree {
            Some(tree) => crate::highlight(&self.grammar, tree, rope, rows),
            None => vec![Vec::new(); rows.len()],
        }
    }

    /// Highlight layers (see [`SyntaxDoc::highlight_layers`]).
    pub fn highlight_layers(&self, rope: &Rope, rows: Range<usize>) -> Vec<Layer> {
        match &self.tree {
            Some(tree) => crate::layers(&self.grammar, tree, &self.injections, rope, rows),
            None => Vec::new(),
        }
    }
}
