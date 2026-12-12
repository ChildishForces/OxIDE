//! Syntax highlighting for open documents (D-077): grammars contributed by
//! Language Profiles, parsed by `oxide-syntax`, coloured by the theme.
//!
//! The editor **pulls** colours for exactly the rows it draws
//! (`LineStyles`). Small files are parsed when they open, so they're
//! coloured on the first frame; bigger ones parse on the syntax thread.
//! When a background parse lands, only the rows it changed are repainted.
//!
//! Injected languages (D-080: Markdown in doc comments, code in macros)
//! are layers from `oxide-syntax`, painted over the document's own; the
//! grammars they need are found by name among the contributions. Semantic
//! tokens from the document's language server (D-078, `semantic.rs`) are
//! painted over all of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use oxide_editor::{EditorView, LineStyles, Scopes, SpanStyle};
use std::sync::OnceLock;

use oxide_syntax::{DocSyntax, Grammar, Languages, Rope, Symbol, SyntaxService};
use oxide_text::TextChange;
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::language::GrammarContribution;
use crate::semantic::{self, Rows};
use crate::syntax_theme::Highlight;

/// Files up to this many lines are parsed on the UI thread when they open,
/// so they're coloured on the first frame, if that takes at most
/// `PARSE_NOW_BUDGET`. Bigger or slower ones parse in the background (a
/// 100k-line file takes ~200 ms; 2,700 lines of Markdown took 108 ms,
/// D-209).
const PARSE_NOW_LINES: usize = 5_000;
const PARSE_NOW_BUDGET: std::time::Duration = std::time::Duration::from_millis(16);

/// A document's highlighting, shared with its editor: the grammar's
/// (if it has one) with semantic tokens on top.
struct Styles {
    syntax: Option<Rc<RefCell<DocSyntax>>>,
    semantic: Rc<RefCell<Rows>>,
    /// Annotators' styles (D-1797046249), over the server's.
    annotations: Rc<RefCell<Rows>>,
    /// Code the language server marks unused, inactive or deprecated
    /// (D-598), over everything else.
    marks: Rc<RefCell<Rows>>,
    /// Bumped with each new set of semantic tokens (D-299) or marks.
    semantic_gen: Rc<std::cell::Cell<u64>>,
    /// Bumped with each edit applied to the tree and the tokens.
    edits: Rc<std::cell::Cell<u64>>,
    /// Rows already worked out, for one state of the tree, the tokens and
    /// the theme (D-367): a row is asked for again whenever it's
    /// repainted (the rows under sticky headers on every scroll frame,
    /// the minimap's as well as the editor's), and each ask ran the
    /// grammar's queries, 60–90 µs a row.
    cache: RefCell<(StylesKey, HashMap<usize, RowStyles>)>,
}

/// What a [`Styles`]' rows depend on: parses adopted, semantic token
/// sets, edits applied, and the theme's generation.
type StylesKey = (u64, u64, u64, u64);
type RowStyles = Vec<(Range<usize>, SpanStyle)>;

impl Styles {
    fn key(&self) -> StylesKey {
        (
            self.syntax.as_ref().map_or(0, |s| s.borrow().parses()),
            self.semantic_gen.get(),
            self.edits.get(),
            oxide_ui::theme::generation(),
        )
    }

    /// `rows`, not from the cache.
    fn compute(&self, rope: &Rope, rows: Range<usize>) -> Vec<RowStyles> {
        let semantic = self.semantic.borrow();
        let annotations = self.annotations.borrow();
        let marks = self.marks.borrow();
        let (grammar, foreign) = self.grammar(rope, rows.clone());
        grammar
            .into_iter()
            .zip(foreign)
            .zip(rows)
            .map(|((line, foreign), row)| {
                let line = match semantic.get(row) {
                    Some(top) => {
                        // Not over another language injected (D-594): a
                        // server's "string" over SQL or a regex, its
                        // "comment" over a doc comment's Markdown.
                        let top: Vec<(Range<usize>, Highlight)> = top
                            .iter()
                            .filter(|(r, _)| {
                                !foreign.iter().any(|f| f.start < r.end && r.start < f.end)
                            })
                            .cloned()
                            .collect();
                        semantic::overlay(&line, &top, |below, top| top.over(below))
                    }
                    None => line,
                };
                let line = match annotations.get(row) {
                    Some(top) if !top.is_empty() => {
                        semantic::overlay(&line, top, |below, top| top.over(below))
                    }
                    _ => line,
                };
                let line = match marks.get(row) {
                    Some(top) if !top.is_empty() => {
                        semantic::overlay(&line, top, |below, top| top.over(below))
                    }
                    _ => line,
                };
                line.into_iter()
                    .map(|(r, h): (Range<usize>, Highlight)| (r, h.span_style()))
                    .collect()
            })
            .collect()
    }

    /// The grammar's styles for `rows`, with injected layers painted
    /// over (each keeps the colour below where it has none); and, per
    /// row, the spans of layers in another language than the document's
    /// (D-594).
    fn grammar(&self, rope: &Rope, rows: Range<usize>) -> (Rows, Vec<Vec<Range<usize>>>) {
        let Some(syntax) = &self.syntax else {
            return (vec![Vec::new(); rows.len()], vec![Vec::new(); rows.len()]);
        };
        let layers = syntax.borrow().highlight_layers(rope, rows.clone());
        let foreign = foreign_spans(&layers, rows.len());
        (
            crate::syntax_theme::layer_styles(layers, rows.len()),
            foreign,
        )
    }
}

/// Per row, the byte ranges of spans from layers in another language than
/// the first (the document's own; D-594).
pub fn foreign_spans(layers: &[oxide_syntax::Layer], rows: usize) -> Vec<Vec<Range<usize>>> {
    let mut out = vec![Vec::new(); rows];
    let Some(own) = layers.first().map(|l| l.grammar.name) else {
        return out;
    };
    for layer in layers.iter().skip(1).filter(|l| l.grammar.name != own) {
        for (row, spans) in out.iter_mut().zip(&layer.rows) {
            row.extend(spans.iter().map(|s| s.bytes.clone()));
        }
    }
    out
}

impl LineStyles for Styles {
    fn line_styles(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
        let key = self.key();
        let mut cache = self.cache.borrow_mut();
        if cache.0 != key || cache.1.len() > 20_000 {
            *cache = (key, HashMap::new());
        }
        // The rows not there yet, from the first to the last of them in
        // one go (a run of them is one query).
        let missing = |c: &HashMap<usize, RowStyles>, r: &usize| !c.contains_key(r);
        if let (Some(a), Some(b)) = (
            rows.clone().find(|r| missing(&cache.1, r)),
            rows.clone().rev().find(|r| missing(&cache.1, r)),
        ) {
            for (row, styles) in (a..b + 1).zip(self.compute(rope, a..b + 1)) {
                cache.1.insert(row, styles);
            }
        }
        rows.map(|r| cache.1.get(&r).cloned().unwrap_or_default())
            .collect()
    }

    /// Parses adopted plus semantic token sets: either changes colours.
    fn generation(&self) -> u64 {
        let parses = self.syntax.as_ref().map_or(0, |s| s.borrow().parses());
        parses.wrapping_add(self.semantic_gen.get() << 32)
    }
}

/// Styles for a text that doesn't change, from its parse: highlighted as
/// the editor draws it.
pub fn static_styles(doc: oxide_syntax::SyntaxDoc) -> Rc<dyn LineStyles> {
    Rc::new(StaticStyles(doc))
}

/// A parse of text that doesn't change, highlighted as it's drawn.
struct StaticStyles(oxide_syntax::SyntaxDoc);

impl LineStyles for StaticStyles {
    fn line_styles(&self, rope: &Rope, rows: Range<usize>) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
        let n = rows.len();
        crate::syntax_theme::layer_styles(self.0.highlight_layers(rope, rows), n)
            .into_iter()
            .map(|line| line.into_iter().map(|(r, h)| (r, h.span_style())).collect())
            .collect()
    }
}

/// Blocks for sticky headers (D-141), from the document's syntax tree.
struct DocScopes(Rc<RefCell<DocSyntax>>);

impl Scopes for DocScopes {
    fn scopes_at(&self, rope: &Rope, line: usize) -> Vec<(usize, usize)> {
        self.0.borrow().scopes_at(rope, line)
    }

    fn blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize)> {
        self.0.borrow().blocks_in(rope, lines)
    }

    fn doc_blocks_in(&self, rope: &Rope, lines: Range<usize>) -> Vec<(usize, usize, String)> {
        self.0.borrow().doc_blocks_in(rope, lines)
    }
}

struct Doc {
    /// The parse, for documents with a grammar: (service id, syntax).
    parse: Option<(u64, Rc<RefCell<DocSyntax>>)>,
    semantic: Rc<RefCell<Rows>>,
    annotations: Rc<RefCell<Rows>>,
    marks: Rc<RefCell<Rows>>,
    semantic_gen: Rc<std::cell::Cell<u64>>,
    /// Bumped as edits are applied (the styles' cache goes).
    edits: Rc<std::cell::Cell<u64>>,
}

/// A contributed grammar, loaded the first time it's needed (on any
/// thread: injections are resolved on the syntax thread).
struct Entry {
    names: Vec<&'static str>,
    extensions: Vec<&'static str>,
    make: crate::language::GrammarMaker,
    loaded: OnceLock<Option<Arc<Grammar>>>,
}

impl Entry {
    fn get(&self) -> Option<Arc<Grammar>> {
        self.loaded
            .get_or_init(|| match (self.make)() {
                Ok(g) => Some(Arc::new(g)),
                Err(e) => {
                    eprintln!("grammar failed to load: {e}");
                    None
                }
            })
            .clone()
    }
}

/// A grammar's icon for a symbol of a kind inside another (S22).
pub type SymbolIconFn = fn(&str, Option<&str>) -> Option<oxide_render::Icon>;

/// Files the Project view reads members of at most (S22).
const MEMBERS_MAX_BYTES: u64 = 512 * 1024;

pub struct Syntax {
    grammars: Arc<Vec<Entry>>,
    /// Finds grammars by injection language name.
    languages: Languages,
    service: Option<SyntaxService>,
    docs: HashMap<WidgetId, Doc>,
    next_id: u64,
    /// The last background parse time, for diagnostics.
    pub last_parse_ms: Option<f32>,
    /// Background parses adopted so far: what's worked out from trees
    /// (hints over declarations, D-481) keys on it.
    pub parses: u64,
    /// The last semantic tokens round trip, likewise.
    pub last_semantic_ms: Option<f32>,
}

impl Syntax {
    pub fn new(contributions: Vec<GrammarContribution>) -> Self {
        let grammars: Arc<Vec<Entry>> = Arc::new(
            contributions
                .into_iter()
                .map(|c| Entry {
                    names: c.names,
                    extensions: c.extensions,
                    make: c.make,
                    loaded: OnceLock::new(),
                })
                .collect(),
        );
        let all = grammars.clone();
        let languages = Languages::new(move |name| {
            all.iter()
                .find(|e| e.names.iter().any(|n| n.eq_ignore_ascii_case(name)))?
                .get()
        });
        // Compile the grammars' queries now, off the UI thread (Rust's take
        // 12 ms): the window takes longer than that to appear, so the first
        // frame finds them loaded (D-206). One the UI needs first waits for
        // this load rather than repeating it.
        if !grammars.is_empty() {
            let warm = grammars.clone();
            let _ = std::thread::Builder::new()
                .name("grammars".into())
                .spawn(move || warm.iter().for_each(|e| drop(e.get())));
        }
        Self {
            grammars,
            languages,
            service: None,
            docs: HashMap::new(),
            next_id: 1,
            last_parse_ms: None,
            parses: 0,
            last_semantic_ms: None,
        }
    }

    /// A file's grammar by its path, on any thread, and the languages
    /// grammars inject (D-725: spelling's comments and strings).
    pub fn grammar_finder(&self) -> (crate::spell::GrammarFor, Languages) {
        let grammars = self.grammars.clone();
        let find: crate::spell::GrammarFor = Arc::new(move |path: &Path| {
            let ext = crate::language::file_ext(path)?;
            grammars
                .iter()
                .find(|e| e.extensions.contains(&ext.as_str()))?
                .get()
        });
        (find, self.languages.clone())
    }

    /// Whether a grammar highlights `path`'s files (without loading it).
    pub fn has_grammar(&self, path: &Path) -> bool {
        crate::language::file_ext(path).is_some_and(|ext| {
            self.grammars
                .iter()
                .any(|e| e.extensions.contains(&ext.as_str()))
        })
    }

    /// The Project view's Show Members (S22): files whose grammar has
    /// symbols, and reading a file's from its text (parsed then, when it's
    /// expanded), their icons from `icons` (a grammar's name and its icon
    /// for a symbol of a kind in another).
    pub fn members_of(
        &self,
        icons: Vec<(&'static str, SymbolIconFn)>,
    ) -> oxide_ui::tree::MembersOf {
        let grammars = self.grammars.clone();
        let find = move |name: &str| -> Option<Arc<Grammar>> {
            let ext = crate::language::file_ext(Path::new(name))?;
            grammars
                .iter()
                .find(|e| e.extensions.contains(&ext.as_str()))?
                .get()
                .filter(|g| g.has_symbols())
        };
        let find = Arc::new(find);
        let languages = self.languages.clone();
        let f = find.clone();
        oxide_ui::tree::MembersOf {
            applies: Arc::new(move |name: &str| f(name).is_some()),
            read: Arc::new(move |path: &Path| {
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                    return Vec::new();
                };
                let Some(g) = find(&name) else {
                    return Vec::new();
                };
                // Big files aren't read (as the outline's limits).
                match std::fs::metadata(path) {
                    Ok(m) if m.len() <= MEMBERS_MAX_BYTES => {}
                    _ => return Vec::new(),
                }
                let Ok(text) = std::fs::read_to_string(path) else {
                    return Vec::new();
                };
                let rope = Rope::from_str(&text);
                let doc = oxide_syntax::SyntaxDoc::new(g.clone(), &languages, &rope);
                let icon = |kind: &str, parent: Option<&str>| {
                    icons
                        .iter()
                        .filter(|(n, _)| *n == g.name)
                        .find_map(|(_, f)| f(kind, parent))
                };
                fn walk(
                    doc: &oxide_syntax::SyntaxDoc,
                    rope: &Rope,
                    parent: Option<usize>,
                    depth: usize,
                    icon: &dyn Fn(&str, Option<&str>) -> Option<oxide_render::Icon>,
                ) -> Vec<oxide_ui::tree::Member> {
                    if depth > 3 {
                        return Vec::new();
                    }
                    doc.symbol_children(rope, parent)
                        .into_iter()
                        .map(|s| oxide_ui::tree::Member {
                            icon: icon(s.kind, s.parent_kind),
                            children: walk(doc, rope, Some(s.start), depth + 1, icon),
                            label: s.label,
                            line: s.line as u32,
                        })
                        .collect()
                }
                walk(&doc, &rope, None, 0, &icon)
            }),
        }
    }

    fn grammar_for(&self, path: &Path) -> Option<Arc<Grammar>> {
        let ext = crate::language::file_ext(path)?;
        let ext = ext.as_str();
        self.grammars
            .iter()
            .find(|e| e.extensions.contains(&ext))?
            .get()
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
        let mut opened = Vec::new();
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
                let languages = self.languages.clone();
                let service = self
                    .service
                    .get_or_insert_with(|| SyntaxService::new(languages, move || w.wake()));
                let doc_id = self.next_id;
                self.next_id += 1;
                let mut syntax = DocSyntax::new(grammar.clone(), self.languages.clone());
                let rope = editor.buffer.rope().clone();
                if rope.len_lines() <= PARSE_NOW_LINES
                    && let Some((tree, injections)) =
                        syntax.parse_now(&rope, editor.buffer.version(), PARSE_NOW_BUDGET)
                {
                    service.adopt(doc_id, grammar, tree, injections);
                } else {
                    service.open(doc_id, grammar, rope, editor.buffer.version());
                }
                (doc_id, Rc::new(RefCell::new(syntax)))
            });
            let semantic = Rc::new(RefCell::new(Rows::new()));
            let annotations = Rc::new(RefCell::new(Rows::new()));
            let marks = Rc::new(RefCell::new(Rows::new()));
            let semantic_gen: Rc<std::cell::Cell<u64>> = Rc::default();
            let edits: Rc<std::cell::Cell<u64>> = Rc::default();
            editor.set_line_styles(Rc::new(Styles {
                syntax: parse.as_ref().map(|(_, s)| s.clone()),
                semantic: semantic.clone(),
                annotations: annotations.clone(),
                marks: marks.clone(),
                semantic_gen: semantic_gen.clone(),
                edits: edits.clone(),
                cache: Default::default(),
            }));
            if let Some((_, s)) = &parse {
                editor.set_scopes(Rc::new(DocScopes(s.clone())));
                // Code blocks in rendered doc comments (D-215).
                editor.set_doc_styler(self.code_styler());
            }
            if parse.is_some() {
                let r = tree.frame(*id);
                tree.invalidate(r);
            }
            // Opened with the current text: this frame's changes are in it,
            // and applied again they'd put the tree a step ahead of its
            // text, which garbles every re-parse after (D-205).
            self.docs.insert(
                *id,
                Doc {
                    parse,
                    semantic,
                    annotations,
                    marks,
                    semantic_gen,
                    edits,
                },
            );
            opened.push(*id);
        }
        for (id, doc) in &self.docs {
            if opened.contains(id) {
                continue;
            }
            let Some(c) = changes.get(id) else { continue };
            doc.edits.set(doc.edits.get() + 1);
            semantic::edited(&mut doc.semantic.borrow_mut(), c);
            semantic::edited(&mut doc.annotations.borrow_mut(), c);
            semantic::edited(&mut doc.marks.borrow_mut(), c);
            let (Some(service), Some((doc_id, syntax))) = (&self.service, &doc.parse) else {
                continue;
            };
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            syntax.borrow_mut().edited(editor.buffer.version(), c);
            service.edit(
                *doc_id,
                editor.buffer.version(),
                c.clone(),
                editor.buffer.rope().clone(),
            );
        }
        self.poll(tree);
    }

    /// Extend Selection's steps around `range` (bytes) in `editor`'s
    /// document, smallest first (D-251).
    pub fn selection_ranges(&self, editor: WidgetId, range: Range<usize>) -> Vec<Range<usize>> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().selection_ranges(range))
            .unwrap_or_default()
    }

    /// Where the local variable declared by the name at `name` (bytes) in
    /// `editor`'s document lives to (a byte), if it is one (S23).
    pub fn variable_scope_end(&self, editor: WidgetId, name: Range<usize>) -> Option<usize> {
        let d = self.docs.get(&editor)?;
        let (_, s) = d.parse.as_ref()?;
        s.borrow().variable_scope_end(name)
    }

    /// Move Statement's line blocks for `line` in `editor`'s document
    /// (D-251).
    pub fn statement_swap(
        &self,
        editor: WidgetId,
        rope: &Rope,
        line: usize,
        down: bool,
    ) -> Option<(
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    )> {
        let d = self.docs.get(&editor)?;
        let (_, s) = d.parse.as_ref()?;
        s.borrow().statement_swap(rope, line, down)
    }

    /// The symbols around byte `at` in `editor`'s document (D-143).
    pub fn symbols_at(&self, editor: WidgetId, rope: &Rope, at: usize) -> Vec<Symbol> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().symbols_at(rope, at))
            .unwrap_or_default()
    }

    /// The symbols directly inside the one starting at byte `parent` in
    /// `editor`'s document (its top level for `None`).
    pub fn symbol_children(
        &self,
        editor: WidgetId,
        rope: &Rope,
        parent: Option<usize>,
    ) -> Vec<Symbol> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().symbol_children(rope, parent))
            .unwrap_or_default()
    }

    /// Where `editor`'s functions and containers start, in bytes (Next /
    /// Previous Method, D-587).
    pub fn method_starts(&self, editor: WidgetId, rope: &Rope) -> Vec<usize> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().method_starts(rope))
            .unwrap_or_default()
    }

    /// Where method separators go in `editor` (D-589): its functions' and
    /// containers' first lines.
    pub fn method_head_lines(&self, editor: WidgetId, rope: &Rope) -> Vec<usize> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().method_head_lines(rope))
            .unwrap_or_default()
    }

    /// The name of `editor`'s grammar (to find its language's symbol
    /// icons).
    pub fn grammar_name(&self, editor: WidgetId) -> Option<&'static str> {
        self.docs
            .get(&editor)
            .and_then(|d| d.parse.as_ref())
            .map(|(_, s)| s.borrow().grammar().name)
    }

    /// Highlights code blocks in documentation popups with the
    /// contributed grammars (by language name; `rust`, `markdown`, …).
    /// What's comment and string in a file (Find in Files' search
    /// context, D-199), on any thread: per line, the byte ranges whose
    /// captures start `comment`, or `string` or `character` (injected
    /// languages' too). Files with no grammar are all code.
    pub fn classifier(&self) -> crate::find_in_files::Classifier {
        use crate::find_in_files::Region;
        let languages = self.languages.clone();
        Arc::new(move |path: &Path, text: &str| {
            crate::language::note_first_line(path, text);
            let ext = crate::language::file_ext(path);
            let ext = ext.as_deref().unwrap_or("");
            let Some(grammar) = languages.get(ext) else {
                return Vec::new();
            };
            let rope = Rope::from_str(text);
            let doc = oxide_syntax::SyntaxDoc::new(grammar, &languages, &rope);
            let n = rope.len_lines();
            let mut out: Vec<Vec<(std::ops::Range<usize>, Region)>> = vec![Vec::new(); n];
            for layer in doc.highlight_layers(&rope, 0..n) {
                let names = layer.grammar.capture_names();
                for (line, spans) in out.iter_mut().zip(layer.rows) {
                    for s in spans {
                        let name = names[s.capture as usize];
                        let region = if name.starts_with("comment") {
                            Region::Comment
                        } else if name.starts_with("string") || name.starts_with("character") {
                            Region::String
                        } else {
                            continue;
                        };
                        line.push((s.bytes, region));
                    }
                }
            }
            out
        })
    }

    /// [`code_styler`](Self::code_styler)'s work for any thread (D-838):
    /// the text's highlight layers by extension (none without a grammar),
    /// mapped to colours by the caller on the UI thread.
    pub fn highlighter(&self) -> crate::console::Highlighter {
        let languages = self.languages.clone();
        Arc::new(move |lang: &str, code: &str| {
            let Some(grammar) = languages.get(if lang.is_empty() { "text" } else { lang }) else {
                return Vec::new();
            };
            let rope = Rope::from_str(code);
            let doc = oxide_syntax::SyntaxDoc::new(grammar, &languages, &rope);
            doc.highlight_layers(&rope, 0..rope.len_lines())
        })
    }

    /// A snippet's highlight layers (its grammar's, then injections') and
    /// its row count, for the grammar answering to `lang`; `None` without
    /// one. The documentation's export colours its code with them
    /// (D-1046).
    pub fn snippet_layers(
        &self,
        lang: &str,
        code: &str,
    ) -> Option<(Vec<oxide_syntax::Layer>, usize)> {
        let grammar = self.languages.get(lang)?;
        let rope = Rope::from_str(code);
        let doc = oxide_syntax::SyntaxDoc::new(grammar, &self.languages, &rope);
        let rows = rope.len_lines();
        Some((doc.highlight_layers(&rope, 0..rows), rows))
    }

    pub fn code_styler(&self) -> oxide_ui::kit::widgets::CodeStyler {
        let languages = self.languages.clone();
        Rc::new(move |lang: &str, code: &str| {
            let Some(grammar) = languages.get(if lang.is_empty() { "text" } else { lang }) else {
                return Vec::new();
            };
            let rope = Rope::from_str(code);
            let doc = oxide_syntax::SyntaxDoc::new(grammar, &languages, &rope);
            let rows = 0..rope.len_lines();
            let n = rows.len();
            crate::syntax_theme::layer_styles(doc.highlight_layers(&rope, rows), n)
                .into_iter()
                .map(|line| line.into_iter().map(|(r, h)| (r, h.span_style())).collect())
                .collect()
        })
    }

    /// [`parse_elsewhere`](Self::parse_elsewhere) as a function to keep (a
    /// diff's, D-299): by extension, `wake` called when each parse is done;
    /// `None` without a grammar, or past 100,000 lines.
    #[allow(clippy::type_complexity)]
    pub fn parser(
        &self,
    ) -> impl Fn(
        &str,
        Rope,
        Box<dyn Fn() + Send>,
    ) -> Option<std::sync::mpsc::Receiver<oxide_syntax::SyntaxDoc>>
    + 'static {
        let languages = self.languages.clone();
        move |ext, rope, wake| {
            if rope.len_lines() >= 100_000 {
                return None;
            }
            let grammar = languages.get(ext)?;
            let languages = languages.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("diff-parse".into())
                .spawn(move || {
                    let _ = tx.send(oxide_syntax::SyntaxDoc::new(grammar, &languages, &rope));
                    wake();
                })
                .ok()?;
            Some(rx)
        }
    }

    /// Parse a read-only text (Find in Files' preview) on a worker, by
    /// language name or extension; `wake` when it's done. Its styles
    /// ([`static_styles`]) are highlighted a row at a time as the editor
    /// draws them (D-208). `None` without a grammar for it.
    pub fn parse_elsewhere(
        &self,
        lang: &str,
        rope: Rope,
        wake: impl Fn() + Send + 'static,
    ) -> Option<std::sync::mpsc::Receiver<oxide_syntax::SyntaxDoc>> {
        let grammar = self.languages.get(lang)?;
        let languages = self.languages.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("preview-parse".into())
            .spawn(move || {
                let _ = tx.send(oxide_syntax::SyntaxDoc::new(grammar, &languages, &rope));
                wake();
            })
            .ok()?;
        Some(rx)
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
            if syntax.borrow_mut().parsed(p.version, p.tree, p.injections) {
                self.last_parse_ms = Some(p.ms);
                self.parses += 1;
                // Repaint the visible rows whose styles changed (the
                // parse's own changed rows can miss some).
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor_id) {
                    let mut rects = e.restyle();
                    // The minimap's colours too, beyond the view (D-147).
                    rects.extend(e.styles_changed());
                    for r in rects {
                        tree.invalidate(r);
                    }
                }
            }
        }
    }

    /// New semantic tokens for an editor's document, matching its current
    /// text. Repaints only the rows whose colours changed.
    pub fn set_semantic(&mut self, tree: &mut WidgetTree, editor: WidgetId, rows: Rows) {
        let Some(doc) = self.docs.get(&editor) else {
            return;
        };
        let old = std::mem::replace(&mut *doc.semantic.borrow_mut(), rows);
        doc.semantic_gen.set(doc.semantic_gen.get() + 1);
        let new = doc.semantic.borrow();
        repaint_changed(tree, editor, &old, &new);
    }

    /// Annotators' styles for an editor's document, matching its current
    /// text (D-1797046249): the rows whose styles changed repainted.
    pub fn set_annotations(&mut self, tree: &mut WidgetTree, editor: WidgetId, rows: Rows) {
        let Some(doc) = self.docs.get(&editor) else {
            return;
        };
        if *doc.annotations.borrow() == rows {
            return;
        }
        let old = std::mem::replace(&mut *doc.annotations.borrow_mut(), rows);
        doc.semantic_gen.set(doc.semantic_gen.get() + 1);
        let new = doc.annotations.borrow();
        repaint_changed(tree, editor, &old, &new);
    }

    /// What annotators need of an editor's document (D-1797046249):
    /// `None` while it isn't open here or an edit waits for its re-parse
    /// (annotate when the parse lands); else its tree with the version it
    /// was parsed from and the grammar's name, or `Some(None)` for a
    /// document without a grammar.
    #[allow(clippy::type_complexity)]
    pub fn annotation_tree(
        &self,
        editor: WidgetId,
    ) -> Option<Option<(oxide_syntax::tree_sitter::Tree, u64, &'static str)>> {
        let doc = self.docs.get(&editor)?;
        let Some((_, syntax)) = &doc.parse else {
            return Some(None);
        };
        let syntax = syntax.borrow();
        let (tree, version) = syntax.fresh_tree()?;
        Some(Some((tree, version, syntax.grammar().name)))
    }

    /// Code the language server marks unused, inactive or deprecated, for
    /// an editor's document (D-598): its rows repainted if they changed.
    pub fn set_marks(&mut self, tree: &mut WidgetTree, editor: WidgetId, rows: Rows) {
        let Some(doc) = self.docs.get(&editor) else {
            return;
        };
        if *doc.marks.borrow() == rows {
            return;
        }
        let old = std::mem::replace(&mut *doc.marks.borrow_mut(), rows);
        doc.semantic_gen.set(doc.semantic_gen.get() + 1);
        let new = doc.marks.borrow();
        repaint_changed(tree, editor, &old, &new);
    }
}

/// Repaint the rows on screen whose styles changed from `old` to `new`.
fn repaint_changed(tree: &mut WidgetTree, editor: WidgetId, old: &Rows, new: &Rows) {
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
    // The minimap's colours (D-147).
    rects.extend(e.styles_changed());
    for r in rects {
        tree.invalidate(r);
    }
}
