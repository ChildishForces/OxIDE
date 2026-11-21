//! Syntax highlighting for open documents (D-077): grammars contributed by
//! Language Profiles, parsed by `oxide-syntax`, coloured by the theme.
//!
//! The editor **pulls** colours for exactly the rows it draws
//! (`LineColors`). Small files are parsed when they open, so they're
//! coloured on the first frame; bigger ones parse on the syntax thread.
//! When a background parse lands, only the rows it changed are repainted.
//!
//! Semantic tokens from the document's language server (D-078,
//! `semantic.rs`) are painted over the grammar's colours.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use oxide_editor::{EditorView, LineColors};
use oxide_render::Color;
use oxide_syntax::{DocSyntax, Grammar, Rope, SyntaxService};
use oxide_text::TextChange;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{Waker, theme};

use crate::profile::GrammarContribution;
use crate::semantic::{self, Rows};
use crate::syntax_theme::capture_color;

/// Files up to this many lines are parsed on the UI thread when they open
/// (~20 ms or less), so they're coloured on the first frame. Bigger ones
/// parse in the background (a 100k-line file takes ~200 ms).
const PARSE_NOW_LINES: usize = 5_000;

/// A document's highlighting, shared with its editor: the grammar's
/// (if it has one) with semantic tokens on top.
struct Colors {
    syntax: Option<Rc<RefCell<DocSyntax>>>,
    semantic: Rc<RefCell<Rows>>,
}

impl LineColors for Colors {
    fn line_colors(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<(Range<usize>, Color)>> {
        let mut out = match &self.syntax {
            Some(syntax) => {
                let syntax = syntax.borrow();
                let names = syntax.grammar().capture_names();
                syntax
                    .highlight_lines(rope, rows.clone())
                    .into_iter()
                    .map(|line| {
                        line.into_iter()
                            .filter_map(|s| {
                                capture_color(names[s.capture as usize]).map(|c| (s.bytes, c))
                            })
                            .collect()
                    })
                    .collect()
            }
            None => vec![Vec::new(); rows.len()],
        };
        let semantic = self.semantic.borrow();
        for (line, row) in out.iter_mut().zip(rows) {
            if let Some(top) = semantic.get(row) {
                *line = semantic::overlay(std::mem::take(line), top);
            }
        }
        out
    }
}

struct Doc {
    /// The parse, for documents with a grammar: (service id, syntax).
    parse: Option<(u64, Rc<RefCell<DocSyntax>>)>,
    semantic: Rc<RefCell<Rows>>,
}

pub struct Syntax {
    contributions: Vec<GrammarContribution>,
    /// Loaded grammars by contribution index.
    loaded: HashMap<usize, Option<Arc<Grammar>>>,
    service: Option<SyntaxService>,
    docs: HashMap<WidgetId, Doc>,
    next_id: u64,
    /// The last background parse time, for diagnostics.
    pub last_parse_ms: Option<f32>,
    /// The last semantic tokens round trip, likewise.
    pub last_semantic_ms: Option<f32>,
}

impl Syntax {
    pub fn new(contributions: Vec<GrammarContribution>) -> Self {
        Self {
            contributions,
            loaded: HashMap::new(),
            service: None,
            docs: HashMap::new(),
            next_id: 1,
            last_parse_ms: None,
            last_semantic_ms: None,
        }
    }

    fn grammar_for(&mut self, path: &Path) -> Option<Arc<Grammar>> {
        let ext = path.extension()?.to_str()?;
        let i = self
            .contributions
            .iter()
            .position(|c| c.extensions.contains(&ext))?;
        let make = self.contributions[i].make;
        self.loaded
            .entry(i)
            .or_insert_with(|| match make() {
                Ok(g) => Some(Arc::new(g)),
                Err(e) => {
                    eprintln!("grammar failed to load: {e}");
                    None
                }
            })
            .clone()
    }

    /// Each frame: open new documents, send edits, adopt finished parses.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        open_docs: &[(WidgetId, PathBuf)],
        changes: &HashMap<WidgetId, Vec<TextChange>>,
        waker: &Waker,
    ) {
        let service = &self.service;
        self.docs.retain(|id, d| {
            let keep = open_docs.iter().any(|(o, _)| o == id);
            if !keep && let (Some(s), Some((doc, _))) = (service, &d.parse) {
                s.close(*doc);
            }
            keep
        });
        for (id, path) in open_docs {
            if self.docs.contains_key(id) {
                continue;
            }
            let grammar = self.grammar_for(path);
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            let parse = grammar.map(|grammar| {
                let w = waker.clone();
                let service = self
                    .service
                    .get_or_insert_with(|| SyntaxService::new(move || w.wake()));
                let doc_id = self.next_id;
                self.next_id += 1;
                let mut syntax = DocSyntax::new(grammar.clone());
                let rope = editor.buffer.rope().clone();
                if rope.len_lines() <= PARSE_NOW_LINES
                    && let Some(tree) = syntax.parse_now(&rope, editor.buffer.version)
                {
                    service.adopt(doc_id, grammar, tree);
                } else {
                    service.open(doc_id, grammar, rope, editor.buffer.version);
                }
                (doc_id, Rc::new(RefCell::new(syntax)))
            });
            let semantic = Rc::new(RefCell::new(Rows::new()));
            editor.set_line_colors(Rc::new(Colors {
                syntax: parse.as_ref().map(|(_, s)| s.clone()),
                semantic: semantic.clone(),
            }));
            if parse.is_some() {
                let r = tree.frame(*id);
                tree.invalidate(r);
            }
            // Opened with the current text: this frame's changes are in it.
            self.docs.insert(*id, Doc { parse, semantic });
        }
        for (id, doc) in &self.docs {
            let Some(c) = changes.get(id) else { continue };
            semantic::edited(&mut doc.semantic.borrow_mut(), c);
            let (Some(service), Some((doc_id, syntax))) = (&self.service, &doc.parse) else {
                continue;
            };
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            syntax.borrow_mut().edited(editor.buffer.version, c);
            service.edit(
                *doc_id,
                editor.buffer.version,
                c.clone(),
                editor.buffer.rope().clone(),
            );
        }
        self.poll(tree);
    }

    /// Adopt finished parses and repaint the rows they changed.
    pub fn poll(&mut self, tree: &mut WidgetTree) {
        let Some(service) = &self.service else { return };
        for p in service.results() {
            let Some((&editor_id, syntax)) = self.docs.iter().find_map(|(id, d)| match &d.parse {
                Some((doc, syntax)) if *doc == p.doc => Some((id, syntax)),
                _ => None,
            }) else {
                continue;
            };
            if syntax.borrow_mut().parsed(p.version, p.tree) {
                self.last_parse_ms = Some(p.ms);
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor_id) {
                    let r = e.rows_rect(p.rows.clone());
                    tree.invalidate(r);
                }
            }
        }
    }

    /// New semantic tokens for an editor's document, matching its current
    /// text. Repaints only the rows whose colours changed.
    pub fn set_semantic(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        rows: Vec<Vec<(Range<usize>, &'static str)>>,
    ) {
        let Some(doc) = self.docs.get(&editor) else {
            return;
        };
        let new: Rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(r, name)| (r, capture_color(name).unwrap_or(theme::TEXT)))
                    .collect()
            })
            .collect();
        let old = std::mem::replace(&mut *doc.semantic.borrow_mut(), new);
        let new = doc.semantic.borrow();
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        // Runs of changed rows on screen (others are coloured when drawn).
        let empty = Vec::new();
        let changed = |i: usize| old.get(i).unwrap_or(&empty) != new.get(i).unwrap_or(&empty);
        let mut rects = Vec::new();
        let visible = e.visible_lines();
        let (mut i, n) = (visible.start, visible.end);
        while i < n {
            if !changed(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && changed(i) {
                i += 1;
            }
            rects.push(e.rows_rect(start..i));
        }
        for r in rects {
            tree.invalidate(r);
        }
    }
}
