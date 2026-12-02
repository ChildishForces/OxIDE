//! Code vision (D-481): IntelliJ's hints over declarations, on a line of
//! their own above each one the Structure window lists: how many places
//! use it ("3 usages", the language server's references) and who wrote
//! most of it (Git's blame, "Ann Lee +2" when others changed it too),
//! only over the first declaration of each commit, so a file written in
//! one commit has one author's mark (D-548).
//!
//! Every declaration with usages to count gets its row at once, empty
//! until its counts come, so
//! the text doesn't jump as they do. Usages are counted only for the
//! declarations in view (and a screen around them), a few at a time, once
//! the server has loaded the project and the text has rested after an
//! edit; known counts stay shown, by declaration, while new ones come.
//! Nothing here runs per frame beyond comparing keys: declarations are
//! read again when the text or its parse changes, and hints rebuilt when
//! something they show does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use oxide_editor::{EditorView, HintPart};
use oxide_render::Rect;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::analysis::Analysis;
use crate::syntax::Syntax;

/// How long the text rests after an edit before usages are counted again.
const SETTLE: Duration = Duration::from_millis(700);
/// At most this many counts in flight at once (each is a references
/// search, which can be slow on a big project).
const IN_FLIGHT: usize = 4;
/// Declarations this many lines beyond the view are counted too.
const MARGIN: usize = 40;
/// How deep into declarations (a method in an `impl` in a module).
const MAX_DEPTH: usize = 4;
const MAX_DECLS: usize = 2_000;

/// A declaration: where its hints go, where its name is (to ask the
/// server), its lines (for blame), and a key that survives edits around it.
#[derive(Clone, Debug, PartialEq)]
struct Decl {
    head: usize,
    name_at: Option<(u32, u32)>,
    name_char: usize,
    lines: (usize, usize),
    key: String,
    /// A trait, interface, protocol or abstract class, or one of their
    /// members (S19): its implementations are counted.
    implementable: bool,
}

/// Whether a symbol of this kind (in one of `parent`'s) can be
/// implemented (S19).
fn implementable(kind: &str, parent: Option<&str>) -> bool {
    let abstracts = |k: &str| {
        ["trait", "interface", "protocol", "abstract"]
            .iter()
            .any(|w| k.contains(w))
    };
    abstracts(kind) || parent.is_some_and(abstracts)
}

/// "2 implementations", "1 implementation" (S19).
pub fn implementations_label(n: usize) -> String {
    if n == 1 {
        "1 implementation".into()
    } else {
        format!("{n} implementations")
    }
}

/// One editor's state.
#[derive(Default)]
struct Vision {
    /// The text version and parse its declarations were read at.
    read: Option<(u64, u64)>,
    decls: Vec<Decl>,
    /// Usages counted, by declaration key, and the text version each was
    /// counted at.
    counts: HashMap<String, (usize, u64)>,
    /// Counts in flight: tag to key and version.
    pending: HashMap<u64, (String, u64)>,
    /// Implementations counted, and in flight (S19).
    impls: HashMap<String, (usize, u64)>,
    impl_pending: HashMap<u64, (String, u64)>,
    /// When the text last changed (counting waits for it to rest).
    changed_at: Option<(u64, Instant)>,
    /// The hints as last given to the editor.
    shown: Vec<(usize, Vec<HintPart>)>,
    /// Bumped when a count lands; what the hints were built from.
    counts_rev: u64,
    built: Option<Built>,
}

/// What a set of hints was built from: rebuilt only when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Built {
    read: (u64, u64),
    counts_rev: u64,
    blame: u64,
    shows: (bool, bool, bool),
}

/// An editor's lines' authors and commits (`None` where unknown; the
/// commit as an index into the file's blame): (editor, its path, its line
/// count).
pub type LineAuthors<'a> = dyn Fn(WidgetId, &PathBuf, usize) -> Vec<Option<(String, usize)>> + 'a;

/// What a click on a hint asks for.
pub enum Click {
    /// Find the usages of the declaration whose name is at this char.
    Usages(WidgetId, usize),
    /// Go to its implementations (S19).
    Implementations(WidgetId, usize),
    /// Annotate the file with blame.
    Annotate(WidgetId),
}

#[derive(Default)]
pub struct CodeVision {
    per: HashMap<WidgetId, Vision>,
    /// Paths whose blame has been asked for (forgotten if Git couldn't
    /// take it, and all of them when `HEAD` moves, D-488).
    blame_asked: std::collections::HashSet<PathBuf>,
}

/// Who wrote most of a range of lines and how many others did: from a
/// file's blame (each line's commit's author, `None` for lines changed
/// since `HEAD`).
pub fn author(authors: &[Option<&str>]) -> Option<(String, usize)> {
    let mut by: Vec<(&str, usize)> = Vec::new();
    for a in authors.iter().flatten() {
        match by.iter_mut().find(|(n, _)| n == a) {
            Some(e) => e.1 += 1,
            None => by.push((a, 1)),
        }
    }
    // Most lines first; the first met wins a tie.
    let (top, _) = *by
        .iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(std::cmp::Ordering::Greater))?;
    Some((top.to_string(), by.len() - 1))
}

/// The commit that wrote most of a range of lines (the first met wins a
/// tie), `None` if no line has one.
pub fn main_commit(commits: &[Option<usize>]) -> Option<usize> {
    let mut by: Vec<(usize, usize)> = Vec::new();
    for &c in commits.iter().flatten() {
        match by.iter_mut().find(|(k, _)| *k == c) {
            Some(e) => e.1 += 1,
            None => by.push((c, 1)),
        }
    }
    by.iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(std::cmp::Ordering::Greater))
        .map(|e| e.0)
}

/// Each declaration's author mark ("Ann", "Ann +2"), from its lines'
/// authors and commits: only on the first declaration (in the file's
/// order; `ranges` are sorted) of each commit, by the commit that wrote
/// most of it (D-548). A file written in one commit has one mark, at its
/// top, and a later change gets its own where it is.
pub fn author_labels(
    ranges: &[(usize, usize)],
    line_authors: &[Option<(String, usize)>],
) -> Vec<Option<String>> {
    let mut marked = std::collections::HashSet::new();
    ranges
        .iter()
        .map(|&(from, to)| {
            let lines = || (from..=to).map(|l| line_authors.get(l).and_then(|a| a.as_ref()));
            let commits: Vec<Option<usize>> = lines().map(|a| a.map(|a| a.1)).collect();
            if !main_commit(&commits).is_some_and(|c| marked.insert(c)) {
                return None;
            }
            let names: Vec<Option<&str>> = lines().map(|a| a.map(|a| a.0.as_str())).collect();
            let (who, others) = author(&names)?;
            Some(if others > 0 {
                format!("{who} +{others}")
            } else {
                who
            })
        })
        .collect()
}

/// "3 usages", "1 usage", "no usages".
pub fn usages_label(n: usize) -> String {
    match n {
        0 => "no usages".into(),
        1 => "1 usage".into(),
        n => format!("{n} usages"),
    }
}

impl CodeVision {
    /// A file's blame wasn't asked for after all (Git not ready yet): ask
    /// again next time (D-488).
    pub fn blame_not_asked(&mut self, path: &PathBuf) {
        self.blame_asked.remove(path);
    }

    /// `HEAD` moved: every file's blame is asked for again (D-488).
    pub fn head_moved(&mut self) {
        self.blame_asked.clear();
    }

    /// Bring the hints up to date for the editors shown: `(editor, its
    /// parse's editor, path)`. `blame_of` says, for an editor, what its
    /// file's blame and hunks are at (a number that changes when they do);
    /// `authors` gives its lines' authors (`None` where unknown), asked
    /// only when hints are rebuilt. Returns when to come back (counting
    /// waits for the text to rest), and the files whose blame to ask for.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        syntax: &Syntax,
        analysis: &mut Analysis,
        shown: &[(WidgetId, WidgetId, PathBuf)],
        (show_usages, show_authors, show_impls): (bool, bool, bool),
        blame_of: &dyn Fn(WidgetId, &PathBuf) -> u64,
        authors: &LineAuthors<'_>,
    ) -> (Option<Instant>, Vec<PathBuf>) {
        let mut ask_blame = Vec::new();
        // Answers first, wherever they're for.
        let results = std::mem::take(&mut analysis.usage_results);
        for (tag, n) in results {
            for v in self.per.values_mut() {
                if let Some((key, version)) = v.pending.remove(&tag) {
                    if let Some(n) = n {
                        v.counts.insert(key, (n, version));
                        v.counts_rev += 1;
                    }
                    break;
                }
                if let Some((key, version)) = v.impl_pending.remove(&tag) {
                    if let Some(n) = n {
                        v.impls.insert(key, (n, version));
                        v.counts_rev += 1;
                    }
                    break;
                }
            }
        }
        self.per.retain(|e, _| {
            shown.iter().any(|s| s.0 == *e) || tree.get_mut_quiet::<EditorView>(*e).is_some()
        });
        let mut next: Option<Instant> = None;
        let now = Instant::now();
        for (editor, primary, path) in shown {
            let v = self.per.entry(*editor).or_default();
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            if !show_usages && !show_authors && !show_impls {
                if !v.shown.is_empty() {
                    v.shown.clear();
                    v.built = None;
                    if e.set_line_hints(Vec::new()) {
                        let f = tree.frame(*editor);
                        tree.invalidate(f);
                    }
                }
                continue;
            }
            // Declarations, read again when the text or its parse changed.
            let version = e.buffer.version();
            let key = (version, syntax.parses);
            if v.read != Some(key) {
                v.read = Some(key);
                v.decls = decls(syntax, *primary, e);
                if v.changed_at.is_none_or(|(at, _)| at != version) {
                    v.changed_at = Some((version, now));
                }
            }
            // Its blame, asked for once a session.
            if show_authors && self.blame_asked.insert(path.clone()) {
                ask_blame.push(path.clone());
            }
            // Usages: once the text has rested, those in view not counted
            // at this version, a few at a time.
            let rested = v.changed_at.is_none_or(|(_, at)| now >= at + SETTLE);
            if (show_usages || show_impls) && !rested {
                let at = v.changed_at.map_or(now, |(_, at)| at + SETTLE);
                next = Some(next.map_or(at, |n: Instant| n.min(at)));
            }
            if show_usages && rested && analysis.counts_usages(*editor) {
                let lines = e.visible_lines();
                let near = lines.start.saturating_sub(MARGIN)..lines.end + MARGIN;
                let asked: Vec<String> = v.pending.values().map(|(k, _)| k.clone()).collect();
                for d in &v.decls {
                    if analysis.usages_in_flight() >= IN_FLIGHT {
                        break;
                    }
                    let Some(at) = d.name_at else {
                        continue;
                    };
                    if !near.contains(&d.head)
                        || asked.contains(&d.key)
                        || v.counts.get(&d.key).is_some_and(|(_, at)| *at == version)
                    {
                        continue;
                    }
                    if let Some(tag) = analysis.count_usages(*editor, at) {
                        v.pending.insert(tag, (d.key.clone(), version));
                    }
                }
            }
            // Implementations (S19), the same way.
            if show_impls && rested && analysis.counts_usages(*editor) {
                let lines = e.visible_lines();
                let near = lines.start.saturating_sub(MARGIN)..lines.end + MARGIN;
                let asked: Vec<String> = v.impl_pending.values().map(|(k, _)| k.clone()).collect();
                for d in v.decls.iter().filter(|d| d.implementable) {
                    if analysis.usages_in_flight() >= IN_FLIGHT {
                        break;
                    }
                    let Some(at) = d.name_at else {
                        continue;
                    };
                    if !near.contains(&d.head)
                        || asked.contains(&d.key)
                        || v.impls.get(&d.key).is_some_and(|(_, at)| *at == version)
                    {
                        continue;
                    }
                    match analysis.count_implementations(*editor, at) {
                        Some(tag) => {
                            v.impl_pending.insert(tag, (d.key.clone(), version));
                        }
                        // Its server can't: none asked again this version.
                        None => {
                            v.impls.insert(d.key.clone(), (0, version));
                        }
                    }
                }
            }
            // The hints, from what's known: only when that changed.
            let built = Built {
                read: key,
                counts_rev: v.counts_rev,
                blame: if show_authors {
                    blame_of(*editor, path)
                } else {
                    0
                },
                shows: (show_usages, show_authors, show_impls),
            };
            if v.built == Some(built) {
                continue;
            }
            v.built = Some(built);
            let line_authors = if show_authors {
                authors(*editor, path, e.buffer.line_count())
            } else {
                Vec::new()
            };
            let user = oxide_ui::icons::general_user();
            let labels = if show_authors {
                author_labels(
                    &v.decls.iter().map(|d| d.lines).collect::<Vec<_>>(),
                    &line_authors,
                )
            } else {
                Vec::new()
            };
            let hints: Vec<(usize, Vec<HintPart>)> = v
                .decls
                .iter()
                .enumerate()
                .filter_map(|(i, d)| {
                    let mut parts = Vec::new();
                    if show_usages
                        && d.name_at.is_some()
                        && let Some((n, _)) = v.counts.get(&d.key)
                    {
                        parts.push(HintPart {
                            text: usages_label(*n),
                            icon: None,
                        });
                    }
                    // "N implementations" (S19), when there are some.
                    if show_impls
                        && d.implementable
                        && let Some((n, _)) = v.impls.get(&d.key)
                        && *n > 0
                    {
                        parts.push(HintPart {
                            text: implementations_label(*n),
                            icon: None,
                        });
                    }
                    if let Some(Some(text)) = labels.get(i) {
                        parts.push(HintPart {
                            text: text.clone(),
                            icon: Some(user.clone()),
                        });
                    }
                    // Its row is kept while its usages are to come (an
                    // empty row: the text doesn't jump when they arrive,
                    // D-481); one that could only have had an author's
                    // mark, and hasn't, takes none (D-548).
                    let keep = !parts.is_empty() || (show_usages && d.name_at.is_some());
                    keep.then_some((d.head, parts))
                })
                .collect();
            if hints != v.shown {
                v.shown = hints.clone();
                if e.set_line_hints(hints) {
                    let f = tree.frame(*editor);
                    tree.invalidate(f);
                }
            }
        }
        (next, ask_blame)
    }

    /// The hints clicked in the editors shown, as what they ask for.
    pub fn clicks(
        &mut self,
        tree: &mut WidgetTree,
        shown: &[(WidgetId, WidgetId, PathBuf)],
    ) -> Vec<Click> {
        let mut out = Vec::new();
        for (editor, ..) in shown {
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            for (line, part) in e.take_hint_clicks() {
                let Some(v) = self.per.get(editor) else {
                    continue;
                };
                let Some(parts) = v.shown.iter().find(|(l, _)| *l == line).map(|(_, p)| p) else {
                    continue;
                };
                let Some(p) = parts.get(part) else {
                    continue;
                };
                if p.icon.is_some() {
                    out.push(Click::Annotate(*editor));
                } else if let Some(d) = v.decls.iter().find(|d| d.head == line)
                    && d.name_at.is_some()
                {
                    if p.text.contains("implementation") {
                        out.push(Click::Implementations(*editor, d.name_char));
                    } else {
                        out.push(Click::Usages(*editor, d.name_char));
                    }
                }
            }
        }
        out
    }
}

/// The declarations in `e`'s text (as Structure lists them), in order.
fn decls(syntax: &Syntax, primary: WidgetId, e: &EditorView) -> Vec<Decl> {
    let rope = e.buffer.rope().clone();
    let mut out = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut queue = std::collections::VecDeque::from([(None::<usize>, 0usize, String::new())]);
    while let Some((parent, depth, prefix)) = queue.pop_front() {
        if depth >= MAX_DEPTH {
            continue;
        }
        for sym in syntax.symbol_children(primary, &rope, parent) {
            if out.len() >= MAX_DECLS {
                break;
            }
            let path = format!("{prefix}/{}", sym.label);
            // Two of the same name (overloads): told apart by their order.
            let n = seen.entry(path.clone()).or_default();
            let key = format!("{path}#{n}");
            *n += 1;
            let name_char =
                rope.byte_to_char(sym.name_start.unwrap_or(sym.start).min(rope.len_bytes()));
            let name_at = sym.name_start.map(|_| e.buffer.utf16_position(name_char));
            out.push(Decl {
                head: sym.head_line,
                name_at,
                name_char,
                lines: (sym.head_line, sym.end_line),
                key,
                implementable: implementable(sym.kind, sym.parent_kind),
            });
            queue.push_back((Some(sym.start), depth + 1, path));
        }
    }
    // One row per line: the first declaration on it (a one-line `struct`
    // with fields on the same line).
    out.sort_by_key(|d| d.head);
    out.dedup_by_key(|d| d.head);
    out
}

/// A rect the host repaints at a time, to come back then (no polling).
pub fn wake_rect() -> Rect {
    Rect::new(0.0, 0.0, 1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who wrote most of a declaration, and how many others did; lines
    /// changed since HEAD don't count; a tie goes to the first met.
    #[test]
    fn one_author_mark_per_commit() {
        let by = |who: &str, c: usize| Some((who.to_string(), c));
        // An SVG: <svg> over lines 0-9, its elements one a line; written
        // in commit 0, but for line 6, changed by Bo in commit 1.
        let mut lines: Vec<_> = (0..10).map(|_| by("Ann", 0)).collect();
        lines[6] = by("Bo", 1);
        let ranges = [(0, 9), (1, 1), (2, 4), (3, 3), (6, 6), (7, 7)];
        assert_eq!(
            author_labels(&ranges, &lines),
            [
                Some("Ann +1".to_string()),
                None,
                None,
                None,
                Some("Bo".to_string()),
                None
            ]
        );
        // Lines changed since HEAD (no commit) get no mark.
        assert_eq!(author_labels(&[(0, 1)], &[None, None]), [None]);
    }

    #[test]
    fn the_main_commit_is_the_one_with_most_lines() {
        assert_eq!(main_commit(&[Some(2), Some(5), Some(5), None]), Some(5));
        assert_eq!(
            main_commit(&[Some(2), Some(5)]),
            Some(2),
            "a tie: the first"
        );
        assert_eq!(main_commit(&[None, None]), None);
    }

    #[test]
    fn the_author_is_who_wrote_most() {
        assert_eq!(
            author(&[Some("Ann"), Some("Bo"), Some("Ann"), None]),
            Some(("Ann".into(), 1))
        );
        assert_eq!(
            author(&[Some("Bo"), Some("Ann")]),
            Some(("Bo".into(), 1)),
            "a tie: the first"
        );
        assert_eq!(author(&[Some("Ann")]), Some(("Ann".into(), 0)));
        assert_eq!(author(&[None, None]), None, "all changed since HEAD");
        // Implementations (S19): of abstract kinds and their members.
        assert!(implementable("trait_item", None));
        assert!(implementable("function_signature_item", Some("trait_item")));
        assert!(implementable("interface_declaration", None));
        assert!(implementable("abstract_class_declaration", None));
        assert!(!implementable("struct_item", None));
        assert!(!implementable("function_item", Some("impl_item")));
        assert_eq!(implementations_label(1), "1 implementation");
        assert_eq!(implementations_label(3), "3 implementations");
        assert_eq!(usages_label(0), "no usages");
        assert_eq!(usages_label(1), "1 usage");
        assert_eq!(usages_label(12), "12 usages");
    }
}
