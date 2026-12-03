//! Hover documentation and Quick Documentation (D-085): the mouse resting
//! on a word for half a second, or F1 at the caret, asks the language
//! server and shows its Markdown in kit's `DocPopup` under the word.
//!
//! The popup closes when the text, caret or scroll changes, on Escape and
//! on a click elsewhere. Moving the mouse away closes it only after a
//! grace period, and never while the mouse is over it: the way from the
//! word to the popup crosses other words. Links in it work: web links open
//! in the browser, `file://` links in the editor.

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::Location;
use oxide_render::Rect;
use oxide_ui::kit::widgets::{CodeStyler, doc_popup};
use oxide_ui::kit::{Placement, WidgetId, WidgetTree};

use crate::analysis::Analysis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The mouse rested on a word.
    Mouse,
    /// Quick Documentation (F1) at the caret.
    Caret,
    /// ⌘ held over a link (S19, IntelliJ's): its declaration only.
    Link,
    /// For the Documentation tool window (S23).
    Window,
}

/// What ⌘-hover shows (S19): the declaration, a hover's first code
/// block, else its first paragraph.
pub fn declaration_only(markdown: &str) -> String {
    let mut lines = markdown.lines();
    let mut out = Vec::new();
    while let Some(l) = lines.next() {
        if l.trim_start().starts_with("```") {
            out.push(l);
            for l in lines.by_ref() {
                out.push(l);
                if l.trim_start().starts_with("```") {
                    break;
                }
            }
            return out.join("\n");
        }
    }
    markdown
        .split("\n\n")
        .find(|p| !p.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// What the editor looked like when the popup opened.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    version: u64,
    caret: usize,
    scroll: (f32, f32),
}

impl Seen {
    fn of(e: &EditorView) -> Self {
        Self {
            version: e.buffer.version(),
            caret: e.buffer.caret(),
            scroll: (e.scroll_x, e.scroll_y),
        }
    }
}

/// How long the mouse may be off both the word and the popup before a
/// hover popup closes.
const GRACE: Duration = oxide_ui::theme::motion::HOVER_GRACE;

struct Open {
    popup: WidgetId,
    source: Source,
    /// What it shows.
    markdown: String,
    editor: WidgetId,
    /// The word it's about (chars), for mouse hovers.
    word: Option<Range<usize>>,
    seen: Seen,
    /// Since when the mouse has been off the word and the popup.
    away_since: Option<Instant>,
    /// The name hovered, and where it's defined (asked for when the popup
    /// opens): ⌘-clicked names in the popup are found near there.
    name: String,
    def: Option<Location>,
    def_tag: Option<u64>,
    /// A ⌘-click lookup in flight.
    click_tag: Option<u64>,
    /// The hovered name was ⌘-clicked before its definition arrived.
    go_to_def: bool,
    /// Where it was hovered: the editor's document and line.
    hover_uri: Option<String>,
    hover_line: u32,
    /// A ⌘-clicked name and the places still to try for it (document,
    /// position), best first.
    clicked: String,
    candidates: Vec<(String, (u32, u32))>,
}

#[derive(Default)]
pub struct Hover {
    open: Option<Open>,
    /// F1 asked for this editor.
    quick_doc: Option<WidgetId>,
    /// The Documentation tool window asked for this editor (S23).
    window: Option<WidgetId>,
    /// Its answer: the documentation, or `None` for none found.
    pub docked: Option<Option<String>>,
    /// ⌘-hover's link resolved (S19): its editor and place, to show its
    /// declaration.
    link: Option<(WidgetId, usize)>,
    /// The request in flight: editor, char, source, word under the mouse.
    pending: Option<(WidgetId, usize, Source, Option<Range<usize>>)>,
    /// Links clicked in the popup.
    clicked: Rc<RefCell<Vec<String>>>,
    /// Identifiers ⌘-clicked in the popup.
    words: Rc<RefCell<Vec<String>>>,
    /// Where to go: a file and an LSP position (from a `file://` link's
    /// `#L12`, or a ⌘-clicked identifier's declaration).
    pub navigate: Option<(PathBuf, Option<(u32, u32)>)>,
}

/// A ⌘-clicked name near line `line` of `text` (the hovered item's
/// declaration, its signature or the doc comment above it): the closest
/// whole-word occurrence, as (line, UTF-16 column).
#[cfg(test)]
fn find_near(text: &str, word: &str, line: u32) -> Option<(u32, u32)> {
    find_all_near(text, word, line, 1).first().copied()
}

/// The `limit` whole-word occurrences of `word` closest to `line` (below
/// before above), as (line, UTF-16 column).
fn find_all_near(text: &str, word: &str, line: u32, limit: usize) -> Vec<(u32, u32)> {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let lines: Vec<&str> = text.lines().collect();
    let line = line as usize;
    let lo = line.saturating_sub(60);
    let hi = (line + 30).min(lines.len());
    let mut found: Vec<(usize, (u32, u32))> = Vec::new();
    for (l, text) in lines.iter().enumerate().take(hi).skip(lo) {
        for (at, _) in text.match_indices(word) {
            let before = text[..at].chars().next_back();
            let after = text[at + word.len()..].chars().next();
            if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
                continue;
            }
            // Below the declaration (its signature) before above it (docs).
            let distance = if l >= line {
                (l - line) * 2
            } else {
                (line - l) * 2 + 1
            };
            let col = text[..at].encode_utf16().count() as u32;
            found.push((distance, (l as u32, col)));
        }
    }
    found.sort_by_key(|(d, _)| *d);
    found.into_iter().take(limit).map(|(_, p)| p).collect()
}

/// Where to try resolving `word` ⌘-clicked in a popup, best first: near
/// the hovered item's declaration `def`, then near where it was `hovered`
/// (both (document, line)).
fn places_for(
    word: &str,
    def: Option<(&str, u32)>,
    hovered: Option<(&str, u32)>,
    text_of: &dyn Fn(&std::path::Path) -> Option<String>,
) -> Vec<(String, (u32, u32))> {
    let near = |uri: &str, line: u32| -> Vec<(String, (u32, u32))> {
        oxide_lsp::uri_to_path(uri)
            .and_then(|p| text_of(&p))
            .map(|t| {
                find_all_near(&t, word, line, 3)
                    .into_iter()
                    .map(|at| (uri.to_string(), at))
                    .collect()
            })
            .unwrap_or_default()
    };
    def.into_iter()
        .chain(hovered)
        .flat_map(|(uri, line)| near(uri, line))
        .collect()
}

fn place_of(l: &Location) -> Option<(PathBuf, Option<(u32, u32)>)> {
    Some((
        oxide_lsp::uri_to_path(&l.uri)?,
        Some((l.range.start.line, l.range.start.character)),
    ))
}

impl Hover {
    /// Quick Documentation at `editor`'s caret, on the next frame.
    pub fn quick_doc(&mut self, editor: WidgetId) {
        self.quick_doc = Some(editor);
    }

    /// ⌘ held over a name that resolves (S19): its declaration in a small
    /// popup, on the next frame.
    pub fn link_info(&mut self, editor: WidgetId, at: usize) {
        self.link = Some((editor, at));
    }

    /// Documentation at `editor`'s caret for the Documentation tool
    /// window, on the next frame (S23).
    pub fn window_doc(&mut self, editor: WidgetId) {
        self.window = Some(editor);
    }

    #[cfg(test)]
    pub fn take_window_ask(&mut self) -> Option<WidgetId> {
        self.window.take()
    }

    /// Follow a link clicked elsewhere (the Documentation tool window) as
    /// one clicked in the popup.
    pub fn open_link(&mut self, url: String) {
        self.clicked.borrow_mut().push(url);
    }

    /// Quick Documentation's popup, if it's up: closed, and what it showed
    /// (F1 pressed again moves it to the Documentation tool window).
    pub fn take_caret_popup(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let o = self.open.as_ref()?;
        if o.source != Source::Caret || !tree.is_overlay(o.popup) {
            return None;
        }
        let md = o.markdown.clone();
        self.close(tree);
        Some(md)
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(o) = self.open.take() {
            tree.close_overlay(o.popup);
        }
    }

    /// Each frame, after the analysis sync: close a stale popup, ask for
    /// docs, and show answers. Returns a message for the status bar (F1
    /// on nothing).
    pub fn run(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        styler: &CodeStyler,
        active: Option<WidgetId>,
        text_of: &dyn Fn(&std::path::Path) -> Option<String>,
    ) -> Option<String> {
        self.close_if_stale(tree);
        // A ⌘-click from the popup that's done (jumped, or found nothing)
        // dismisses it, as in IntelliJ.
        if let Some(msg) = self.follow_words(analysis, text_of) {
            self.close(tree);
            return Some(msg);
        }
        if self.navigate.is_some() {
            self.close(tree);
        }
        let urls: Vec<String> = self.clicked.borrow_mut().drain(..).collect();
        for url in urls {
            if let Some(file) = url.strip_prefix("file://") {
                let (path, frag) = file.split_once('#').unwrap_or((file, ""));
                let line = frag
                    .strip_prefix('L')
                    .and_then(|l| l.split('-').next()?.parse::<u32>().ok())
                    .map(|l| l.saturating_sub(1));
                self.navigate = Some((PathBuf::from(path), line.map(|l| (l, 0))));
                self.close(tree);
            } else if !oxide_ui::open_url(&url) {
                return Some(format!("Can't open {url}"));
            }
        }
        // Ask.
        let caret_ask = match (self.quick_doc.take(), self.window.take()) {
            (Some(e), window) => {
                self.window = window;
                Some((e, Source::Caret))
            }
            (None, Some(e)) => Some((e, Source::Window)),
            _ => None,
        };
        if let Some((editor, source)) = caret_ask
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            // Right after a word (having just typed it) counts as on it.
            let caret = e.buffer.caret();
            let at = {
                let rope = e.buffer.rope();
                let is_word = |c: char| c.is_alphanumeric() || c == '_';
                if caret < rope.len_chars() && is_word(rope.char(caret)) {
                    caret
                } else {
                    caret.saturating_sub(1)
                }
            };
            if !analysis.hover(tree, editor, at) {
                // Following the caret says nothing about files without one.
                return (source == Source::Caret)
                    .then(|| "No language server for this file".into());
            }
            self.pending = Some((editor, at, source, None));
        } else if let Some((editor, at)) = self.link.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let word = e.hovered_word();
            if analysis.hover(tree, editor, at) {
                self.pending = Some((editor, at, Source::Link, word));
            }
        } else if let Some(editor) = active
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && let Some(at) = e.hover_request(Instant::now())
        {
            let word = e.hovered_word();
            if analysis.hover(tree, editor, at) {
                self.pending = Some((editor, at, Source::Mouse, word));
            }
        }
        // Show.
        let (editor, at, markdown, range) = analysis.hover_result.take()?;
        let (want_editor, want_at, source, word) = self.pending.take()?;
        if (editor, at) != (want_editor, want_at) {
            return None;
        }
        if source == Source::Window {
            self.docked = Some(markdown.filter(|m| !m.trim().is_empty()));
            return None;
        }
        let Some(markdown) = markdown else {
            return (source == Source::Caret).then(|| "No documentation found".to_string());
        };
        let markdown = if source == Source::Link {
            declaration_only(&markdown)
        } else {
            markdown
        };
        if markdown.trim().is_empty() {
            return None;
        }
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        // The mouse moved on while we asked.
        if source != Source::Caret && e.hovered_word() != word {
            return None;
        }
        let seen = Seen::of(e);
        let anchor = e.char_rect(range.clone().map_or(at, |r| r.start));
        let name = range
            .map(|r| e.buffer.rope().slice(r).to_string())
            .unwrap_or_default();
        let pos = e.buffer.utf16_position(at);
        self.close(tree);
        let clicked = self.clicked.clone();
        let on_link: doc_popup::OnLink =
            Rc::new(move |u: &str| clicked.borrow_mut().push(u.into()));
        let mut doc = doc_popup::DocPopup::new(&markdown, Some(styler));
        let words = self.words.clone();
        doc.on_word = Some(Rc::new(move |w: &str| words.borrow_mut().push(w.into())));
        let popup = doc_popup::show_with(tree, doc, Some(on_link), anchor, Placement::Below);
        let hover_uri = analysis.uri_of(editor);
        let def_tag = hover_uri
            .as_ref()
            .and_then(|uri| analysis.lookup(editor, uri, pos));
        self.open = Some(Open {
            popup,
            source,
            markdown: markdown.clone(),
            editor,
            word: (source != Source::Caret).then_some(word).flatten(),
            seen,
            away_since: None,
            name,
            def: None,
            def_tag,
            click_tag: None,
            go_to_def: false,
            hover_uri,
            hover_line: pos.0,
            clicked: String::new(),
            candidates: Vec::new(),
        });
        None
    }

    /// ⌘-clicked identifiers in the popup: the hovered name goes to its
    /// definition; another is found near that definition (in its
    /// signature or docs) and looked up there.
    fn follow_words(
        &mut self,
        analysis: &mut Analysis,
        text_of: &dyn Fn(&std::path::Path) -> Option<String>,
    ) -> Option<String> {
        let Some(o) = self.open.as_mut() else {
            self.words.borrow_mut().clear();
            return None;
        };
        let mut navigate = None;
        let mut message = None;
        for (tag, locations) in std::mem::take(&mut analysis.lookup_results) {
            if Some(tag) == o.def_tag {
                o.def = locations.first().cloned();
                if std::mem::take(&mut o.go_to_def) {
                    navigate = o.def.as_ref().and_then(place_of);
                }
            } else if Some(tag) == o.click_tag {
                match locations.first() {
                    Some(l) => {
                        navigate = place_of(l);
                        o.candidates.clear();
                    }
                    // Nothing there: try the next place.
                    None => match o.candidates.pop() {
                        Some((uri, at)) => o.click_tag = analysis.lookup(o.editor, &uri, at),
                        None => message = Some(format!("Cannot find declaration of {}", o.clicked)),
                    },
                }
            }
        }
        for w in self.words.borrow_mut().drain(..) {
            if w == o.name {
                match &o.def {
                    Some(d) => navigate = place_of(d),
                    None => o.go_to_def = true,
                }
                continue;
            }
            // Places to resolve the name, best first: near the hovered
            // item's declaration (its signature, its docs), then near where
            // it was hovered in your own code (`StatusCode::NOT_FOUND`: the
            // constant is declared by a macro, but `StatusCode` is right
            // there in the code you hovered).
            let def = o.def.as_ref().map(|d| (d.uri.as_str(), d.range.start.line));
            let hovered = o.hover_uri.as_deref().map(|u| (u, o.hover_line));
            let mut places = places_for(&w, def, hovered, text_of);
            places.reverse(); // popped from the end
            o.clicked = w.clone();
            o.candidates = places;
            match o.candidates.pop() {
                Some((uri, at)) => o.click_tag = analysis.lookup(o.editor, &uri, at),
                None => message = Some(format!("Cannot find declaration of {w}")),
            }
        }
        if navigate.is_some() {
            self.navigate = navigate;
        }
        message
    }

    fn close_if_stale(&mut self, tree: &mut WidgetTree) {
        let Some(o) = &self.open else { return };
        if !tree.is_overlay(o.popup) {
            self.open = None; // Escape or a click elsewhere
            return;
        }
        let popup = o.popup;
        let over_popup = tree.hovered() == Some(popup);
        let (changed, off_word) = match tree.get_mut_quiet::<EditorView>(o.editor) {
            None => (true, true),
            Some(e) => (
                Seen::of(e) != o.seen,
                o.word
                    .as_ref()
                    .is_some_and(|w| e.hovered_word().as_ref() != Some(w)),
            ),
        };
        if changed {
            self.close(tree);
            return;
        }
        let o = self.open.as_mut().unwrap();
        if over_popup || !off_word {
            o.away_since = None;
            return;
        }
        // Off the word and the popup: close after the grace period, waking
        // then (a one-pixel repaint) in case nothing else happens.
        let now = Instant::now();
        let since = *o.away_since.get_or_insert(now);
        if now.duration_since(since) >= GRACE {
            self.close(tree);
        } else {
            let f = tree.frame(popup);
            tree.invalidate_at(Rect::new(f.x, f.y, 1.0, 1.0), since + GRACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⌘-hover's declaration (S19): a hover's first code block, else its
    /// first paragraph.
    #[test]
    fn link_info_is_the_declaration() {
        let md = "```rust\npub fn add(a: i32) -> i32\n```\n\nAdds one.\n\nMore.";
        assert_eq!(
            declaration_only(md),
            "```rust\npub fn add(a: i32) -> i32\n```"
        );
        assert_eq!(declaration_only("A constant.\n\nIts value."), "A constant.");
    }
    use oxide_ui::kit::widgets::Panel;

    /// An editor and a hover popup about its first word.
    fn setup() -> (WidgetTree, WidgetId, Hover) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let editor = tree.add_child(
            root,
            EditorView::new("let value = other_name;\n", None, Box::new(|_| Vec::new())),
        );
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        let word = e.hovered_word();
        let seen = Seen::of(e);
        let anchor = e.char_rect(4);
        let popup = doc_popup::show(&mut tree, "Docs.", None, None, anchor, Placement::Below);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        let hover = Hover {
            open: Some(Open {
                popup,
                source: Source::Mouse,
                markdown: "Docs.".into(),
                editor,
                word: word.or(Some(4..9)),
                seen,
                away_since: None,
                name: "value".into(),
                def: None,
                def_tag: None,
                click_tag: None,
                go_to_def: false,
                hover_uri: None,
                hover_line: 0,
                clicked: String::new(),
                candidates: Vec::new(),
            }),
            ..Default::default()
        };
        (tree, editor, hover)
    }

    /// The Documentation tool window's answers (S23) go to it, not into a
    /// popup; F1 pressed again moves Quick Documentation's popup there.
    #[test]
    fn answers_for_the_documentation_window() {
        let (mut tree, editor, mut hover) = setup();
        let mut analysis = Analysis::new(Vec::new());
        let styler: CodeStyler = Rc::new(|_, _| Vec::new());
        let popup = hover.open.as_ref().unwrap().popup;
        // A mouse hover's popup isn't Quick Documentation's.
        assert_eq!(hover.take_caret_popup(&mut tree), None);
        hover.open.as_mut().unwrap().source = Source::Caret;
        assert_eq!(hover.take_caret_popup(&mut tree).as_deref(), Some("Docs."));
        assert!(!tree.is_overlay(popup) && hover.open.is_none());
        // The window's question answered: kept for it, no popup.
        hover.pending = Some((editor, 4, Source::Window, None));
        analysis.hover_result = Some((editor, 4, Some("`value`\n\nA value.".into()), Some(4..9)));
        assert_eq!(
            hover.run(&mut tree, &mut analysis, &styler, None, &|_| None),
            None
        );
        assert_eq!(
            hover.docked.take(),
            Some(Some("`value`\n\nA value.".into()))
        );
        assert!(hover.open.is_none());
        // Nothing there: said so, quietly.
        hover.pending = Some((editor, 4, Source::Window, None));
        analysis.hover_result = Some((editor, 4, None, None));
        assert_eq!(
            hover.run(&mut tree, &mut analysis, &styler, None, &|_| None),
            None
        );
        assert_eq!(hover.docked.take(), Some(None));
        // F1 and the window both asking: F1 first, the window's kept.
        hover.quick_doc(editor);
        hover.window_doc(editor);
        hover.run(&mut tree, &mut analysis, &styler, None, &|_| None);
        assert_eq!(hover.window, Some(editor));
    }

    fn word_x(tree: &mut WidgetTree, editor: WidgetId, char: usize) -> (f32, f32) {
        let r = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .char_rect(char);
        (r.x + 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn moving_away_closes_only_after_the_grace_period() {
        let (mut tree, editor, mut hover) = setup();
        let p = word_x(&mut tree, editor, 6);
        tree.mouse_moved(p); // on `value`
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_some());
        // Across another word, on the way to the popup: still open.
        let other = word_x(&mut tree, editor, 14);
        tree.mouse_moved(other);
        hover.close_if_stale(&mut tree);
        let o = hover.open.as_mut().expect("grace");
        assert!(o.away_since.is_some());
        // Into the popup: the clock stops.
        let f = tree.frame(o.popup);
        tree.mouse_moved((f.x + 5.0, f.y + 5.0));
        hover.close_if_stale(&mut tree);
        assert!(
            hover.open.as_ref().unwrap().away_since.is_none(),
            "over the popup"
        );
        // Away for longer than the grace period: closed.
        tree.mouse_moved(other);
        hover.close_if_stale(&mut tree);
        hover.open.as_mut().unwrap().away_since = Some(Instant::now() - GRACE);
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_none());
    }

    #[test]
    fn names_are_found_near_the_declaration() {
        let src = "use x::AppError;\n\n/// Shorthand for [`Result`] with an [`AppError`].\npub type AppResult<T> = Result<T, AppError>;\n\nfn other() -> AppErrorKind {}\n";
        // From the declaration on line 3: its own line first…
        assert_eq!(find_near(src, "AppError", 3), Some((3, 34)));
        assert_eq!(find_near(src, "Result", 3), Some((3, 24)));
        // …whole words only (not `AppErrorKind`), then the docs above.
        assert_eq!(find_near(src, "Shorthand", 3), Some((2, 4)));
        assert_eq!(find_near(src, "Missing", 3), None);
    }

    #[test]
    fn a_name_missing_at_a_macro_made_declaration_is_found_where_hovered() {
        // `http` declares `NOT_FOUND` inside a macro: no `StatusCode` near
        // it. The hovered line in the user's code has it.
        let status =
            "status_codes! {\n    /// 404 Not Found\n    (404, NOT_FOUND, \"Not Found\");\n}\n";
        let error =
            "use axum::http::StatusCode;\n\nfn f() {\n    let s = StatusCode::NOT_FOUND;\n}\n";
        let text_of = |p: &std::path::Path| -> Option<String> {
            Some(
                if p.ends_with("status.rs") {
                    status
                } else {
                    error
                }
                .to_string(),
            )
        };
        let places = places_for(
            "StatusCode",
            Some(("file:///r/http/src/status.rs", 2)),
            Some(("file:///p/src/error.rs", 3)),
            &text_of,
        );
        assert_eq!(
            places,
            [
                ("file:///p/src/error.rs".to_string(), (3, 12)),
                ("file:///p/src/error.rs".to_string(), (0, 16)),
            ],
            "the hovered line first, then the import"
        );
    }

    #[test]
    fn a_finished_cmd_click_dismisses_the_popup() {
        let (mut tree, _, mut hover) = setup();
        let mut analysis = Analysis::new(Vec::new());
        let styler: CodeStyler = Rc::new(|_, _| Vec::new());
        let o = hover.open.as_mut().unwrap();
        // The hovered name, its declaration already known: a jump.
        o.def = Some(Location {
            uri: "file:///p/src/lib.rs".into(),
            range: oxide_lsp::Range {
                start: oxide_lsp::Position {
                    line: 3,
                    character: 4,
                },
                end: oxide_lsp::Position {
                    line: 3,
                    character: 9,
                },
            },
        });
        let popup = o.popup;
        hover.words.borrow_mut().push("value".into());
        hover.run(&mut tree, &mut analysis, &styler, None, &|_| None);
        assert_eq!(
            hover.navigate,
            Some((PathBuf::from("/p/src/lib.rs"), Some((3, 4))))
        );
        assert!(hover.open.is_none() && !tree.is_overlay(popup), "dismissed");
    }

    #[test]
    fn typing_closes_at_once() {
        let (mut tree, editor, mut hover) = setup();
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .insert("x");
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_none());
    }
}
