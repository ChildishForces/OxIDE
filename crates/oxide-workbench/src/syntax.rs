//! Syntax highlighting for open documents (D-077): grammars contributed by
//! Language Profiles, parsed by `oxide-syntax`, coloured by the theme.
//!
//! The editor **pulls** colours for exactly the rows it draws
//! (`LineColors`). Small files are parsed when they open, so they're
//! coloured on the first frame; bigger ones parse on the syntax thread.
//! When a background parse lands, only the rows it changed are repainted.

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
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::profile::GrammarContribution;
use crate::syntax_theme::capture_color;

/// Files up to this many lines are parsed on the UI thread when they open
/// (~20 ms or less), so they're coloured on the first frame. Bigger ones
/// parse in the background (a 100k-line file takes ~200 ms).
const PARSE_NOW_LINES: usize = 5_000;

/// A document's syntax, shared with its editor.
struct Colors(Rc<RefCell<DocSyntax>>);

impl LineColors for Colors {
    fn line_colors(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<(Range<usize>, Color)>> {
        let syntax = self.0.borrow();
        let names = syntax.grammar().capture_names();
        syntax
            .highlight_lines(rope, rows)
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .filter_map(|s| capture_color(names[s.capture as usize]).map(|c| (s.bytes, c)))
                    .collect()
            })
            .collect()
    }
}

struct Doc {
    id: u64,
    syntax: Rc<RefCell<DocSyntax>>,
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
        if self.contributions.is_empty() {
            return;
        }
        let w = waker.clone();
        let service = self
            .service
            .get_or_insert_with(|| SyntaxService::new(move || w.wake()));
        self.docs.retain(|id, d| {
            let keep = open_docs.iter().any(|(o, _)| o == id);
            if !keep {
                service.close(d.id);
            }
            keep
        });
        for (id, path) in open_docs {
            if self.docs.contains_key(id) {
                continue;
            }
            let Some(grammar) = self.grammar_for(path) else {
                continue;
            };
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            let doc_id = self.next_id;
            self.next_id += 1;
            let mut syntax = DocSyntax::new(grammar.clone());
            let rope = editor.buffer.rope().clone();
            let service = self.service.as_ref().unwrap();
            if rope.len_lines() <= PARSE_NOW_LINES
                && let Some(tree) = syntax.parse_now(&rope, editor.buffer.version)
            {
                service.adopt(doc_id, grammar, tree);
            } else {
                service.open(doc_id, grammar, rope, editor.buffer.version);
            }
            let syntax = Rc::new(RefCell::new(syntax));
            editor.set_line_colors(Rc::new(Colors(syntax.clone())));
            let r = tree.frame(*id);
            tree.invalidate(r);
            // Opened with the current text: this frame's changes are in it.
            self.docs.insert(*id, Doc { id: doc_id, syntax });
        }
        let service = self.service.as_ref().unwrap();
        for (id, doc) in &self.docs {
            let Some(c) = changes.get(id) else { continue };
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            doc.syntax.borrow_mut().edited(editor.buffer.version, c);
            service.edit(
                doc.id,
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
            let Some((&editor_id, doc)) = self.docs.iter().find(|(_, d)| d.id == p.doc) else {
                continue;
            };
            if doc.syntax.borrow_mut().parsed(p.version, p.tree) {
                self.last_parse_ms = Some(p.ms);
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor_id) {
                    let r = e.rows_rect(p.rows.clone());
                    tree.invalidate(r);
                }
            }
        }
    }
}
